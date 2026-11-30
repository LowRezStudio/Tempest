//! The Studio's MCP servers, both on rmcp: the window's server (Streamable
//! HTTP on `127.0.0.1:1423/mcp`, `TEMPEST_STUDIO_MCP_PORT`; a bearer token
//! made at start, written with the URL to
//! `<config>/tempest-studio-native/mcp.json` and shown in Settings) and the
//! headless one (`tempest-studio mcp`, no window: the same tool list, answered
//! against the backend directly). `tools.rs` is the shared tool list and its
//! documentation; `windowed.rs` runs the window's tools on the UI thread
//! through a channel the Studio drains (`studio::Studio::mcp_tool`), so the
//! window follows what an agent does; `headless.rs` keeps its own game link
//! (`game_list`/`game_open`/`game_close`), packages and places.

mod headless;
mod tools;
mod windowed;

use std::net::TcpListener;

use clap::Parser;
use futures::channel::{mpsc, oneshot};
use hyper::body::Bytes;
use hyper_util::rt::{TokioExecutor, TokioIo};
use hyper_util::server::conn::auto::Builder;
use hyper_util::service::TowerToHyperService;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::tower::StreamableHttpService;
use rmcp::ServiceExt;
use serde_json::{json, Value as J};
use tower_service::Service;

use crate::backend::Backend;

/// A tool call for the UI thread, and where its answer goes.
pub struct UiCall {
    pub tool: String,
    pub args: J,
    pub reply: oneshot::Sender<Result<J, String>>,
}

/// The headless server's command line, `tempest-studio mcp …` (`main.rs`
/// routes here). The transport defaults to stdio — an MCP client launches
/// the server as its child process; over HTTP it serves until killed.
#[derive(Debug, Parser)]
#[command(
    name = "tempest-studio mcp",
    about = "Run Tempest Studio's MCP server without a window",
    version,
    after_help = "Examples:\n  tempest-studio mcp --stdio\n  tempest-studio mcp --transport http://127.0.0.1:8744/sse\n  tempest-studio mcp --host 127.0.0.1 --port 8745 /path/to/game"
)]
pub struct McpArgs {
    /// Serve over stdio (the default): an MCP client launches this process as its server
    #[arg(long, conflicts_with_all = ["transport", "host", "port", "path"])]
    pub stdio: bool,
    /// Serve Streamable HTTP at this URL (its host, port and path)
    #[arg(long, value_name = "URL", conflicts_with_all = ["host", "port", "path"])]
    pub transport: Option<String>,
    /// The interface to serve HTTP on (default: 127.0.0.1)
    #[arg(long, value_name = "HOST")]
    pub host: Option<String>,
    /// The port to serve HTTP on (default: 8744)
    #[arg(long, value_name = "PORT")]
    pub port: Option<u16>,
    /// The endpoint path to serve the protocol at (default: mcp), with --host/--port
    #[arg(long, value_name = "PATH")]
    pub path: Option<String>,
    /// The game folder to link at start: the game's root, or its ChaosGame/CookedPCConsole
    pub game: Option<String>,
}

/// What the Settings page shows: the URL and this run's token.
pub struct Mcp {
    pub url: String,
    pub token: String,
}

/// A random token (no crypto crate: the OS's randomness through std's hasher seeds plus time).
fn token() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut out = String::new();
    for k in 0..4 {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(k);
        h.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0),
        );
        out.push_str(&format!("{:016x}", h.finish()));
    }
    out
}

/// A Streamable HTTP endpoint: which host:port serves the protocol at `path`.
pub(crate) struct Endpoint {
    pub host: String,
    pub port: u16,
    pub path: String,
    /// Prefer plain JSON where the transport allows (rmcp frames session
    /// replies as SSE data; error statuses are always plain).
    pub json: bool,
}

/// Serve one rmcp handler over Streamable HTTP on `listener`, until it errors.
/// `token`: the windowed server's bearer token (absent: anyone may connect,
/// as the headless one binds to where the user pointed it).
pub(crate) async fn serve_http<S>(
    listener: TcpListener,
    e: Endpoint,
    token: Option<String>,
    factory: impl Fn() -> Result<S, std::io::Error> + Send + Sync + 'static,
) -> Result<(), String>
where
    S: rmcp::ServerHandler + Clone + 'static,
{
    // The window binds its listener before the runtime exists; tokio refuses a
    // blocking socket, so hand it over in the mode it registers with.
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let listener = tokio::net::TcpListener::from_std(listener).map_err(|e| e.to_string())?;
    let mut config = rmcp::transport::StreamableHttpServerConfig::default();
    config.json_response = e.json;
    // The Host header is checked against the loopback names by default; a
    // bind to another interface accepts its own names too.
    if e.host != "127.0.0.1" && e.host != "localhost" && e.host != "[::1]" {
        config.allowed_hosts.push(format!(
            "{}:{}",
            e.host.trim_start_matches("0.0.0.0"),
            e.port
        ));
    }
    let service = Gate {
        inner: StreamableHttpService::new(factory, LocalSessionManager::default().into(), config),
        token,
        path: e.path,
    };
    let service = TowerToHyperService::new(service);
    loop {
        let (stream, _) = listener.accept().await.map_err(|e| e.to_string())?;
        let service = service.clone();
        tokio::spawn(async move {
            let _ = Builder::new(TokioExecutor::default())
                .serve_connection(TokioIo::new(stream), service)
                .await;
        });
    }
}

/// Answers anything that is not the MCP endpoint, or lacks the token.
#[derive(Clone)]
struct Gate<S> {
    inner: StreamableHttpService<
        S,
        rmcp::transport::streamable_http_server::session::local::LocalSessionManager,
    >,
    token: Option<String>,
    path: String,
}

impl<S, B> Service<hyper::Request<B>> for Gate<S>
where
    S: rmcp::ServerHandler + Clone + 'static,
    B: hyper::body::Body + Send + 'static,
    B::Error: std::fmt::Display,
    B::Data: Send,
{
    type Response =
        hyper::Response<http_body_util::combinators::BoxBody<Bytes, std::convert::Infallible>>;
    type Error = std::convert::Infallible;
    type Future = std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Self::Response, Self::Error>> + Send>,
    >;

    fn poll_ready(
        &mut self,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Result<(), Self::Error>> {
        // A StreamableHttpService is a Service for any body type; pin this
        // impl's body so the call is not ambiguous.
        Service::<hyper::Request<B>>::poll_ready(&mut self.inner, cx)
    }

    fn call(&mut self, req: hyper::Request<B>) -> Self::Future {
        let reply = |status: u16, body: &str| {
            hyper::Response::builder()
                .status(status)
                .header("content-type", "application/json")
                .body(http_body_util::BodyExt::boxed(http_body_util::Full::new(
                    Bytes::from(body.to_string()),
                )))
                .expect("a plain response builds")
        };
        if req.uri().path() != self.path {
            let hint = format!(
                r#"{{"error":"not found","hint":"the MCP endpoint is {}"}}"#,
                self.path
            );
            return Box::pin(std::future::ready(Ok(reply(404, &hint))));
        }
        if let Some(t) = &self.token {
            let auth = req
                .headers()
                .get("authorization")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            if auth != format!("Bearer {t}") {
                return Box::pin(std::future::ready(Ok(reply(
                    401,
                    r#"{"error":"bad or missing bearer token (see mcp.json next to the Studio's settings)"}"#,
                ))));
            }
        }
        self.inner.call(req)
    }
}

/// Start the window's server; UI calls arrive on the returned receiver.
pub fn start_windowed(backend: Backend) -> Result<(Mcp, mpsc::UnboundedReceiver<UiCall>), String> {
    let port: u16 = std::env::var("TEMPEST_STUDIO_MCP_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(1423);
    let listener =
        TcpListener::bind(("127.0.0.1", port)).map_err(|e| format!("port {port}: {e}"))?;
    let token = token();
    let url = format!("http://127.0.0.1:{port}/mcp");
    if let Some(f) = crate::studio::state_file("mcp.json") {
        let _ = std::fs::create_dir_all(f.parent().unwrap());
        let _ = std::fs::write(
            f,
            serde_json::to_string_pretty(&json!({ "url": url, "token": token }))
                .unwrap_or_default(),
        );
    }
    let (tx, rx) = mpsc::unbounded::<UiCall>();
    let server = windowed::Windowed::new(backend, tx.clone());
    let thread_token = token.clone();
    std::thread::Builder::new()
        .name("mcp".into())
        .spawn(move || {
            let runtime = match tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
            {
                Ok(r) => r,
                Err(e) => return eprintln!("MCP server not started: {e}"),
            };
            runtime.block_on(async move {
                let e = Endpoint {
                    host: "127.0.0.1".into(),
                    port,
                    path: "/mcp".into(),
                    json: true,
                };
                if let Err(e) =
                    serve_http(listener, e, Some(thread_token), move || Ok(server.clone())).await
                {
                    eprintln!("MCP server stopped: {e}");
                }
            });
        })
        .map_err(|e| e.to_string())?;
    Ok((Mcp { url, token }, rx))
}

/// The headless server: the `mcp` command's arguments (`main.rs` parses
/// them), the backend of its own, and the game folder to link at start.
/// Returns the process exit code. The transport defaults to stdio; over
/// HTTP (`--transport URL` or `--host`/`--port`) it serves until killed.
pub fn run_headless(a: McpArgs) -> i32 {
    let endpoint = if a.stdio {
        None
    } else if let Some(url) = &a.transport {
        let stripped = url
            .strip_prefix("http://")
            .or_else(|| url.strip_prefix("https://"))
            .unwrap_or(url.as_str());
        let (authority, url_path) = stripped.split_once('/').unwrap_or((stripped, ""));
        let (host, port) = match authority
            .rsplit_once(':')
            .filter(|(_, p)| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
        {
            Some((h, p)) => match p.parse() {
                Ok(p) => (h.to_string(), p),
                Err(_) => {
                    eprintln!("tempest-studio mcp: {url}: not a valid http URL (host:port[/path])");
                    return 1;
                }
            },
            None => (authority.to_string(), 8744),
        };
        let path = if url_path.is_empty() {
            "mcp".to_string()
        } else {
            url_path.trim_end_matches('/').to_string()
        };
        Some(Endpoint {
            host,
            port,
            path: format!("/{path}"),
            json: true,
        })
    } else {
        let host = a.host.clone().unwrap_or_else(|| "127.0.0.1".into());
        let port = a.port.unwrap_or(8744);
        let path = a.path.clone().unwrap_or_else(|| "mcp".into());
        Some(Endpoint {
            host,
            port,
            path: format!("/{}", path.trim_start_matches('/')),
            json: true,
        })
    };
    let (backend, _events) = Backend::start();
    let server = headless::Headless::new(backend, a.game);
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(r) => r,
        Err(e) => {
            eprintln!("tempest-studio mcp: {e}");
            return 1;
        }
    };
    runtime.block_on(async move {
        match endpoint {
            // A stdio server is launched by the client and speaks until its
            // input ends; anything logged goes to stderr, not the pipe.
            None => match server.serve(rmcp::transport::stdio()).await {
                Ok(s) => {
                    let _ = s.waiting().await;
                    0
                }
                Err(e) => {
                    eprintln!("tempest-studio mcp: {e}");
                    1
                }
            },
            Some(e) => {
                let addr = format!("{}:{}", e.host.trim_start_matches("0.0.0.0"), e.port);
                match tokio::net::TcpListener::bind(&addr).await {
                    Ok(listener) => {
                        let url = format!(
                            "http://{}:{}/{}",
                            e.host.trim_start_matches("0.0.0.0"),
                            e.port,
                            e.path.trim_start_matches('/')
                        );
                        let note = match server.describe().await {
                            Ok(n) => format!(" ({n})"),
                            Err(e) => format!(": {e}"),
                        };
                        eprintln!("Tempest Studio MCP listening on {url}{note}");
                        match serve_http(
                            listener
                                .into_std()
                                .expect("the listener stays in this runtime"),
                            e,
                            None,
                            move || Ok(server.clone()),
                        )
                        .await
                        {
                            Ok(()) => 0,
                            Err(e) => {
                                eprintln!("tempest-studio mcp: {e}");
                                1
                            }
                        }
                    }
                    Err(e) => {
                        eprintln!("tempest-studio mcp: {addr}: {e}");
                        1
                    }
                }
            }
        }
    })
}

/// The installed games, as the `game_list` tool answers them.
pub(crate) fn games_json() -> J {
    J::Array(
        crate::studio::games::find()
            .into_iter()
            .map(|g| json!({ "label": g.label, "version": g.version, "path": g.path }))
            .collect(),
    )
}

/// Call a backend method (`serve.rs`, as `upk_call` documents them) and turn
/// its reply into plain JSON: `{"$bin": n}` markers become base64.
pub(crate) async fn backend_call(backend: &Backend, method: &str, params: J) -> Result<J, String> {
    let r = backend.call(method, params).await?;
    let mut json = r.json;
    fn walk(v: &mut J, bins: &[Vec<u8>]) {
        match v {
            J::Object(m) => {
                if let Some(n) = m.get("$bin").and_then(|n| n.as_u64()) {
                    if let Some(b) = bins.get(n as usize) {
                        *v = json!({ "base64": base64::Engine::encode(&base64::engine::general_purpose::STANDARD, b), "bytes": b.len() });
                        return;
                    }
                }
                for x in m.values_mut() {
                    walk(x, bins);
                }
            }
            J::Array(a) => a.iter_mut().for_each(|x| walk(x, bins)),
            _ => {}
        }
    }
    walk(&mut json, &r.bins);
    Ok(json)
}
