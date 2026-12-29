//! Workspace files (`.twrk`): every unsaved package and assembly file of the
//! session plus where the user was, kept for later without touching the
//! game folder. Linked files hold deltas against the game folder (small);
//! portable files hold the changed files whole (open on another machine).
//! Opening one opens its game folder, puts the changes back as unsaved
//! edits and returns to the place it was saved at.

use gpui::{Context, PathPromptOptions};
use serde_json::{json, Value as J};

use super::{file_name, Place, Studio, Tone};

impl Studio {
    pub(super) fn twrk_state(&self) -> J {
        json!({
            "project": self.project,
            "native": true,
            "view": self.view.name(),
            "package": self.selected_package,
            "export": self.selected_export,
            // The ids new assembly content takes (a project keeps its own range).
            "idRange": self.prefs.id_range.map(|(start, end)| json!({ "start": start, "end": end })),
        })
    }

    /// Ask where, then write the workspace file (`portable`: whole files).
    pub(super) fn save_workspace(&mut self, portable: bool, cx: &mut Context<Self>) {
        self.save_workspace_to(portable, None, cx);
    }

    /// `out` given (the driver), else asked for.
    pub(super) fn save_workspace_to(&mut self, portable: bool, out: Option<String>, cx: &mut Context<Self>) {
        let unsaved = self.unsaved_total(cx);
        if unsaved == 0 {
            self.toast(Tone::Info, "Nothing is edited: a workspace file keeps edits", cx);
            return;
        }
        let docs = std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join("Documents")).filter(|p| p.is_dir()).unwrap_or_else(std::env::temp_dir);
        let name = format!("{}.twrk", super::folder_label(self.dir.as_deref().unwrap_or("workspace")));
        let target = out.is_none().then(|| cx.prompt_for_new_path(&docs, Some(&name)));
        let state = self.twrk_state();
        cx.spawn(async move |this, cx| {
            let mut out = match (out, target) {
                (Some(o), _) => o,
                (None, Some(t)) => {
                    let Ok(Ok(Some(o))) = t.await else { return };
                    o.to_string_lossy().to_string()
                }
                _ => return,
            };
            if !out.to_ascii_lowercase().ends_with(".twrk") {
                out.push_str(".twrk");
            }
            let Ok(call) = this.update(cx, |this, cx| {
                this.set_status("Writing the workspace file…", cx);
                this.backend.call("twrk.save", json!({ "out": out, "mode": if portable { "portable" } else { "linked" }, "state": state }))
            }) else { return };
            let r = call.await;
            let _ = this.update(cx, |this, cx| match r {
                Ok(r) => {
                    let n = r.json["files"].as_array().map(|f| f.len()).unwrap_or(0);
                    this.toast(Tone::Success, format!("Wrote {} ({n} file{}, {}); your changes stay here too", file_name(&out), if n == 1 { "" } else { "s" }, crate::model::human_size(r.json["size"].as_u64().unwrap_or(0))), cx);
                    for w in r.json["warnings"].as_array().into_iter().flatten().filter_map(|w| w.as_str()).take(3) {
                        this.toast(Tone::Warning, w.to_string(), cx);
                    }
                }
                Err(e) => this.toast(Tone::Error, format!("Could not write the workspace file: {e}"), cx),
            });
        })
        .detach();
    }

    /// The backend opened the game folder `game` (`opened`: its answer) for a project.
    pub(super) fn entered_folder(&mut self, game: &str, opened: &J, cx: &mut Context<Self>) {
        self.packages = crate::model::packages(&opened["packages"]);
        self.dir = Some(game.to_string());
        self.open = None;
        self.clear_selection();
        self.selected_package = None;
        self.dirty.clear();
        self.movies.clear();
        self.focus_mode = false;
        self.assembly = None;
        self.cooker = None;
        self.audio = None;
        self.forget_pages();
        self.refilter_packages(cx);
    }

    /// New content takes its ids from `range` from now on, here and in the backend.
    pub(super) fn use_id_range(&mut self, range: (i64, i64), cx: &mut Context<Self>) {
        self.set_id_range(Some(range));
        let (open, range) = (self.backend.call("mcts.open", json!({})), self.backend.call("mcts.idRange", json!({ "start": range.0, "end": range.1 })));
        cx.background_executor()
            .spawn(async move {
                let _ = open.await;
                let _ = range.await;
            })
            .detach();
    }

    pub(super) fn pick_workspace_file(&mut self, cx: &mut Context<Self>) {
        let files = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Open a workspace file (.twrk)".into()) });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(mut p))) = files.await else { return };
            if let Some(f) = p.pop() {
                let _ = this.update(cx, |this, cx| this.open_workspace_file(f.to_string_lossy().to_string(), cx));
            }
        })
        .detach();
    }

    /// Read the file, open its game folder when it is another, apply the changes, restore the place.
    pub(crate) fn open_workspace_file(&mut self, path: String, cx: &mut Context<Self>) {
        let read = self.backend.call("twrk.read", json!({ "path": path }));
        let current = self.dir.clone();
        cx.spawn(async move |this, cx| {
            let r = match read.await {
                Ok(r) => r,
                Err(e) => {
                    let _ = this.update(cx, |this, cx| this.toast(Tone::Error, format!("Could not read {}: {e}", file_name(&path)), cx));
                    return;
                }
            };
            let game = r.json["gameDir"].as_str().unwrap_or_default().to_string();
            let state = r.json["state"].clone();
            if !game.is_empty() && current.as_deref() != Some(game.as_str()) {
                if !std::path::Path::new(&game).is_dir() {
                    let _ = this.update(cx, |this, cx| this.toast(Tone::Error, format!("Its game folder {game} is not here: open that game folder first, or use a portable workspace file"), cx));
                    return;
                }
                let Ok(open) = this.update(cx, |this, _| this.backend.call("workspace.open", json!({ "dir": game }))) else { return };
                let opened = open.await;
                let ok = this.update(cx, |this, cx| match opened {
                    Ok(o) => {
                        this.entered_folder(&game, &o.json, cx);
                        true
                    }
                    Err(e) => {
                        this.toast(Tone::Error, format!("Could not open {game}: {e}"), cx);
                        false
                    }
                });
                if !matches!(ok, Ok(true)) {
                    return;
                }
            }
            let Ok(apply) = this.update(cx, |this, cx| {
                this.set_status(format!("Applying {}…", file_name(&path)), cx);
                this.backend.call("twrk.apply", json!({ "path": path }))
            }) else { return };
            let applied = apply.await;
            let _ = this.update(cx, |this, cx| match applied {
                Ok(a) => {
                    this.movies.clear();
                    this.focus_mode = false;
                    let mut n = 0;
                    for p in a.json["packages"].as_array().into_iter().flatten() {
                        if let Some(pp) = p["path"].as_str() {
                            this.dirty.insert(pp.to_string());
                            n += 1;
                        }
                    }
                    for p in a.json["pcks"].as_array().into_iter().flatten().filter_map(|p| p.as_str()) {
                        this.dirty.insert(p.to_string());
                    }
                    let docs = a.json["docs"].as_array().map(|d| d.len()).unwrap_or(0);
                    this.applied_docs |= docs > 0;
                    this.adopt_project(&path, &state);
                    this.sync_cooker(cx);
                    // The id range the work was made with.
                    if let (Some(start), Some(end)) = (state["idRange"]["start"].as_i64(), state["idRange"]["end"].as_i64()) {
                        this.use_id_range((start, end), cx);
                    }
                    let pkgs_word = if n == 1 { "package" } else { "packages" };
                    let docs_word = if docs == 1 { "file" } else { "files" };
                    match &this.project {
                        Some(p) if p.file == path => {
                            let name = p.name.clone();
                            this.toast(Tone::Success, format!("Opened {name}: {n} changed {pkgs_word} and {docs} changed game data {docs_word}"), cx)
                        }
                        _ => this.toast(Tone::Success, format!("Opened {}: {n} changed {pkgs_word} and {docs} changed game data {docs_word}", file_name(&path)), cx),
                    }
                    // Back where it was saved.
                    if let Some(pkg) = state["package"].as_str() {
                        let place = Place::package(pkg, state["export"].as_u64().map(|i| i as usize));
                        this.record(place.clone());
                        this.selected_package = None;
                        this.go_later(place, cx);
                    }
                    if let Some(a) = &this.assembly {
                        a.update(cx, |a, cx| a.reopen(cx));
                    }
                }
                Err(e) => this.toast(Tone::Error, format!("Could not apply {}: {e}", file_name(&path)), cx),
            });
        })
        .detach();
    }

    /// `<config>/tempest-studio-native/recovery/<hash of the folder>.twrk`.
    pub(super) fn recovery_file(dir: &str) -> Option<std::path::PathBuf> {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        dir.hash(&mut h);
        super::state_file(&format!("recovery/{:016x}.twrk", h.finish()))
    }

    /// Two seconds after edits pause with unsaved edits and no project, a linked
    /// recovery copy (the unnamed mod's draft) is written; deleted once nothing
    /// is unsaved.
    pub(super) fn watch_recovery(cx: &mut Context<Self>) {
        use std::sync::atomic::Ordering;
        let mut seen = crate::backend::EDITS.load(Ordering::SeqCst);
        let mut changed: Option<std::time::Instant> = None;
        // Spaced like the project's autosave (`project::GAP`).
        let mut last: Option<std::time::Instant> = None;
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(std::time::Duration::from_secs(1)).await;
            let stamp = crate::backend::EDITS.load(Ordering::SeqCst);
            if stamp != seen {
                seen = stamp;
                changed = Some(std::time::Instant::now());
                continue;
            }
            if !changed.is_some_and(|t| t.elapsed() >= std::time::Duration::from_secs(2)) || last.is_some_and(|t| t.elapsed() < super::project::GAP) {
                continue;
            }
            changed = None;
            last = Some(std::time::Instant::now());
            let alive = this.update(cx, |this, cx| {
                let Some(dir) = this.dir.clone() else { return };
                let Some(file) = Self::recovery_file(&dir) else { return };
                if this.unsaved_total(cx) == 0 || this.project.is_some() {
                    if file.exists() && this.recovery_offer.is_none() {
                        let _ = std::fs::remove_file(&file);
                    }
                    return;
                }
                // An earlier session's draft waits for an answer: it is not overwritten.
                if this.recovery_offer.is_some() {
                    return;
                }
                let _ = std::fs::create_dir_all(file.parent().unwrap());
                let call = this.backend.call("twrk.save", json!({ "out": file.to_string_lossy(), "mode": "linked", "state": this.twrk_state() }));
                cx.background_executor().spawn(async move { let _ = call.await; }).detach();
            });
            if alive.is_err() {
                break;
            }
        })
        .detach();
    }

    /// When a folder opens: a recovery copy left by a run that did not save is offered.
    pub(super) fn check_recovery(&mut self, cx: &mut Context<Self>) {
        let Some(file) = self.dir.as_deref().and_then(Self::recovery_file).filter(|f| f.exists()) else { return };
        let when = std::fs::metadata(&file).and_then(|m| m.modified()).ok();
        let ago = when.and_then(|w| w.elapsed().ok()).map(|d| {
            let m = d.as_secs() / 60;
            if m < 60 { format!("{m} min ago") } else if m < 48 * 60 { format!("{} h ago", m / 60) } else { format!("{} days ago", m / 1440) }
        });
        let path = file.to_string_lossy().to_string();
        self.recovery_offer = Some((path.clone(), ago.unwrap_or_default(), String::new()));
        cx.notify();
        // What it holds, in words: the offer names it before asking.
        let read = self.backend.call("twrk.read", json!({ "path": path }));
        cx.spawn(async move |this, cx| {
            let Ok(r) = read.await else { return };
            let names: Vec<String> = r.json["files"].as_array().into_iter().flatten().filter_map(|f| f["path"].as_str()).map(|p| {
                let name = super::file_name(p);
                match name.to_ascii_lowercase().as_str() {
                    "assembly.dat" => "game data".to_string(),
                    n if n.starts_with("lang_") && n.ends_with(".dat") => {
                        let code = &name[5..name.len() - 4];
                        match super::cooker::lang_name(code) {
                            Some(lang) => format!("{lang} texts"),
                            None => format!("texts ({code})"),
                        }
                    }
                    _ => name.trim_end_matches(".upk").to_string(),
                }
            }).collect();
            let what = match names.len() {
                0 => return,
                1 => format!("1 changed file: {}", names[0]),
                n if n <= 3 => format!("{n} changed files: {}", names.join(", ")),
                n => format!("{n} changed files: {} and {} more", names[..2].join(", "), n - 2),
            };
            let _ = this.update(cx, |this, cx| {
                if let Some(o) = this.recovery_offer.as_mut().filter(|o| o.0 == path) {
                    o.2 = what;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn render_recovery(&mut self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        use gpui::{div, prelude::*};
        use gpui_component::button::{Button, ButtonVariants};
        use gpui_component::{h_flex, ActiveTheme, Sizable};
        let (file, ago, what) = self.recovery_offer.clone()?;
        // Once there are new changes, the offer waits in the mod chip's menu.
        if self.unsaved_total(cx) > 0 {
            return None;
        }
        let theme = cx.theme().clone();
        let f2 = file.clone();
        Some(
            h_flex()
                .px_3()
                .py_1()
                .gap_3()
                .bg(theme.warning.opacity(0.15))
                .border_b_1()
                .border_color(theme.border)
                .text_sm()
                .child(div().flex_1().min_w_0().child(if what.is_empty() { format!("Changes from an earlier session were kept ({ago}). Put them back as your unnamed mod?") } else { format!("Changes from an earlier session were kept ({ago}), {what}. Put them back as your unnamed mod?") }))
                .child(Button::new("rec-open").xsmall().label("Put them back").on_click(cx.listener(move |this, _, _, cx| {
                    this.recovery_offer = None;
                    this.open_workspace_file(file.clone(), cx);
                })))
                .child(Button::new("rec-drop").xsmall().ghost().label("Throw them away").on_click(cx.listener(move |this, _, _, cx| {
                    this.recovery_offer = None;
                    let _ = std::fs::remove_file(&f2);
                    cx.notify();
                })))
                .into_any_element(),
        )
    }
}
