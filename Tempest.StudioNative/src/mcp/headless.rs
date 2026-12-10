//! The headless MCP server (`tempest-studio mcp`): the same tools as the
//! window's server (`tools.rs`), answered without a window against the game
//! the server is linked to. The link is the state: `game_open` (or the command
//! line's folder) opens a game installation in the backend, `game_close`
//! drops it with everything read from it; the packages, the selection and
//! the places the movie and map tools keep (`headless.rs` of `studio`) are
//! tracked here instead of in a window. Tools that only steer a window
//! (`studio_screenshot`, the commands, dialogs) answer with an error saying
//! so; anything that reads or edits the game goes to the backend directly,
//! the same methods the window's tools use.

use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ListToolsResult,
};
use rmcp::service::{RequestContext, RoleServer};
use rmcp::{ErrorData as McpError, ServerHandler};
use serde_json::{json, Value as J};

use super::{backend_call, tools};
use crate::backend::Backend;
use crate::model::Tables;

/// The server's state: one game link, its packages, what is open and where
/// the movie and map tools are. Tool calls hold this lock for their whole
/// run, so they see each other's changes in order.
struct Inner {
    backend: Backend,
    folder: Option<String>,
    packages: Vec<J>,
    open: Option<Tables>,
    selected: Option<usize>,
    view: String,
    map: MapState,
    swf: SwfState,
    /// The package the last edit action touched (`studio_map undo`).
    last_edit: Option<String>,
}

/// Where the map tool is: the open map, its levels, the Kismet sequence and
/// Matinee shown, the selection.
#[derive(Default)]
struct MapState {
    path: Option<String>,
    /// (name, path) of the map's levels, the persistent one first.
    levels: Vec<(String, String)>,
    kismet: Option<(String, u64)>,
    matinee: Option<(String, u64)>,
    selected: Option<(String, u64)>,
    matinee_time: f64,
}

/// Where the movie tool is: the open movie, the sprite and frame, the object
/// at `depth`, the pending edits (the window editor's keys) and its layers.
#[derive(Default)]
struct SwfState {
    movie: Option<(String, u64)>,
    sprite: u64,
    character: Option<u64>,
    frame: u64,
    depth: Option<u64>,
    edits: Vec<(String, J)>,
    hidden: Vec<u64>,
}

/// The headless server: a game link and its places behind one lock (tool
/// calls hold it for their whole run, so they see each other's changes in
/// order). Cloneable: every HTTP session serves the same one.
#[derive(Clone)]
pub struct Headless {
    inner: std::sync::Arc<tokio::sync::Mutex<Inner>>,
}

impl Headless {
    /// The server, linking `game` already if a folder was given (before the
    /// runtime starts: the backend needs no runtime).
    pub fn new(backend: Backend, game: Option<String>) -> Headless {
        let mut inner = Inner {
            backend,
            folder: None,
            packages: Vec::new(),
            open: None,
            selected: None,
            view: "packages".into(),
            map: MapState::default(),
            swf: SwfState::default(),
            last_edit: None,
        };
        if let Some(dir) = game {
            match futures::executor::block_on(inner.open_game(&dir)) {
                Ok(r) => eprintln!(
                    "Tempest Studio MCP: opened {} ({} packages)",
                    dir,
                    r["packages"].as_array().map(|p| p.len()).unwrap_or(0)
                ),
                Err(e) => {
                    eprintln!("Tempest Studio MCP: could not open {dir}: {e} (game_open links one)")
                }
            }
        }
        Headless {
            inner: std::sync::Arc::new(tokio::sync::Mutex::new(inner)),
        }
    }

    /// The game folder this server is linked to, for the startup line.
    pub async fn describe(&self) -> Result<String, String> {
        let inner = self.inner.lock().await;
        inner
            .folder
            .clone()
            .ok_or_else(|| "no game folder linked; game_open links one".to_string())
    }
}

impl Inner {
    /// The backend call of every tool: named method, params, base64 payloads.
    async fn call(&self, method: &str, params: J) -> Result<J, String> {
        backend_call(&self.backend, method, params).await
    }

    /// The CookedPCConsole folder of a game root, as the window opens it.
    fn cooked(dir: &str) -> String {
        let cooked = std::path::Path::new(dir)
            .join("ChaosGame")
            .join("CookedPCConsole");
        if cooked.is_dir() {
            cooked.to_string_lossy().to_string()
        } else {
            dir.to_string()
        }
    }

    /// Link a game installation, dropping everything read from another.
    async fn open_game(&mut self, dir: &str) -> Result<J, String> {
        let dir = Self::cooked(dir);
        let r = self.call("workspace.open", json!({ "dir": dir })).await?;
        self.folder = Some(dir);
        self.packages = r["packages"].as_array().cloned().unwrap_or_default();
        self.open = None;
        self.selected = None;
        self.map = MapState::default();
        self.swf = SwfState::default();
        self.last_edit = None;
        Ok(r)
    }

    /// The open package's tables, or the error the tools all give.
    fn tables(&self) -> Result<&Tables, String> {
        self.open
            .as_ref()
            .ok_or_else(|| "no package is open (open one with studio_open_package)".to_string())
    }

    /// A package of the linked folder by name or path, any case.
    fn package_path(&self, want: &str) -> Result<String, String> {
        fn stem(p: &str) -> &str {
            p.rsplit(['/', '\\']).next().unwrap_or(p)
        }
        self.packages
            .iter()
            .find(|p| {
                p["name"]
                    .as_str()
                    .is_some_and(|n| n.eq_ignore_ascii_case(want))
                    || p["path"]
                        .as_str()
                        .is_some_and(|p| stem(p).eq_ignore_ascii_case(stem(want)))
                    || p["path"].as_str() == Some(want)
            })
            .and_then(|p| p["path"].as_str().map(str::to_string))
            .ok_or_else(|| format!("no package {want} in the linked folder"))
    }

    /// The map's levels as (name, path); the map must be open.
    async fn scene(&self) -> Result<Vec<(String, String)>, String> {
        let path = self
            .map
            .path
            .clone()
            .ok_or_else(|| "no map is open (open one with action open)".to_string())?;
        let scene = self.call("map.scene", json!({ "path": path })).await?;
        let levels = scene["levels"].as_array().cloned().unwrap_or_default();
        Ok(levels
            .iter()
            .map(|l| {
                (
                    l["name"].as_str().unwrap_or_default().to_string(),
                    l["path"].as_str().unwrap_or_default().to_string(),
                )
            })
            .collect())
    }

    /// One level's path by name, or the map's (persistent) first level.
    fn level_path(&self, name: Option<&str>) -> Result<String, String> {
        match name {
            Some(n) => self
                .map
                .levels
                .iter()
                .find(|(l, _)| l.eq_ignore_ascii_case(n))
                .map(|(_, p)| p.clone())
                .or_else(|| {
                    self.map
                        .levels
                        .first()
                        .filter(|_| n.eq_ignore_ascii_case("persistent"))
                        .map(|(_, p)| p.clone())
                })
                .ok_or_else(|| format!("no level {n} in this map")),
            None => self
                .map
                .levels
                .first()
                .map(|(_, p)| p.clone())
                .ok_or_else(|| "this map has no levels".to_string()),
        }
    }

    /// A movie of the open package, or the open movie: `index` or `object`
    /// (path or name), else the selection. Answers (package path, export).
    fn movie_of(&self, a: &J) -> Result<(String, u64), String> {
        if let Some((p, i)) = self.swf.movie.clone() {
            if a["index"].is_null() && a["object"].is_null() {
                return Ok((p, i));
            }
        }
        let t = self.tables()?;
        if let Some(p) = a["path"].as_str() {
            if t.path != p {
                return Err(format!(
                    "{p} is not the open package: open it with studio_open_package first"
                ));
            }
        }
        let index = match (a["index"].as_u64(), a["object"].as_str()) {
            (Some(i), _) => i,
            (None, Some(o)) => {
                let hits: Vec<usize> = (0..t.exports.len())
                    .filter(|&i| {
                        crate::studio::swf::is_movie(&t.exports[i].class) && {
                            let full = t.object_path(i);
                            let inner = full
                                .split_once('.')
                                .map(|(_, r)| r.to_string())
                                .unwrap_or_default();
                            full.eq_ignore_ascii_case(o)
                                || inner.eq_ignore_ascii_case(o)
                                || t.exports[i].name.eq_ignore_ascii_case(o)
                        }
                    })
                    .collect();
                match hits.as_slice() {
                    [i] => *i as u64,
                    [] => {
                        return Err(format!(
                            "no movie {o} in {} (action \"movies\" lists them)",
                            t.name
                        ))
                    }
                    many => {
                        return Err(format!(
                            "{o} names several movies: {}",
                            many.iter()
                                .map(|i| format!("{i} {}", t.object_path(*i)))
                                .collect::<Vec<_>>()
                                .join(", ")
                        ))
                    }
                }
            }
            _ => self
                .selected
                .filter(|&i| {
                    t.exports
                        .get(i)
                        .is_some_and(|e| crate::studio::swf::is_movie(&e.class))
                })
                .ok_or_else(|| {
                    "give index or object (action \"movies\" lists the movies)".to_string()
                })? as u64,
        };
        let e = t
            .exports
            .get(index as usize)
            .ok_or_else(|| format!("export {index} does not exist"))?;
        if !crate::studio::swf::is_movie(&e.class) {
            return Err(format!("export {index} is not a movie ({})", e.class));
        }
        Ok((t.path.clone(), index))
    }

    /// The movie's place after this call's `sprite`/`character`/`frame`.
    fn go_place(&mut self, a: &J) {
        let s = &mut self.swf;
        if let Some(sp) = a["sprite"].as_u64() {
            s.sprite = sp;
            s.character = None;
        }
        if let Some(c) = a["character"].as_u64() {
            s.character = Some(c);
        }
        if let Some(f) = a["frame"].as_u64() {
            s.frame = f;
        }
        if a["action"].as_str() == Some("open") {
            s.depth = a["depth"].as_u64().or(s.depth);
        }
    }

    /// The pending edit with `key`'s current value.
    fn set_edit(&mut self, edit: J) {
        let key = crate::studio::swf::edit_key(&edit);
        match self.swf.edits.iter_mut().find(|(k, _)| *k == key) {
            Some(slot) => slot.1 = edit,
            None => self.swf.edits.push((key, edit)),
        }
    }

    /// Merge a change into the pending place edit of a tag.
    fn edit_place(&mut self, sprite: u64, tag: u64, patch: J) {
        let key = format!("place|{sprite}|{tag}");
        let mut next = self
            .swf
            .edits
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, e)| e.clone())
            .unwrap_or_else(|| json!({}));
        for (k, v) in patch.as_object().into_iter().flatten() {
            if k == "matrix" && next["matrix"].is_object() {
                for (mk, mv) in v.as_object().into_iter().flatten() {
                    next["matrix"][mk] = mv.clone();
                }
            } else {
                next[k] = v.clone();
            }
        }
        next["kind"] = json!("place");
        next["sprite"] = json!(sprite);
        next["tag"] = json!(tag);
        self.set_edit(next);
    }

    fn pending(&self) -> J {
        J::Array(self.swf.edits.iter().map(|(_, e)| e.clone()).collect())
    }

    /// The movie's read parameters with this place's pending edits.
    fn at(&self, path: &str, index: u64) -> J {
        json!({ "path": path, "index": index, "edits": self.pending() })
    }

    /// The display list of the open sprite at the open frame: the movie's
    /// timeline read once, entries by depth, and its labels and actions.
    async fn swf_timeline(&self, path: &str, index: u64) -> Result<J, String> {
        let mut p = self.at(path, index);
        p["sprite"] = json!(self.swf.sprite);
        self.call("swf.timeline", p).await
    }

    /// The entry at `depth` of the open sprite and frame.
    async fn entry_at(&self, path: &str, index: u64, depth: Option<u64>) -> Result<J, String> {
        let depth =
            depth.ok_or_else(|| "give depth (action \"timeline\" lists them)".to_string())?;
        let tl = self.swf_timeline(path, index).await?;
        let frame = tl["frames"]
            .as_array()
            .and_then(|f| f.get(self.swf.frame as usize))
            .cloned()
            .unwrap_or_default();
        let list = frame.as_array().cloned().unwrap_or_default();
        list.iter()
            .find(|e| e["depth"].as_u64() == Some(depth))
            .cloned()
            .ok_or_else(|| format!("nothing at depth {depth} on frame {}", self.swf.frame))
    }

    // ----- tools -------------------------------------------------------------------

    async fn game_list(&self, _a: &J) -> Result<J, String> {
        Ok(super::games_json())
    }

    async fn game_open(&mut self, a: &J) -> Result<J, String> {
        let path = a["path"]
            .as_str()
            .ok_or_else(|| "missing path".to_string())?;
        let r = self.open_game(path).await?;
        Ok(
            json!({ "status": "open", "folder": self.folder, "packages": r["packages"].as_array().map(|p| p.len()).unwrap_or(0) }),
        )
    }

    async fn game_close(&mut self, _a: &J) -> Result<J, String> {
        // A fresh backend thread drops everything read from the folder; the
        // old one ends once its last in-flight call answered.
        let (backend, _events) = Backend::start();
        self.backend = backend;
        self.folder = None;
        self.packages = Vec::new();
        self.open = None;
        self.selected = None;
        self.map = MapState::default();
        self.swf = SwfState::default();
        self.last_edit = None;
        Ok(json!({ "status": "closed" }))
    }

    async fn open_package(&mut self, a: &J) -> Result<J, String> {
        let want = a["package"]
            .as_str()
            .ok_or_else(|| "missing package".to_string())?;
        let path = self.package_path(want)?;
        let r = self.call("package.open", json!({ "path": path })).await?;
        self.open = Some(Tables::from_json(&path, &r));
        self.selected = None;
        self.swf = SwfState::default();
        Ok(
            json!({ "status": "open", "path": path, "name": r["name"], "exports": r["exports"]["names"].as_array().map(|n| n.len()).unwrap_or(0), "dirty": r["dirty"] }),
        )
    }

    async fn select(&mut self, a: &J) -> Result<J, String> {
        // The lookup runs inside the borrow of `open`, then the selection is kept.
        let out = {
            let t = self.tables()?;
            let i = match (a["index"].as_u64(), a["name"].as_str()) {
                (Some(i), _) => i as usize,
                (None, Some(n)) => (0..t.exports.len())
                    .find(|&i| {
                        t.exports[i].name.eq_ignore_ascii_case(n)
                            || t.object_path(i).eq_ignore_ascii_case(n)
                    })
                    .ok_or_else(|| format!("no object {n}"))?,
                _ => return Err("give index or name".into()),
            };
            if i >= t.exports.len() {
                return Err(format!("export {i} is out of range"));
            }
            (i, t.object_path(i), t.exports[i].class.clone())
        };
        self.selected = Some(out.0);
        Ok(json!({ "index": out.0, "path": out.1, "class": out.2 }))
    }

    async fn state(&self) -> Result<J, String> {
        let changes = self.call("mod.changes", json!({})).await;
        let unsaved: Vec<String> = changes
            .as_ref()
            .map(|c| {
                c.as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|f| f["target"].as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let open = self.open.as_ref().map(|t| {
            let sel = self.selected.filter(|&i| i < t.exports.len()).map(
                |i| json!({ "index": i, "path": t.object_path(i), "class": t.exports[i].class }),
            );
            json!({ "path": t.path, "name": t.name, "exports": t.exports.len(), "selected": sel })
        });
        let map = self.map.path.as_ref().map(|p| {
            json!({
                "path": p, "levels": self.map.levels.iter().map(|(n, _)| n).collect::<Vec<_>>(),
                "selected": self.map.selected.as_ref().map(|(l, e)| json!({ "level": level_name(&self.map.levels, l), "export": e })),
                "kismet": self.map.kismet.as_ref().map(|(l, s)| json!({ "level": level_name(&self.map.levels, l), "sequence": s })),
                "matinee": self.map.matinee.as_ref().map(|(l, e)| json!({ "level": level_name(&self.map.levels, l), "export": e })),
            })
        });
        let movie = self.swf.movie.as_ref().map(|(p, i)| {
            json!({ "path": p, "index": i, "sprite": self.swf.sprite, "character": self.swf.character, "frame": self.swf.frame, "depth": self.swf.depth, "pending": self.swf.edits.len(), "hiddenLayers": self.swf.hidden })
        });
        Ok(json!({
            "headless": true,
            "folder": self.folder,
            "packages": self.packages.len(),
            "view": self.view,
            "open": open,
            "unsaved": unsaved,
            "map": map,
            "movie": movie,
        }))
    }

    async fn open_table(&self, a: &J) -> Result<J, String> {
        let table = a["table"]
            .as_str()
            .ok_or_else(|| "missing table".to_string())?;
        let doc = a["doc"].as_str().unwrap_or("assembly");
        // The workspace's documents open on first use.
        self.call("mcts.open", json!({})).await?;
        let mut rows = self
            .call(
                "mcts.rows",
                json!({ "doc": doc, "table": table, "limit": 200 }),
            )
            .await?;
        if let Some(row) = a["row"].as_u64() {
            rows["at"] = json!(row);
        }
        Ok(rows)
    }

    /// The mod build: the changed files cooked into a staging folder, packed
    /// (and signed, when a key is installed) into `out` — what the window's
    /// Build does into the project's builds folder.
    async fn build(&self, a: &J) -> Result<J, String> {
        let out = a["out"]
            .as_str()
            .ok_or_else(|| "give out: the .tempest file to write".to_string())?;
        let changes = self.call("mod.changes", json!({})).await?;
        let files = changes.as_array().cloned().unwrap_or_default();
        if files.is_empty() {
            return Ok(json!({ "built": 0, "note": "nothing changed: edit files first" }));
        }
        // One item per target, its chosen source: unsaved edits, then the
        // newest copy, then the in-place save; whole when there is no base.
        let mut targets: Vec<(String, Vec<J>)> = Vec::new();
        for f in files {
            match targets
                .iter_mut()
                .find(|(t, _)| *t == f["target"].as_str().unwrap_or_default())
            {
                Some((_, srcs)) => srcs.push(f),
                None => targets.push((
                    f["target"].as_str().unwrap_or_default().to_string(),
                    vec![f],
                )),
            }
        }
        let rank = |o: &str| match o {
            "unsaved" => 0,
            "copy" => 1,
            _ => 2,
        };
        let items: Vec<J> = targets
            .iter()
            .filter_map(|(_, srcs)| {
                let f = srcs.iter().min_by_key(|f| rank(f["origin"].as_str().unwrap_or("")))?.clone();
                Some(json!({ "id": f["id"], "source": f["source"], "target": f["target"], "kind": f["kind"], "mode": if f["base"]["kind"] == "new" { "whole" } else { "delta" } }))
            })
            .collect();
        let id = a["id"].as_str().unwrap_or("mod");
        let staging = std::env::temp_dir()
            .join("tempest-studio-native")
            .join("mcp-staging")
            .join(id);
        let req = json!({
            "dir": staging.to_string_lossy(), "id": id, "name": a["name"].as_str().unwrap_or(id), "version": a["version"].as_str().unwrap_or("1.0.0"),
            "compression": a["compression"].as_str().unwrap_or("small"), "items": items, "tool": "tempest-studio", "toolVersion": env!("CARGO_PKG_VERSION"),
        });
        let cooked = self.call("mod.cook", req).await?;
        if let Some(parent) = std::path::Path::new(out).parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let pack = |args: Vec<String>| {
            crate::studio::cooker::run_cli_split(&args).map(|(code, o, e)| (code, o + &e))
        };
        let packed = pack(vec![
            "pack".into(),
            staging.to_string_lossy().to_string(),
            out.to_string(),
        ])?;
        if packed.0 != 0 {
            return Err(format!("tempest mod pack failed: {}", packed.1.trim()));
        }
        let mut answer = json!({ "built": cooked["entries"].as_array().map(|e| e.len()).unwrap_or(0), "out": out, "signed": false });
        if crate::studio::cooker::signing_key().exists() {
            let signed = pack(vec!["sign".into(), out.to_string()])?;
            if signed.0 != 0 {
                return Err(format!("signing failed: {}", signed.1.trim()));
            }
            answer["signed"] = json!(true);
        }
        Ok(answer)
    }

    async fn mod_tool(&self, a: &J) -> Result<J, String> {
        match a["action"].as_str().unwrap_or("status") {
            "refresh" | "status" => {
                let changes = self.call("mod.changes", json!({})).await?;
                let files: Vec<J> = changes
                    .as_array()
                    .cloned()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|f| json!({ "target": f["target"], "rel": f["rel"], "kind": f["kind"], "script": f["script"], "origin": f["origin"], "base": f["base"]["kind"] }))
                    .collect();
                Ok(json!({ "count": files.len(), "files": files }))
            }
            "build" => self.build(a).await,
            other => Err(format!("unknown action {other}")),
        }
    }

    // ----- the movie tool ------------------------------------------------------------

    async fn swf_tool(&mut self, a: J) -> Result<J, String> {
        let action = a["action"].as_str().unwrap_or("status").to_string();
        if action == "compile" {
            let p = match (a["source"].as_str(), a["pcode"].as_str()) {
                (Some(s), _) => json!({ "source": s }),
                (None, Some(p)) => json!({ "pcode": p }),
                _ => return Err("give source (ActionScript) or pcode".into()),
            };
            return self.call("swf.compile", p).await;
        }
        if action == "movies" {
            let here: Vec<J> = self
                .open
                .as_ref()
                .map(|t| {
                    (0..t.exports.len())
                        .filter(|&i| crate::studio::swf::is_movie(&t.exports[i].class))
                        .map(|i| json!({ "package": t.path, "index": i, "path": t.object_path(i), "class": t.exports[i].class }))
                        .collect()
                })
                .unwrap_or_default();
            let Some(q) = a["query"].as_str() else {
                return Ok(json!({ "openPackage": here }));
            };
            let mut workspace = Vec::new();
            let mut truncated = false;
            for class in ["SwfMovie", "GFxMovieInfo"] {
                let r = self.call("workspace.search", json!({ "query": q, "class": class, "limit": a["limit"].as_u64().unwrap_or(100) })).await?;
                workspace.extend(r["results"].as_array().cloned().unwrap_or_default());
                truncated |= r["truncated"].as_bool() == Some(true);
            }
            return Ok(
                json!({ "openPackage": here, "workspace": workspace, "truncated": truncated }),
            );
        }
        let (path, index) = self.movie_of(&a)?;
        self.swf.movie = Some((path.clone(), index));
        self.go_place(&a);
        let at = self.at(&path, index);
        let r: Result<J, String> = match action.as_str() {
            "open" | "status" => async {
                let info = self.call("swf.info", at).await?;
                Ok(json!({
                    "movie": { "path": path, "index": index, "size": { "width": info["width"], "height": info["height"] }, "frameRate": info["frameRate"], "frames": info["frames"], "version": info["version"],
                               "characters": info["characters"].as_array().map(|c| c.len()).unwrap_or(0), "texts": info["texts"].as_array().map(|c| c.len()).unwrap_or(0), "scripts": info["scripts"].as_array().map(|c| c.len()).unwrap_or(0), "images": info["images"].as_array().map(|c| c.len()).unwrap_or(0) },
                    "place": { "sprite": self.swf.sprite, "character": self.swf.character, "frame": self.swf.frame, "depth": self.swf.depth, "objects": 0 },
                    "pending": self.pending(), "hiddenLayers": self.swf.hidden,
                }))
            }
            .await,
            "tree" => async {
                let tree = self.call("swf.tree", at).await?;
                let kind = a["kind"].as_str();
                let q = a["query"].as_str().map(|q| q.to_ascii_lowercase());
                let mut chars: Vec<J> = tree["characters"].as_array().cloned().unwrap_or_default();
                if let Some(k) = kind {
                    chars.retain(|c| c["kind"].as_str() == Some(k));
                }
                if let Some(q) = q {
                    chars.retain(|c| c.to_string().to_ascii_lowercase().contains(&q));
                }
                let total = chars.len();
                let offset = a["offset"].as_u64().unwrap_or(0) as usize;
                let n = a["limit"].as_u64().map(|n| n as usize).unwrap_or(200);
                Ok(json!({ "stage": tree["stage"], "rootFrames": tree["rootFrames"], "labels": tree["labels"], "total": total, "offset": offset, "items": chars.into_iter().skip(offset).take(n).collect::<Vec<_>>() }))
            }
            .await,
            "timeline" => async {
                let tl = self.swf_timeline(&path, index).await?;
                let frames = tl["frames"].as_array().cloned().unwrap_or_default();
                let frame = frames.get(self.swf.frame as usize).cloned().unwrap_or_default();
                Ok(json!({ "sprite": self.swf.sprite, "frame": self.swf.frame, "frames": frames.len(), "labels": tl["labels"], "actions": tl["actions"], "objects": frame }))
            }
            .await,
            "info" => async {
                let info = self.call("swf.info", at).await?;
                let section = a["section"].as_str().unwrap_or("texts");
                let q = a["query"].as_str().map(|q| q.to_ascii_lowercase());
                let offset = a["offset"].as_u64().unwrap_or(0) as usize;
                let limit = a["limit"].as_u64().map(|n| n as usize).unwrap_or(100);
                let page = |mut items: Vec<J>| {
                    if let Some(q) = &q {
                        items.retain(|x| x.to_string().to_ascii_lowercase().contains(q));
                    }
                    let total = items.len();
                    json!({ "total": total, "offset": offset, "items": items.into_iter().skip(offset).take(limit).collect::<Vec<_>>() })
                };
                Ok(match section {
                    "texts" => {
                        let mut items = info["texts"].as_array().cloned().unwrap_or_default();
                        for t in &mut items {
                            let tag = t["tag"].as_u64().unwrap_or(0);
                            t["text"] = self.edited_value("text", tag, t["text"].clone());
                        }
                        page(items)
                    }
                    "scripts" => page(info["scripts"].as_array().cloned().unwrap_or_default()),
                    "images" => {
                        let mut items = info["images"].as_array().cloned().unwrap_or_default();
                        for im in &mut items {
                            let tag = im["tag"].as_u64().unwrap_or(0);
                            im["fileName"] = self.edited_value("image", tag, im["fileName"].clone());
                        }
                        page(items)
                    }
                    "linkage" => json!({ "exports": info["exports"], "imports": info["imports"] }),
                    "tags" => page(info["tags"].as_array().cloned().unwrap_or_default()),
                    s => return Err(format!("unknown section {s}")),
                })
            }
            .await,
            "script" | "setScript" => async {
                let info = self.call("swf.info", at).await?;
                let scripts = info["scripts"].as_array().cloned().unwrap_or_default();
                let sc = match (a["key"].as_str(), a["tag"].as_u64()) {
                    (Some(k), _) => scripts.iter().find(|s| s["key"] == k),
                    (None, Some(t)) => scripts.iter().find(|s| s["owner"].as_u64() == Some(0) && s["tag"].as_u64() == Some(t) && s["loc"]["event"].is_null()),
                    _ => None,
                }
                .cloned()
                .ok_or_else(|| "give key (info section scripts lists them) or a root tag".to_string())?;
                if action == "setScript" {
                    let (edit, check) = match (a["source"].as_str(), a["pcode"].as_str()) {
                        (Some(s), _) => (json!({ "kind": "script", "loc": sc["loc"], "source": s }), json!({ "source": s })),
                        (None, Some(p)) => (json!({ "kind": "pcode", "loc": sc["loc"], "pcode": p }), json!({ "pcode": p })),
                        _ => return Err("give source (ActionScript) or pcode".into()),
                    };
                    // Compiled first, like the editor: a pending edit that
                    // does not compile would fail every view.
                    self.call("swf.compile", check).await?;
                    self.set_edit(edit);
                    return Ok(json!({ "pending": self.pending(), "key": sc["key"] }));
                }
                let mut p = self.at(&path, index);
                p["loc"] = sc["loc"].clone();
                let mut r = self.call("swf.script", p).await?;
                r["key"] = sc["key"].clone();
                r["kind"] = sc["kind"].clone();
                Ok(r)
            }
            .await,
            "edit" => async {
                let e = self.entry_at(&path, index, a["depth"].as_u64()).await?;
                let sprite = self.swf.sprite;
                self.swf.depth = e["depth"].as_u64();
                // The timeline is read with the pending edits applied, so the
                // entry's tags are the edited ones already.
                let target = e["matrixBy"].as_u64().unwrap_or(0);
                let has = |k: &str| a[k].is_number();
                if a["matrix"].is_object() {
                    let mut m = e["matrix"].clone();
                    for (k, v) in a["matrix"].as_object().into_iter().flatten() {
                        m[k] = v.clone();
                    }
                    self.edit_place(sprite, target, json!({ "matrix": m }));
                } else if ["x", "y", "dx", "dy", "scaleX", "scaleY", "rotation", "skew"].iter().any(|k| has(k)) {
                    let mut d = crate::studio::swf::geom::decompose(&crate::studio::swf::geom::M::from_json(&e["matrix"]));
                    let f = |k: &str| a[k].as_f64();
                    d.x = f("x").unwrap_or(d.x) + f("dx").unwrap_or(0.0);
                    d.y = f("y").unwrap_or(d.y) + f("dy").unwrap_or(0.0);
                    d.sx = f("scaleX").unwrap_or(d.sx);
                    d.sy = f("scaleY").unwrap_or(d.sy);
                    d.rot = f("rotation").unwrap_or(d.rot);
                    d.skew = f("skew").unwrap_or(d.skew);
                    self.edit_place(sprite, target, json!({ "matrix": crate::studio::swf::geom::compose(&d).json() }));
                }
                if let Some(al) = a["alpha"].as_f64() {
                    let base = if e["cxform"].is_object() { e["cxform"].clone() } else { json!({ "mul": [1.0, 1.0, 1.0, 1.0], "add": [0, 0, 0, 0] }) };
                    let mut mul: Vec<f64> = (0..4).map(|i| base["mul"][i].as_f64().unwrap_or(1.0)).collect();
                    mul[3] = (al / 100.0).clamp(0.0, 1.0);
                    let add: Vec<f64> = (0..4).map(|i| base["add"][i].as_f64().unwrap_or(0.0)).collect();
                    let identity = mul.iter().all(|m| *m == 1.0) && add.iter().all(|x| *x == 0.0);
                    let tag = e["changedBy"].as_u64().unwrap_or(0);
                    self.edit_place(sprite, tag, json!({ "cxform": if identity { J::Null } else { json!({ "mul": mul, "add": add }) } }));
                }
                if a.get("cxform").is_some() {
                    let tag = e["changedBy"].as_u64().unwrap_or(0);
                    self.edit_place(sprite, tag, json!({ "cxform": a["cxform"] }));
                }
                if let Some(n) = a["name"].as_str() {
                    let tag = e["placedBy"].as_u64().unwrap_or(0);
                    let n = n.trim();
                    self.edit_place(sprite, tag, json!({ "name": if n.is_empty() { J::Null } else { J::from(n) } }));
                }
                Ok(json!({ "object": self.entry_at(&path, index, self.swf.depth).await?, "pending": self.swf.edits.len() }))
            }
            .await,
            "remove" | "revert" => async {
                let e = self.entry_at(&path, index, a["depth"].as_u64()).await?;
                let sprite = self.swf.sprite;
                // Every tag of this stream that placed or changed the object.
                let tl = self.swf_timeline(&path, index).await?;
                let mut tags = std::collections::BTreeSet::new();
                for list in tl["frames"].as_array().into_iter().flatten().flat_map(|f| f.as_array().into_iter().flatten()) {
                    if e["depth"].is_null() || list["depth"] != e["depth"] || list["placedBy"] != e["placedBy"] {
                        continue;
                    }
                    for k in ["placedBy", "matrixBy", "changedBy"] {
                        tags.extend(list[k].as_u64());
                    }
                }
                for tag in tags {
                    if action == "revert" {
                        self.swf.edits.retain(|(k, _)| *k != format!("place|{sprite}|{tag}"));
                    } else {
                        self.swf.edits.retain(|(k, _)| *k != format!("place|{sprite}|{tag}"));
                        self.set_edit(json!({ "kind": "deletePlace", "sprite": sprite, "tag": tag }));
                    }
                }
                if action == "remove" {
                    self.swf.depth = None;
                    Ok(json!({ "removed": e["depth"], "pending": self.pending() }))
                } else {
                    Ok(json!({ "object": self.entry_at(&path, index, e["depth"].as_u64()).await?, "pending": self.swf.edits.len() }))
                }
            }
            .await,
            "text" => async {
                let kind = a["kind"].as_str().unwrap_or("text");
                if !matches!(kind, "text" | "string" | "image") {
                    return Err("kind is text (edit-text field), string (script string) or image (external image file name)".into());
                }
                let (Some(tag), Some(text)) = (a["tag"].as_u64(), a["text"].as_str()) else { return Err("give tag and text".into()) };
                if kind == "string" && a["index"].is_null() {
                    return Err("a script string needs its index".into());
                }
                let mut e = json!({ "kind": kind, "tag": tag, "text": text });
                if kind == "string" {
                    e["index"] = a["index"].clone();
                }
                self.set_edit(e);
                Ok(json!({ "pending": self.pending() }))
            }
            .await,
            "layers" => {
                let list = |k: &str| a[k].as_array().map(|v| v.iter().filter_map(|x| x.as_u64()).collect::<Vec<_>>()).unwrap_or_default();
                if a["showAll"] == true {
                    self.swf.hidden.clear();
                }
                let solo = a["solo"].as_array().map(|v| v.iter().filter_map(|x| x.as_u64()).collect::<Vec<_>>());
                if let Some(solo) = solo {
                    self.swf.hidden.retain(|d| solo.contains(d));
                }
                for d in list("hide") {
                    self.swf.hidden.push(d);
                }
                self.swf.hidden.retain(|d| !list("show").contains(d));
                self.swf.hidden.sort();
                self.swf.hidden.dedup();
                Ok(json!({ "sprite": self.swf.sprite, "hidden": self.swf.hidden, "note": "layers change what the editor draws; nothing is written" }))
            }
            "apply" => async {
                if self.swf.edits.is_empty() {
                    return Ok(json!({ "applied": 0, "note": "nothing is pending" }));
                }
                let r = self.call("swf.apply", json!({ "path": path, "index": index, "edits": self.pending() })).await?;
                self.swf.edits.clear();
                let mut r = r;
                r["note"] = json!("the package is changed in memory: save it (upk_call package.save) or build the mod (studio_mod)");
                Ok(r)
            }
            .await,
            "discard" => {
                self.swf.edits.clear();
                Ok(json!({ "pending": 0, "note": "the pending edits are dropped" }))
            }
            "character" => async {
                let id = a["character"].as_u64().ok_or_else(|| "give character (action tree lists them)".to_string())?;
                self.swf.character = Some(id);
                let mut p = self.at(&path, index);
                p["id"] = json!(id);
                let mut r = self.call("swf.character", p).await?;
                r["id"] = json!(id);
                Ok(r)
            }
            .await,
            "shapeStyle" => async {
                let (tag, _) = self.defined(&a, "shape").await?;
                let (Some(k), Some(v)) = (a["styleKey"].as_str(), a["value"].as_str()) else { return Err("give styleKey and value (action character lists the keys)".into()) };
                self.set_edit(json!({ "kind": "shapeColor", "tag": tag, "key": k, "value": v }));
                Ok(json!({ "pending": self.pending() }))
            }
            .await,
            "shapeSvg" => async {
                let (tag, _) = self.defined(&a, "shape").await?;
                let svg = match (a["svg"].as_str(), a["file"].as_str()) {
                    (Some(s), _) => s.to_string(),
                    (None, Some(f)) => std::fs::read_to_string(f).map_err(|e| e.to_string())?,
                    _ => return Err("give svg (the document) or file".into()),
                };
                // A redraw makes its colour edits no longer apply.
                self.swf.edits.retain(|(k, _)| !k.starts_with(&format!("shapeColor|{tag}|")) && k != &format!("shapeSvg|{tag}"));
                self.set_edit(json!({ "kind": "shapeSvg", "tag": tag, "svg": svg, "fit": a["fit"].as_bool().unwrap_or(true) }));
                Ok(json!({ "pending": self.pending() }))
            }
            .await,
            "editText" => async {
                let (tag, _) = self.defined(&a, "edittext").await?;
                if !a["props"].is_object() {
                    return Err("give props (action character lists them)".into());
                }
                let mut merged = self
                    .swf
                    .edits
                    .iter()
                    .find(|(k, _)| k == &format!("editText|{tag}"))
                    .map(|(_, e)| e["props"].clone())
                    .filter(|p| p.is_object())
                    .unwrap_or_else(|| json!({}));
                for (k, v) in a["props"].as_object().into_iter().flatten() {
                    merged[k] = v.clone();
                }
                self.set_edit(json!({ "kind": "editText", "tag": tag, "props": merged }));
                Ok(json!({ "pending": self.pending() }))
            }
            .await,
            "staticText" => async {
                let (tag, _) = self.defined(&a, "text").await?;
                let record = a["record"].as_u64().ok_or_else(|| "give record and text and/or color".to_string())?;
                let mut e = json!({ "kind": "staticText", "tag": tag, "record": record });
                if let Some(t) = a["text"].as_str() {
                    e["text"] = json!(t);
                }
                if let Some(c) = a["color"].as_str() {
                    e["color"] = json!(c);
                }
                if e.as_object().is_some_and(|o| o.len() <= 3) {
                    return Err("give record and text and/or color".into());
                }
                self.set_edit(e);
                Ok(json!({ "pending": self.pending() }))
            }
            .await,
            "addGlyphs" => async {
                let (tag, _) = self.defined(&a, "font").await?;
                let (Some(file), Some(chars)) = (a["file"].as_str(), a["chars"].as_str()) else { return Err("give file (TrueType/OpenType) and chars".into()) };
                self.set_edit(json!({ "kind": "fontGlyphs", "tag": tag, "file": file, "chars": chars }));
                Ok(json!({ "pending": self.pending() }))
            }
            .await,
            "export" => async {
                let file = a["file"].as_str().ok_or_else(|| "give file (where to write)".to_string())?;
                let format = a["format"].as_str().unwrap_or("svg");
                if matches!(format, "ttf" | "sound" | "binary") {
                    let id = a["character"].as_u64().ok_or_else(|| format!("{format} needs character"))?;
                    let r = self.call("swf.export", json!({ "path": path, "index": index, "format": format, "id": id, "out": file, "edits": self.pending() })).await?;
                    return Ok(r);
                }
                let frame = a["frame"].as_u64().unwrap_or(self.swf.frame);
                let target = match (a["character"].as_u64(), a["sprite"].as_u64()) {
                    (Some(c), _) => json!({ "kind": "character", "id": c }),
                    (None, Some(s)) if s != 0 => json!({ "kind": "frame", "id": s, "frame": frame }),
                    _ => json!({ "kind": "root", "frame": frame }),
                };
                if format == "svg" {
                    return self.call("swf.export", json!({ "path": path, "index": index, "format": "svg", "target": target, "out": file, "edits": self.pending() })).await;
                }
                if format != "png" {
                    return Err(format!("unknown export format {format}"));
                }
                // A PNG is rendered by Ruffle, off-screen, as the window's editor does.
                let (png, w, h) = crate::studio::swf::MovieEditor::render_png(
                    self.backend.clone(),
                    json!({ "path": path, "index": index, "target": target, "edits": self.pending() }),
                    a["scale"].as_u64().unwrap_or(1) as u32,
                    None,
                )
                .await?;
                std::fs::write(file, &png).map_err(|e| e.to_string())?;
                Ok(json!({ "out": file, "width": w, "height": h, "bytes": png.len() }))
            }
            .await,
            "addImage" => async {
                let file = a["file"].as_str().ok_or_else(|| "give file (a PNG or DDS)".to_string())?.to_string();
                let mut p = self.at(&path, index);
                p["file"] = json!(file);
                p["name"] = json!(a["texture"].as_str().unwrap_or(""));
                p["shape"] = json!(a["shape"].as_bool().unwrap_or(true));
                if a["place"].as_bool().unwrap_or(true) {
                    p["place"] = json!({ "sprite": self.swf.sprite, "frame": self.swf.frame, "x": a["x"].as_f64().unwrap_or(0.0), "y": a["y"].as_f64().unwrap_or(0.0), "name": a["name"].as_str().unwrap_or("") });
                }
                let r = self.call("swf.addImage", p).await?;
                Ok(json!({ "added": r, "note": "the package is changed in memory: save it (upk_call package.save) or build the mod (studio_mod)" }))
            }
            .await,
            "replaceImage" | "exportImage" => async {
                let info = self.call("swf.info", at).await?;
                let image = match (a["tag"].as_u64(), a["character"].as_u64()) {
                    (Some(t), _) => info["images"].as_array().into_iter().flatten().find(|i| i["tag"].as_u64() == Some(t)).cloned(),
                    (None, Some(c)) => info["images"].as_array().into_iter().flatten().find(|i| i["id"] == c).cloned(),
                    _ => None,
                }
                .ok_or_else(|| "give the image's character or tag (info section images)".to_string())?;
                let file_name = self.edited_value("image", image["tag"].as_u64().unwrap_or(0), image["fileName"].clone()).as_str().map(str::to_string).unwrap_or_default();
                let stem = file_name.rsplit(['/', '\\']).next().unwrap_or(file_name.as_str());
                let stem = stem.rsplit_once('.').map(|(s, _)| s).unwrap_or(stem).to_ascii_lowercase();
                let texture = self
                    .open
                    .as_ref()
                    .and_then(|t| (0..t.exports.len()).find(|&i| t.exports[i].class.eq_ignore_ascii_case("texture2d") && t.exports[i].name.to_ascii_lowercase() == stem))
                    .ok_or_else(|| format!("no Texture2D for {file_name} in the package"))?;
                if action == "exportImage" {
                    return self.call("texture.export", json!({ "path": path, "index": texture, "out": a["file"].as_str().ok_or_else(|| "give file".to_string())? })).await;
                }
                let r = self.call("texture.import", json!({ "path": path, "index": texture, "file": a["file"].as_str().ok_or_else(|| "give file".to_string())?, "keepAlpha": true, "padBlocks": true })).await?;
                Ok(json!({ "imported": r, "drawnAt": { "width": image["width"], "height": image["height"] } }))
            }
            .await,
            other => Err(format!("unknown action {other}")),
        };
        r
    }

    /// A pending text/image value, else the original.
    fn edited_value(&self, kind: &str, tag: u64, original: J) -> J {
        self.swf
            .edits
            .iter()
            .find(|(k, _)| k == &format!("{kind}|{tag}|0"))
            .map(|(_, e)| e["text"].clone())
            .unwrap_or(original)
    }

    /// The character an action edits, with its defining tag.
    async fn defined(&self, a: &J, want: &str) -> Result<(u64, u64), String> {
        let id = a["character"]
            .as_u64()
            .ok_or_else(|| "give character (action tree lists them)".to_string())?;
        let Some((path, index)) = self.swf.movie.clone() else {
            return Err("no movie is open".into());
        };
        let tree = self.call("swf.tree", self.at(&path, index)).await?;
        let c = tree["characters"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|c| c["id"].as_u64() == Some(id))
            .cloned()
            .ok_or_else(|| format!("no character {id}"))?;
        if c["kind"].as_str() != Some(want) {
            return Err(format!(
                "character {id} is a {}, not a {want}",
                c["kind"].as_str().unwrap_or("?")
            ));
        }
        let tag = c["tag"]
            .as_u64()
            .ok_or_else(|| format!("character {id} is imported from another movie"))?;
        Ok((id, tag))
    }

    // ----- the map tool ---------------------------------------------------------------

    async fn map_tool(&mut self, a: J) -> Result<J, String> {
        let action = a["action"].as_str().unwrap_or("levels").to_string();
        if self.map.path.is_none() && !matches!(action.as_str(), "list" | "open") {
            return Err("no map is open (open one with action open)".into());
        }
        let num = |k: &str| a[k].as_f64();
        let export = || {
            a["export"]
                .as_u64()
                .map(|e| e as usize)
                .ok_or_else(|| "give export".to_string())
        };
        let brief = |level: &str, x: &J| {
            json!({ "level": level, "export": x["export"], "name": x["name"], "class": x["class"], "category": x["category"],
                    "edit": if x["edit"] == "component" { "component" } else { "actor" }, "location": x["location"], "rotation": x["rotation"], "info": x["info"] })
        };
        match action.as_str() {
            "list" => self.call("map.list", json!({})).await,
            "open" => async {
                let want = a["path"].as_str().ok_or_else(|| "give path".to_string())?;
                let list = self.call("map.list", json!({})).await?;
                let path = list["maps"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|m| m["path"] == json!(want) || m["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(want) || n.trim_end_matches(".upk").eq_ignore_ascii_case(want)))
                    .and_then(|m| m["path"].as_str().map(str::to_string))
                    .unwrap_or_else(|| want.to_string());
                self.map = MapState { path: Some(path), ..MapState::default() };
                self.map.levels = self.scene().await?;
                self.levels(&a).await
            }
            .await,
            "levels" => self.levels(&a).await,
            "actors" => async {
                let scene = self.map_scene().await?;
                let q = a["filter"].as_str().unwrap_or("").to_ascii_lowercase();
                let want_level = a["level"].as_str().map(str::to_string);
                let mut rows = Vec::new();
                for l in scene["levels"].as_array().cloned().unwrap_or_default() {
                    let lp = l["path"].as_str().unwrap_or_default().to_string();
                    let name = l["name"].as_str().unwrap_or_default().to_string();
                    if want_level.as_ref().is_some_and(|w| !w.eq_ignore_ascii_case(&name)) {
                        continue;
                    }
                    for x in l["actors"].as_array().cloned().unwrap_or_default() {
                        if a["category"].as_str().is_some_and(|c| c != x["category"].as_str().unwrap_or("")) || (!q.is_empty() && !x["name"].as_str().unwrap_or_default().to_ascii_lowercase().contains(&q) && !x["class"].as_str().unwrap_or_default().to_ascii_lowercase().contains(&q)) {
                            continue;
                        }
                        rows.push(brief(&lp, &x));
                    }
                }
                let total = rows.len();
                Ok(json!({ "total": total, "actors": rows.into_iter().take(500).collect::<Vec<_>>() }))
            }
            .await,
            "select" => async {
                let l = self.level_path(a["level"].as_str())?;
                let e = export()?;
                let scene = self.call("map.scene", json!({ "path": l })).await?;
                let x = scene["levels"].as_array().into_iter().flatten().flat_map(|lv| lv["actors"].as_array().into_iter().flatten()).find(|x| x["export"].as_u64() == Some(e as u64)).cloned().ok_or_else(|| "no such actor in that level".to_string())?;
                self.map.selected = Some((l.clone(), e as u64));
                Ok(json!({ "selected": brief(&l, &x) }))
            }
            .await,
            "move" => async {
                let l = self.level_path(a["level"].as_str())?;
                let e = export()?;
                let scene = self.call("map.scene", json!({ "path": l.clone() })).await?;
                let x = scene["levels"].as_array().into_iter().flatten().flat_map(|lv| lv["actors"].as_array().into_iter().flatten()).find(|x| x["export"].as_u64() == Some(e as u64)).cloned().ok_or_else(|| "no such actor in that level".to_string())?;
                let v3 = |k: &str| a[k].as_array().filter(|x| x.len() == 3).map(|x| [x[0].as_f64().unwrap_or(0.0), x[1].as_f64().unwrap_or(0.0), x[2].as_f64().unwrap_or(0.0)]);
                let parent = if x["edit"] == "component" { x["parent"].as_u64() } else { None };
                let r = self.call("map.setTransform", json!({ "path": l, "index": e, "location": v3("location"), "rotation": v3("rotation"), "parent": parent })).await?;
                self.last_edit = Some(self.level_path(a["level"].as_str())?);
                self.map.selected = Some((self.last_edit.clone().unwrap(), e as u64));
                Ok(json!({ "moved": r["row"], "dirty": r["dirty"] }))
            }
            .await,
            "show" => Ok(json!({ "note": "categories, levels and shading change what the window draws; a headless server has nothing to show" })),
            "kismet" => async {
                let l = self.level_path(a["level"].as_str())?;
                let seq = a["sequence"].as_u64();
                let mut out = json!({ "level": l, "sequences": self.call("kismet.sequences", json!({ "path": l.clone() })).await?["sequences"] });
                if let Some(s) = seq {
                    self.map.kismet = Some((l, s));
                }
                if let Some((l, s)) = self.map.kismet.clone() {
                    out["graph"] = self.call("kismet.graph", json!({ "path": l, "index": s })).await?;
                }
                Ok(out)
            }
            .await,
            "link" | "unlink" => async {
                let (l, s) = self.map.kismet.clone().ok_or_else(|| "no Kismet sequence is open (action kismet opens one)".to_string())?;
                let mut p = json!({ "path": l, "sequence": s, "from": a["from"], "to": a["to"] });
                for k in ["output", "input", "variable"] {
                    if !a[k].is_null() {
                        p[k] = a[k].clone();
                    }
                }
                if action == "unlink" {
                    p["remove"] = json!(true);
                }
                self.last_edit = Some(l);
                self.call("kismet.link", p).await
            }
            .await,
            "palette" => async {
                let r = self.call("kismet.palette", json!({ "path": self.map.path.clone() })).await?;
                Ok(json!(r["classes"].as_array().cloned().unwrap_or_default().into_iter().map(|c| json!({ "class": c["class"], "kind": c["kind"], "count": c["count"] })).collect::<Vec<_>>()))
            }
            .await,
            "addNode" => async {
                let (l, s) = self.map.kismet.clone().ok_or_else(|| "no Kismet sequence is open (action kismet opens one)".to_string())?;
                let want = a["nodeClass"].as_str().ok_or_else(|| "give nodeClass".to_string())?.to_ascii_lowercase();
                let pal = self.call("kismet.palette", json!({ "path": l.clone() })).await?;
                let c = pal["classes"].as_array().cloned().unwrap_or_default().into_iter().find(|c| c["class"].as_str() == Some(want.as_str())).ok_or_else(|| format!("no example of {want} in this folder (see palette)"))?;
                self.last_edit = Some(l.clone());
                let r = self
                    .call("kismet.add", json!({ "path": l, "sequence": s, "example": c["example"], "x": a["x"], "y": a["y"], "originator": a["originator"], "object": a["object"] }))
                    .await?;
                Ok(json!({ "added": r["added"], "node": r["nodes"].as_array().into_iter().flatten().find(|n| n["export"].as_u64() == r["added"].as_u64()) }))
            }
            .await,
            "removeNode" => async {
                let (l, s) = self.map.kismet.clone().ok_or_else(|| "no Kismet sequence is open (action kismet opens one)".to_string())?;
                let node = a["node"].as_u64().ok_or_else(|| "give node".to_string())?;
                self.last_edit = Some(l.clone());
                self.call("kismet.remove", json!({ "path": l, "sequence": s, "node": node })).await
            }
            .await,
            "actorPalette" => async {
                let l = self.level_path(a["level"].as_str()).ok().or_else(|| self.map.levels.first().map(|(_, p)| p.clone()));
                let mut p = json!({});
                if let Some(l) = l {
                    p["path"] = json!(l);
                }
                let r = self.call("map.palette", p).await?;
                if a["classes"] == true {
                    Ok(json!(r["placeable"]))
                } else {
                    Ok(json!(r["classes"].as_array().cloned().unwrap_or_default().into_iter().map(|c| json!({ "class": c["class"], "category": c["category"], "count": c["count"], "inMap": c["inMap"] })).collect::<Vec<_>>()))
                }
            }
            .await,
            "addActor" => async {
                let l = self.level_path(a["level"].as_str())?;
                let mut p = json!({ "path": l.clone(), "brush": a["brush"], "mesh": a["mesh"] });
                let mut parent = None;
                if let Some(c) = a["newClass"].as_str() {
                    p["class"] = json!(c);
                } else if let Some(e) = a["export"].as_u64() {
                    let scene = self.call("map.scene", json!({ "path": l.clone() })).await?;
                    let x = scene["levels"].as_array().into_iter().flatten().flat_map(|lv| lv["actors"].as_array().into_iter().flatten()).find(|x| x["export"].as_u64() == Some(e)).cloned().ok_or_else(|| "no such actor in that level".to_string())?;
                    p["source"] = json!({ "path": l, "index": e });
                    if x["edit"] == "component" {
                        parent = x["parent"].as_u64();
                        p["parent"] = json!(parent);
                    }
                } else {
                    let class = a["actorClass"].as_str().ok_or_else(|| "give actorClass, export or newClass".to_string())?.to_ascii_lowercase();
                    let pal = self.call("map.palette", json!({ "path": l.clone() })).await?;
                    let c = pal["classes"].as_array().cloned().unwrap_or_default().into_iter().find(|c| c["class"].as_str() == Some(class.as_str())).ok_or_else(|| format!("no example of {class} in this folder (see actorPalette)"))?;
                    p["source"] = c["example"].clone();
                }
                let r = self.call("map.addActor", p).await?;
                let added = r["added"].as_u64().unwrap_or(0);
                // The location (Unreal units) is placed once the copy exists.
                let placed = match a["location"].as_array().filter(|x| x.len() == 3) {
                    Some(loc) => self.call("map.setTransform", json!({ "path": l, "index": added, "location": loc, "parent": parent })).await.is_ok(),
                    None => false,
                };
                self.last_edit = Some(l.clone());
                self.map.selected = Some((l.clone(), added));
                Ok(json!({ "added": added, "name": r["name"], "warnings": r["warnings"], "placed": placed }))
            }
            .await,
            "removeActor" => async {
                let l = self.level_path(a["level"].as_str())?;
                let e = export()?;
                self.last_edit = Some(l.clone());
                self.call("map.removeActor", json!({ "path": l, "index": e })).await
            }
            .await,
            "heavyWalls" => async {
                let scene = self.map_scene().await?;
                let mut rows = Vec::new();
                for l in scene["levels"].as_array().cloned().unwrap_or_default() {
                    let lp = l["path"].as_str().unwrap_or_default().to_string();
                    for x in l["actors"].as_array().cloned().unwrap_or_default() {
                        if x["canBaseOn"] != json!(false) {
                            continue;
                        }
                        rows.push(brief(&lp, &x));
                    }
                }
                let total = rows.len();
                Ok(json!({ "count": total, "actors": rows.into_iter().take(500).collect::<Vec<_>>() }))
            }
            .await,
            "canBaseOn" => async {
                let l = self.level_path(a["level"].as_str())?;
                let e = export()?;
                // The flag lives on the actor; a collection mesh's on its collection.
                let scene = self.call("map.scene", json!({ "path": l.clone() })).await?;
                let x = scene["levels"].as_array().into_iter().flatten().flat_map(|lv| lv["actors"].as_array().into_iter().flatten()).find(|x| x["export"].as_u64() == Some(e as u64)).cloned().ok_or_else(|| "no such actor in that level".to_string())?;
                let owner = if x["edit"] == "component" { x["parent"].as_u64().unwrap_or(e as u64) } else { e as u64 };
                self.last_edit = Some(l.clone());
                let r = self.call("object.set", json!({ "path": l, "index": owner, "prop": "m_bCanBaseOn", "value": if a["value"].as_bool().unwrap_or(false) { "True" } else { "False" } })).await?;
                Ok(json!({ "set": r, "note": "the level package is changed in memory (upk_call package.save writes it)" }))
            }
            .await,
            "export" => {
                let out = a["out"].as_str().ok_or_else(|| "give out (.glb or .fbx)".to_string())?;
                let mut p = json!({ "path": self.map.path.clone().ok_or_else(|| "no map is open".to_string())?, "out": out });
                for k in ["skip", "volumes", "textures", "textureSize"] {
                    if !a[k].is_null() {
                        p[k] = a[k].clone();
                    }
                }
                if let Some(levels) = a["levels"].as_object() {
                    let paths: Vec<String> = levels.iter().filter(|(_, v)| v.as_bool() != Some(false)).filter_map(|(k, _)| self.level_path(Some(k)).ok()).collect();
                    p["levels"] = json!(paths);
                }
                self.call("map.export", p).await
            }
            "matinee" => async {
                let l = self.level_path(a["level"].as_str())?;
                let e = export()?;
                self.map.matinee = Some((l.clone(), e as u64));
                self.last_edit = Some(l.clone());
                self.call("matinee.get", json!({ "path": l, "index": e })).await
            }
            .await,
            "matinees" => {
                let l = self.level_path(a["level"].as_str())?;
                self.call("matinee.list", json!({ "path": l })).await
            }
            "newMatinee" => async {
                let l = self.level_path(a["level"].as_str())?;
                let mut p = json!({ "path": l.clone() });
                for k in ["actor", "length", "sequence", "x", "y", "group"] {
                    if !a[k].is_null() {
                        p[k] = a[k].clone();
                    }
                }
                self.last_edit = Some(l);
                self.call("matinee.create", p).await
            }
            .await,
            "setKey" | "setInterpMode" | "setTangents" | "addKey" | "removeKey" => async {
                let (l, e) = self.map.matinee.clone().ok_or_else(|| "no Matinee is open (action matinee opens one)".to_string())?;
                let mut p = json!({ "path": l.clone(), "index": e });
                if action != "addKey" {
                    p["curve"] = json!(a["curve"].as_str().ok_or_else(|| "give curve (a curve's path)".to_string())?);
                    p["key"] = json!(a["key"].as_u64().ok_or_else(|| "give key".to_string())?);
                } else {
                    p["curve"] = json!(a["curve"].as_str().ok_or_else(|| "give curve".to_string())?);
                    p["time"] = json!(num("time").ok_or_else(|| "give time".to_string())?);
                }
                p["track"] = json!(a["track"].as_u64().ok_or_else(|| "give track".to_string())?);
                for k in ["time", "value", "mode", "arrive", "leave", "fields", "values"] {
                    if !a[k].is_null() {
                        p[k] = a[k].clone();
                    }
                }
                let method = match action.as_str() {
                    "setKey" | "setInterpMode" | "setTangents" => "matinee.setKey",
                    "addKey" => "matinee.addKey",
                    _ => "matinee.removeKey",
                };
                if action == "setInterpMode" {
                    p["mode"] = json!(a["mode"].as_str().ok_or_else(|| "give mode".to_string())?);
                }
                self.last_edit = Some(l);
                let mut r = self.call(method, p).await?;
                if let Some(k) = r["key"].as_u64() {
                    r["key"] = json!({ "track": a["track"], "curve": a["curve"], "key": k });
                }
                Ok(r)
            }
            .await,
            "keyAtPlayhead" => async {
                let (l, e) = self.map.matinee.clone().ok_or_else(|| "no Matinee is open (action matinee opens one)".to_string())?;
                let track = a["track"].as_u64().ok_or_else(|| "give track".to_string())? as usize;
                let tl = self.call("matinee.get", json!({ "path": l.clone(), "index": e })).await?;
                let group = tl["groups"].as_array().cloned().unwrap_or_default().into_iter().find(|g| g["tracks"].as_array().into_iter().flatten().any(|t| t["export"].as_u64() == Some(track as u64))).ok_or_else(|| "no such track in this Matinee".to_string())?;
                let t = group["tracks"].as_array().cloned().unwrap_or_default().into_iter().find(|t| t["export"].as_u64() == Some(track as u64)).ok_or_else(|| "no such track in this Matinee".to_string())?;
                let time = (self.map.matinee_time * 1000.0).round() / 1000.0;
                let mut p = json!({ "path": l.clone(), "index": e, "track": track, "time": time });
                self.last_edit = Some(l.clone());
                // A move track keys from where its actor is placed (the window keys its preview).
                if t["class"].as_str().is_some_and(|c| c.eq_ignore_ascii_case("interptrackmove")) {
                    let curves = crate::studio::map::matinee::move_curves(&group, &t);
                    let driven = group["actors"].as_array().cloned().unwrap_or_default().into_iter().find_map(|x| x["export"].as_u64()).ok_or_else(|| "this group drives no actor".to_string())?;
                    let scene = self.call("map.scene", json!({ "path": l })).await?;
                    let actor = scene["levels"].as_array().into_iter().flatten().flat_map(|lv| lv["actors"].as_array().into_iter().flatten()).find(|x| x["export"].as_u64() == Some(driven)).ok_or_else(|| "the driven actor is not in this level".to_string())?;
                    let relative = t["moveFrame"].as_str().is_some_and(|f| f.to_ascii_lowercase().contains("relative"));
                    let (pos, euler) = crate::studio::map::matinee::key_from_pose(&curves, &crate::studio::map::mat(actor), &crate::studio::map::mat(actor), relative, t["rawInitial"] == true, [0.0; 3]);
                    p["curve"] = json!("PosTrack.Points");
                    p["value"] = json!(pos);
                    p["values"] = json!({ "EulerTrack.Points": euler });
                } else {
                    let curve = t["curves"].as_array().cloned().unwrap_or_default().into_iter().find_map(|c| c["path"].as_str().map(str::to_string)).ok_or_else(|| "this track has no curve".to_string())?;
                    p["curve"] = json!(curve);
                }
                let r = self.call("matinee.addKey", p).await?;
                Ok(json!({ "added": r["key"], "timeline": r }))
            }
            .await,
            "matineeTime" => {
                self.map.matinee_time = num("time").unwrap_or(0.0);
                Ok(json!({ "time": self.map.matinee_time, "note": "recorded for keyAtPlayhead; a headless server draws no preview" }))
            }
            "addGroup" | "removeGroup" | "setGroup" | "addTrack" | "removeTrack" | "setProps" | "connect" => async {
                let (l, e) = self.map.matinee.clone().ok_or_else(|| "no Matinee is open (action matinee opens one)".to_string())?;
                let mut p = json!({ "path": l.clone(), "index": e });
                let method = match action.as_str() {
                    "addGroup" => {
                        p["name"] = json!(a["name"].as_str().unwrap_or("NewGroup"));
                        p["director"] = json!(a["director"] == true);
                        "matinee.addGroup"
                    }
                    "removeGroup" => {
                        p["group"] = json!(a["group"].as_u64().ok_or_else(|| "give group".to_string())?);
                        "matinee.removeGroup"
                    }
                    "setGroup" => {
                        p["group"] = json!(a["group"].as_u64().ok_or_else(|| "give group".to_string())?);
                        for k in ["name", "color"] {
                            if !a[k].is_null() {
                                p[k] = a[k].clone();
                            }
                        }
                        "matinee.setGroup"
                    }
                    "addTrack" => {
                        p["group"] = json!(a["group"].as_u64().ok_or_else(|| "give group".to_string())?);
                        p["class"] = json!(a["trackClass"].as_str().ok_or_else(|| "give trackClass".to_string())?);
                        if !a["property"].is_null() {
                            p["property"] = a["property"].clone();
                        }
                        "matinee.addTrack"
                    }
                    "removeTrack" => {
                        p["track"] = json!(a["track"].as_u64().ok_or_else(|| "give track".to_string())?);
                        "matinee.removeTrack"
                    }
                    "setProps" => {
                        if !a["props"].is_object() {
                            return Err("give props".into());
                        }
                        p["object"] = json!(a["object"]);
                        p["values"] = json!(a["props"]);
                        "matinee.set"
                    }
                    _ => {
                        p["group"] = json!(a["group"].as_u64().ok_or_else(|| "give group".to_string())?);
                        p["actor"] = json!(a["export"].as_u64().ok_or_else(|| "give export".to_string())?);
                        if a["remove"] == true {
                            p["remove"] = json!(true);
                        }
                        "matinee.connect"
                    }
                };
                self.last_edit = Some(l);
                self.call(method, p).await
            }
            .await,
            "collision" => async {
                let path = self.map.path.clone().ok_or_else(|| "no map is open".to_string())?;
                let d = self.call("map.collision", json!({ "path": path })).await?;
                let mut volumes = Vec::new();
                let mut none = Vec::new();
                for l in d["levels"].as_array().cloned().unwrap_or_default() {
                    let lp = l["path"].as_str().unwrap_or_default().to_string();
                    for it in l["items"].as_array().cloned().unwrap_or_default() {
                        if it["kind"] == "volume" {
                            volumes.push(json!({ "level": lp, "export": it["export"], "name": it["name"], "class": it["class"], "blocks": it["flags"]["blocks"], "hulls": it["geometry"]["convexCount"].as_u64().unwrap_or(0) }));
                        } else {
                            let m = &d["meshes"][it["meshKey"].as_str().unwrap_or("")];
                            if !m.is_null() && it["flags"]["blocks"] != "none" && m["pawns"] == "none" {
                                none.push(json!({ "level": lp, "export": it["export"], "name": it["name"] }));
                            }
                        }
                    }
                }
                Ok(json!({ "only": a["only"] == true, "volumes": volumes.into_iter().take(500).collect::<Vec<_>>(), "noBodySetup": none.into_iter().take(200).collect::<Vec<_>>() }))
            }
            .await,
            "brush" => async {
                let l = self.level_path(a["level"].as_str())?;
                let e = export()?;
                self.call("map.brush", json!({ "path": l, "index": e })).await
            }
            .await,
            "setBrush" => async {
                let l = self.level_path(a["level"].as_str())?;
                let e = export()?;
                if !a["brush"].is_object() {
                    return Err("give brush".into());
                }
                self.last_edit = Some(l.clone());
                let r = self.call("map.setBrush", json!({ "path": l.clone(), "index": e, "brush": a["brush"] })).await?;
                let after = self.call("map.brush", json!({ "path": l, "index": e })).await?;
                Ok(json!({ "set": r, "brush": after }))
            }
            .await,
            "bake" => async {
                let path = self.map.path.clone().ok_or_else(|| "no map is open".to_string())?;
                let scope = a["scope"].as_str().unwrap_or("edited");
                let mut p = json!({ "path": path, "scope": scope });
                if scope == "selected" {
                    let l = a["level"].as_str().map(|l| self.level_path(Some(l))).transpose()?.or_else(|| self.map.selected.clone().map(|(l, _)| l)).ok_or_else(|| "give level and export (or select an actor)".to_string())?;
                    let e = a["export"].as_u64().or_else(|| self.map.selected.as_ref().map(|(_, e)| *e)).ok_or_else(|| "give level and export (or select an actor)".to_string())?;
                    p["targets"] = json!([{ "path": l, "index": e }]);
                }
                if let Some(levels) = a["levels"].as_object() {
                    let paths: Vec<String> = levels.iter().filter(|(_, v)| v.as_bool() == Some(true)).filter_map(|(k, _)| self.level_path(Some(k)).ok()).collect();
                    p["levels"] = json!(paths);
                }
                for k in ["shadowSamples", "skySamples", "indirectRays", "albedo", "environmentScale", "compare", "pathTraced", "bounces", "gpu"] {
                    if !a[k].is_null() {
                        p[k] = a[k].clone();
                    }
                }
                let r = self.call("light.bake", p).await?;
                self.last_edit = self.map.levels.first().map(|(_, p)| p.clone());
                Ok(r)
            }
            .await,
            "lightInfo" => async {
                let l = a["level"].as_str().map(|l| self.level_path(Some(l))).transpose()?.or_else(|| self.map.selected.clone().map(|(l, _)| l)).ok_or_else(|| "no such level".to_string())?;
                let mut e = a["export"].as_u64().or_else(|| self.map.selected.as_ref().map(|(_, e)| *e)).ok_or_else(|| "give export".to_string())?;
                let scene = self.call("map.scene", json!({ "path": l.clone() })).await?;
                if let Some(part) = scene["levels"].as_array().into_iter().flatten().flat_map(|lv| lv["actors"].as_array().into_iter().flatten()).find(|x| x["export"].as_u64() == Some(e)) {
                    if let Some(p) = part["parts"].as_array().into_iter().flatten().find(|p| p["kind"] == "mesh").and_then(|p| p["export"].as_u64()) {
                        e = p;
                    }
                }
                self.call("light.info", json!({ "path": l, "index": e })).await
            }
            .await,
            "navmesh" => async {
                let l = self.map.levels.first().map(|(_, p)| p.clone()).ok_or_else(|| "this map has no levels".to_string())?;
                let op = a["navOp"].as_str().unwrap_or("status");
                if matches!(op, "show" | "hide" | "pick") {
                    return Ok(json!({ "note": "showing, hiding and picking are what the window draws; a headless server has nothing to show" }));
                }
                // The nav mesh actor, the level's first unless `index` says.
                let index = match a["index"].as_u64() {
                    Some(i) => json!(i),
                    None => {
                        let nav = self.call("map.navmesh", json!({ "path": l.clone() })).await?;
                        let first = nav["actors"].as_array().cloned().unwrap_or_default().into_iter().find_map(|x| x["index"].as_u64()).ok_or_else(|| "this level holds no nav mesh".to_string())?;
                        json!(first)
                    }
                };
                match op {
                    "status" => {
                        // The buffers are binary; their sizes say what is there.
                        fn sizes(v: &mut J) {
                            match v {
                                J::Object(m) => {
                                    for x in m.values_mut() {
                                        if let Some(b) = x.get("base64") {
                                            *x = json!({ "bytes": b.as_str().map(|s| s.len() * 3 / 4).unwrap_or(0) });
                                        } else {
                                            sizes(x);
                                        }
                                    }
                                }
                                J::Array(a) => a.iter_mut().for_each(sizes),
                                _ => {}
                            }
                        }
                        let mut nav = self.call("map.navmesh", json!({ "path": l, "index": index })).await?;
                        sizes(&mut nav);
                        Ok(nav)
                    }
                    "deleteFaces" | "cutRegion" => {
                        let faces: Vec<u64> = a["faces"].as_array().into_iter().flatten().filter_map(|f| f.as_u64()).collect();
                        if faces.is_empty() {
                            return Err("give faces".into());
                        }
                        self.last_edit = Some(l.clone());
                        self.call("map.navmeshEdit", json!({ "path": l, "index": index, "op": if op == "cutRegion" { "deleteRegion" } else { "deleteFaces" }, "faces": faces })).await
                    }
                    "moveVertex" => {
                        let v = a["vertex"].as_u64().ok_or_else(|| "give vertex".to_string())?;
                        let l3 = a["location"].as_array().filter(|x| x.len() == 3).ok_or_else(|| "give location".to_string())?;
                        let n = |i: usize| l3[i].as_f64().unwrap_or(0.0) / 100.0;
                        self.last_edit = Some(l.clone());
                        self.call("map.navmeshEdit", json!({ "path": l, "index": index, "op": "moveVertices", "moves": [[v, n(0), n(2), n(1)]] })).await
                    }
                    "generate" => {
                        self.last_edit = Some(l.clone());
                        self.call("map.navmeshGenerate", json!({ "path": l, "index": index, "keepLinks": a["keepLinks"].as_bool().unwrap_or(true), "findLinks": a["findLinks"].as_bool().unwrap_or(true) })).await
                    }
                    other => Err(format!("unknown navOp {other}")),
                }
            }
            .await,
            "undo" => async {
                let path = a["path"].as_str().map(str::to_string).or_else(|| self.last_edit.clone()).ok_or_else(|| "no package to undo (the last edit names it; or give path)".to_string())?;
                self.call("package.undo", json!({ "path": path })).await
            }
            .await,
            other => Err(format!("unknown action {other}")),
        }
    }

    /// The open map's scene (its levels with actors), read fresh.
    async fn map_scene(&self) -> Result<J, String> {
        let path = self
            .map
            .path
            .clone()
            .ok_or_else(|| "no map is open (open one with action open)".to_string())?;
        self.call("map.scene", json!({ "path": path })).await
    }

    /// The levels summary the window's `levels` read gives.
    async fn levels(&mut self, _a: &J) -> Result<J, String> {
        let scene = self.map_scene().await?;
        self.map.levels = scene["levels"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .map(|l| {
                (
                    l["name"].as_str().unwrap_or_default().to_string(),
                    l["path"].as_str().unwrap_or_default().to_string(),
                )
            })
            .collect();
        let levels: Vec<J> = scene["levels"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .map(|l| {
                let counts = l["counts"].clone();
                json!({ "name": l["name"], "path": l["path"], "actors": l["actors"].as_array().map(|a| a.len()).unwrap_or(0), "counts": counts, "dirty": l["dirty"] })
            })
            .collect();
        Ok(
            json!({ "map": self.map.path, "levels": levels, "selected": self.map.selected, "kismet": self.map.kismet, "matinee": self.map.matinee }),
        )
    }
}

/// A level's name, as the state and answers spell it.
fn level_name(levels: &[(String, String)], path: &str) -> String {
    levels
        .iter()
        .find(|(_, p)| p == path)
        .map(|(n, _)| n.clone())
        .unwrap_or_default()
}

impl ServerHandler for Headless {
    fn get_info(&self) -> rmcp::model::ServerConfig {
        tools::config(true)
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
        let mut inner = self.inner.lock().await;
        // The tools that only steer a window; the rest work without one.
        let window = |what: &str| -> Result<J, String> {
            Err(format!("{what} needs the Studio window; this headless server has none (the Studio app's Settings page shows how to connect an agent to it)"))
        };
        let out: Result<J, String> = match name.as_str() {
            "studio_state" => inner.state().await,
            "game_list" => inner.game_list(&args).await,
            "game_open" | "studio_open_workspace" => inner.game_open(&args).await,
            "game_close" => inner.game_close(&args).await,
            "upk_call" => match args["method"].as_str() {
                Some(method) => {
                    let params = if args["params"].is_object() {
                        args["params"].clone()
                    } else {
                        json!({})
                    };
                    backend_call(&inner.backend, method, params).await
                }
                None => Err("upk_call needs method (and its params)".to_string()),
            },
            "studio_open_package" => inner.open_package(&args).await,
            "studio_select" => inner.select(&args).await,
            "studio_set_mode" => match args["mode"].as_str() {
                Some(m) if ["packages", "assembly", "audio", "mod", "map"].contains(&m) => {
                    inner.view = m.to_string();
                    Ok(
                        json!({ "status": "ok", "note": "recorded for studio_state; a headless server shows nothing" }),
                    )
                }
                Some(m) => Err(format!("unknown mode {m:?}")),
                None => Err("studio_set_mode needs mode".to_string()),
            },
            "studio_open_table" => inner.open_table(&args).await,
            "studio_screenshot" => window("studio_screenshot"),
            "studio_commands" => window("studio_commands"),
            "studio_run_command" => window("studio_run_command"),
            "studio_close_dialog" => window("studio_close_dialog"),
            "studio_project" => match args["action"].as_str().unwrap_or("status") {
                "status" => Ok(
                    json!({ "project": null, "note": "a headless server has no project; build the changed files with studio_mod" }),
                ),
                a => Err(format!(
                    "{a} needs the Studio window's project; a headless server has none"
                )),
            },
            "studio_swf" => inner.swf_tool(args).await,
            "studio_map" => inner.map_tool(args).await,
            "studio_mod" => inner.mod_tool(&args).await,
            other => {
                return Err(McpError::new(
                    rmcp::model::ErrorCode::METHOD_NOT_FOUND,
                    format!("unknown tool {other}"),
                    None,
                ))
            }
        };
        Ok(match out {
            Ok(v) => CallToolResult::success(vec![ContentBlock::text(
                serde_json::to_string_pretty(&v).unwrap_or_default(),
            )])
            .into(),
            Err(e) => CallToolResult::error(vec![ContentBlock::text(e)]).into(),
        })
    }
}
