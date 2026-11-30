//! The window's MCP server: every tool of `tools.rs` answered for the open
//! window. `upk_call` and `game_list` answer straight from the backend and
//! the installed-games list; `studio_screenshot` takes the picture from the
//! window's id; everything else runs on the UI thread through the channel the
//! Studio drains (`studio::Studio::mcp_tool`), so the window follows what an
//! agent does. The map and movie tools run in phases: an action on the UI
//! thread, then, once no work is in flight, the answer read, or a backend
//! call or a rendered picture taken over it.

use futures::channel::mpsc;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ListToolsResult,
};
use rmcp::service::{RequestContext, RoleServer};
use rmcp::{ErrorData as McpError, ServerHandler};
use serde_json::{json, Value as J};

use super::{backend_call, games_json, tools, UiCall};
use crate::backend::Backend;
use base64::Engine as _;

#[derive(Clone)]
pub struct Windowed {
    backend: Backend,
    ui: mpsc::UnboundedSender<UiCall>,
    /// Tool calls run one at a time: each one waits for the window, and the
    /// phase protocols below assume the previous call has settled.
    lock: std::sync::Arc<tokio::sync::Mutex<()>>,
}

impl Windowed {
    pub fn new(backend: Backend, ui: mpsc::UnboundedSender<UiCall>) -> Windowed {
        Windowed {
            backend,
            ui,
            lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
        }
    }

    /// The tool's answer, as one call of the whole phase protocol (blocking:
    /// run off the async workers).
    fn dispatch(&self, name: &str, args: J) -> Result<J, String> {
        match name {
            "game_list" => Ok(games_json()),
            "game_open" => self.ui_call(
                "studio_open_workspace".into(),
                json!({ "dir": args["path"] }),
            ),
            // The window keeps its folder; only a headless server drops it.
            "game_close" => Err(
                "the Studio window keeps its game folder open (open another with game_open)".into(),
            ),
            "upk_call" => {
                let method = args["method"].as_str().ok_or("missing method")?;
                let params = if args["params"].is_object() {
                    args["params"].clone()
                } else {
                    json!({})
                };
                futures::executor::block_on(backend_call(&self.backend, method, params))
            }
            "studio_screenshot" => {
                Err("the screenshot is taken by the caller (its content blocks)".into())
            }
            "studio_swf" => self.swf_call(args),
            "studio_map" => self.map_call(args),
            name => self.ui_call(name.into(), args),
        }
    }

    /// Until no backend call or build is in flight (at most a minute).
    fn wait_idle() {
        let start = std::time::Instant::now();
        while crate::backend::WORK.load(std::sync::atomic::Ordering::SeqCst) > 0
            && start.elapsed().as_secs() < 60
        {
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
    }

    fn ui_call_now(&self, tool: String, args: J) -> Result<J, String> {
        let (reply, rx) = futures::channel::oneshot::channel();
        self.ui
            .unbounded_send(UiCall { tool, args, reply })
            .map_err(|_| "the Studio has closed".to_string())?;
        futures::executor::block_on(rx).map_err(|_| "the Studio dropped the call".to_string())?
    }

    /// A call of the window: what a tool reads or does starts from a settled
    /// state, and an action answers once what it started has finished (a
    /// package opened, a build).
    fn ui_call(&self, tool: String, args: J) -> Result<J, String> {
        Self::wait_idle();
        let reads = matches!(tool.as_str(), "studio_state" | "studio_commands");
        let out = self.ui_call_now(tool, args);
        if !reads {
            std::thread::sleep(std::time::Duration::from_millis(60));
            Self::wait_idle();
        }
        out
    }

    /// `studio_map` in phases: act (retried once the lists it needs are read),
    /// then once nothing is in flight read the answer, or call the backend.
    fn map_call(&self, a: J) -> Result<J, String> {
        let mut what = self.ui_call("studio_map_act".into(), a.clone())?;
        for _ in 0..4 {
            if what.get("$retry").is_none() {
                break;
            }
            what = self.ui_call("studio_map_act".into(), a.clone())?;
        }
        if let Some(b) = what.get("$backend").or_else(|| what.get("$then")) {
            let r = futures::executor::block_on(backend_call(
                &self.backend,
                b["method"].as_str().unwrap_or(""),
                b["params"].clone(),
            ))?;
            return Ok(r);
        }
        if let Some(w) = what.get("$read") {
            return self.ui_call_now("studio_map_read".into(), json!({ "what": w }));
        }
        Ok(what)
    }

    /// `studio_swf` in phases: select the movie and let it load, go and act,
    /// then (once nothing is in flight) read the answer: the editor's state, a
    /// backend call, or a PNG rendered by Ruffle (`studio::swf::tool`).
    fn swf_call(&self, a: J) -> Result<J, String> {
        let action = a["action"].as_str().unwrap_or("").to_string();
        let compile = |a: &J| -> Result<J, String> {
            let p = match (a["source"].as_str(), a["pcode"].as_str()) {
                (Some(s), _) => json!({ "source": s }),
                (None, Some(p)) => json!({ "pcode": p }),
                _ => return Err("give source (ActionScript) or pcode".into()),
            };
            futures::executor::block_on(backend_call(&self.backend, "swf.compile", p))
        };
        if action == "compile" {
            return compile(&a);
        }
        let mut a = a;
        if action == "setScript" {
            // A pending edit that does not compile would fail every view.
            let r = compile(&a)?;
            a["$bytes"] = r["bytes"].clone();
        }
        let opened = self.ui_call("studio_swf_open".into(), a.clone())?;
        if action == "movies" {
            let Some(q) = a["query"].as_str() else {
                return Ok(opened);
            };
            let mut workspace = Vec::new();
            let mut truncated = false;
            for class in ["SwfMovie", "GFxMovieInfo"] {
                let r = futures::executor::block_on(backend_call(
                    &self.backend,
                    "workspace.search",
                    json!({ "query": q, "class": class, "limit": a["limit"].as_u64().unwrap_or(100) }),
                ))?;
                workspace.extend(r["results"].as_array().cloned().unwrap_or_default());
                truncated |= r["truncated"].as_bool() == Some(true);
            }
            return Ok(
                json!({ "openPackage": opened["openPackage"], "workspace": workspace, "truncated": truncated }),
            );
        }
        let what = self.ui_call("studio_swf_act".into(), a.clone())?;
        if what.get("$read").is_some() {
            return self.ui_call_now("studio_swf_read".into(), json!({ "what": what, "args": a }));
        }
        if let Some(b) = what.get("$backend") {
            let r = futures::executor::block_on(backend_call(
                &self.backend,
                b["method"].as_str().unwrap_or(""),
                b["params"].clone(),
            ))?;
            let mut out = r;
            if let (Some(o), Some(extra)) = (out.as_object_mut(), what["$extra"].as_object()) {
                for (k, v) in extra {
                    o.insert(k.clone(), v.clone());
                }
            }
            return Ok(out);
        }
        if let Some(p) = what.get("$png") {
            let out = p["out"].as_str().unwrap_or("").to_string();
            let (png, w, h) =
                futures::executor::block_on(crate::studio::swf::MovieEditor::render_png(
                    self.backend.clone(),
                    p["params"].clone(),
                    p["scale"].as_u64().unwrap_or(1) as u32,
                    None,
                ))?;
            std::fs::write(&out, &png).map_err(|e| e.to_string())?;
            return Ok(json!({ "out": out, "width": w, "height": h, "bytes": png.len() }));
        }
        Ok(what)
    }

    /// The window once nothing is in flight: its id from the UI thread, the
    /// picture taken here. Returns the PNG and its summary.
    fn screenshot(&self, args: &J) -> Result<(Vec<u8>, J), String> {
        let id = self.ui_call("studio_screenshot".into(), J::Null)?["window"]
            .as_i64()
            .ok_or("no window id")?;
        // A frame for what the last call changed.
        std::thread::sleep(std::time::Duration::from_millis(150));
        let full = args["maxWidth"].as_u64() == Some(0);
        let (png, w, h) = crate::screenshot::capture(
            id,
            if full {
                0
            } else {
                args["maxWidth"].as_u64().unwrap_or(1280) as u32
            },
        )?;
        if let Some(out) = args["out"].as_str() {
            std::fs::write(out, &png).map_err(|e| format!("{out}: {e}"))?;
        }
        let info = json!({ "width": w, "height": h, "bytes": png.len(), "out": args["out"] });
        Ok((png, info))
    }
}

impl ServerHandler for Windowed {
    fn get_info(&self) -> rmcp::model::ServerConfig {
        tools::config(false)
    }

    async fn list_tools(
        &self,
        _request: Option<rmcp::model::PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, McpError> {
        Ok(ListToolsResult::with_all_items(tools::list()))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, McpError> {
        let args = request
            .arguments
            .map(J::Object)
            .unwrap_or_else(|| J::Object(serde_json::Map::new()));
        let name = request.name.to_string();
        // One call at a time; the blocking work runs off the async workers.
        let guard = self.lock.clone().lock_owned().await;
        let this = self.clone();
        let shot = name == "studio_screenshot";
        let out = tokio::task::spawn_blocking(move || {
            let _ = guard;
            if shot {
                this.screenshot(&args).map(|(png, info)| {
                    CallToolResult::success(vec![
                        ContentBlock::image(
                            base64::engine::general_purpose::STANDARD.encode(&png),
                            "image/png",
                        ),
                        ContentBlock::text(info.to_string()),
                    ])
                })
            } else {
                this.dispatch(&name, args).map(|v| {
                    CallToolResult::success(vec![ContentBlock::text(
                        serde_json::to_string_pretty(&v).unwrap_or_default(),
                    )])
                })
            }
        })
        .await
        .map_err(|e| McpError::internal_error(e.to_string(), None))?;
        Ok(match out {
            Ok(r) => r.into(),
            // The caller's MCP client shows this text to whoever asked.
            Err(e) => CallToolResult::error(vec![ContentBlock::text(e)]).into(),
        })
    }
}
