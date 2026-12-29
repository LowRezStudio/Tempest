//! A project as a folder of files (`project.json`, `edits/`), so that several
//! people can work on it. The files are the backend's (`project.*`,
//! `tempest_assets::project`): one call saves what changed here and loads
//! what changed there. This is what the Studio does around it: opening,
//! picking up outside changes, asking when two people changed the same
//! thing, converting older projects, and the blocks of ids each takes.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

use gpui::{div, prelude::*, Context, Image, SharedString, Window};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{h_flex, ActiveTheme, Sizable};
use serde_json::{json, Map, Value as J};
use tempest_assets::project::{is_inside, is_network, local_path, portable_path};

use super::project::{Project, FOLDER_FILE};
use super::versions::{ShareTab, Versions};
use super::{dialogs, file_name, Place, Studio, Tone};
use crate::backend::Reply;
use crate::git;

/// Ids each person's new content gets.
const BLOCK: i64 = 100_000;
/// Where the first block starts: past everything of the game.
const FIRST: i64 = 2_000_000;

/// The open project's shared side.
#[derive(Default)]
pub struct Shared {
    /// What both changed (`project.save`, `project.merge`), to be answered.
    pub conflicts: Vec<J>,
    /// Before, yours and theirs of a changed texture, by file and side.
    pub pictures: HashMap<(String, String), Arc<Image>>,
    /// What was chosen so far, by file and place in it.
    pub answers: BTreeMap<(String, String), &'static str>,
    /// Questions about whole things shown with every field.
    pub unfolded: HashSet<String>,
    pub versions: Versions,
    /// The questions come from a git merge, not from the folder.
    pub merging: bool,
    /// (file, why it could not be loaded).
    pub problems: Vec<(String, String)>,
    /// Those that cannot even be read: never committed.
    pub damaged: Vec<String>,
    /// Show the questions at the next frame.
    pub ask: bool,
    /// What git is doing.
    pub busy: Option<SharedString>,
    pub cancel: Arc<AtomicBool>,
    pub status: Option<git::Status>,
    /// The name commits carry.
    pub who: Option<String>,
    pub fetched: Option<Instant>,
    pub reading: bool,
    pub stop_reading: Arc<AtomicBool>,
    /// Where the repository around the project begins.
    pub repo: Option<PathBuf>,
    /// The name and email to put on commits from now on.
    pub identity: Option<(String, String)>,
    /// The window is the one being used.
    pub active: bool,
    /// The offer to convert an older project was put away.
    pub no_convert: bool,
    /// Said once each.
    pub warned: HashSet<String>,
    pub dir: PathBuf,
}

/// The pictures of the conflicts in a reply (`project_sides`).
pub(super) fn sides_pictures(r: &Reply, list: &str) -> HashMap<(String, String), Arc<Image>> {
    let mut out = HashMap::new();
    for c in r.json[list].as_array().into_iter().flatten() {
        for side in ["base", "mine", "theirs"] {
            if let Some(png) = r.bin(&c["pictures"][side]) {
                out.insert((c["path"].as_str().unwrap_or_default().to_string(), side.to_string()), super::versions::picture(png));
            }
        }
    }
    out
}

impl Shared {
    /// New questions; what was already answered about the same things stays.
    pub fn ask_about(&mut self, conflicts: Vec<J>, pictures: HashMap<(String, String), Arc<Image>>) {
        if self.conflicts != conflicts {
            (self.conflicts, self.pictures) = (conflicts, pictures);
            let open = self.questions();
            self.answers.retain(|k, _| open.contains(k));
        }
    }

    /// Every question: one per place both changed; a thing taken whole has
    /// one, without a place.
    pub fn questions(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for c in &self.conflicts {
            let path = c["path"].as_str().unwrap_or_default();
            match c["clashes"].as_array().filter(|k| !k.is_empty()) {
                Some(k) => out.extend(k.iter().map(|k| (path.to_string(), k["at"].as_str().unwrap_or_default().to_string()))),
                None => out.push((path.to_string(), String::new())),
            }
        }
        out
    }

    pub fn needs_attention(&self) -> bool {
        !self.conflicts.is_empty() || !self.problems.is_empty()
    }

    pub fn git(&self) -> Result<git::Git, String> {
        let scratch = super::state_file("git").ok_or("no settings folder")?;
        Ok(git::Git::new(&self.dir, &scratch).with_cancel(self.cancel.clone()))
    }
}

fn strings(v: &J) -> Vec<String> {
    v.as_array().into_iter().flatten().filter_map(|x| x.as_str().map(str::to_string)).collect()
}

/// The mod page's details as the project keeps them: without what it says
/// elsewhere or is this computer's, its files relative to the folder.
fn shared_details(dir: &Path, cooker: &J) -> J {
    let Some(c) = cooker.as_object() else { return J::Null };
    let mut out = c.clone();
    for k in ["name", "id", "author", "version", "dismissed"] {
        out.remove(k);
    }
    if let Some(i) = c.get("icon").and_then(|i| i.as_str()) {
        out.insert("icon".into(), json!(portable_path(dir, i)));
    }
    if let Some(x) = c.get("extras").and_then(|x| x.as_array()) {
        let x = x.iter().map(|e| json!({ "src": portable_path(dir, e["src"].as_str().unwrap_or_default()), "dest": e["dest"] })).collect();
        out.insert("extras".into(), J::Array(x));
    }
    J::Object(out)
}

/// The files outside `dir` the mod page's details name.
fn outside_files(dir: &Path, cooker: &J) -> Vec<String> {
    let extras = cooker["extras"].as_array().into_iter().flatten().map(|e| &e["src"]);
    extras.chain([&cooker["icon"]]).filter_map(|p| p.as_str()).filter(|p| !p.is_empty() && !is_inside(&portable_path(dir, p))).map(str::to_string).collect()
}

/// The other way. Files outside the project are taken only when they were
/// chosen on this computer (`own`): details come from other people, and what
/// they name is shipped with the mod and shared with everybody. The second
/// value is what was left out.
fn project_of(file: &str, details: &J, local: &J, own: &[String]) -> (Project, Vec<String>) {
    let mut left = Vec::new();
    let mut take = |p: &str| {
        let ok = is_inside(p) || own.iter().any(|o| o == p);
        if !ok && !p.is_empty() {
            left.push(p.to_string());
        }
        ok
    };
    let dir = Path::new(file).parent().map(Path::to_path_buf).unwrap_or_default();
    let s = |k: &str| details[k].as_str().unwrap_or_default().to_string();
    let mut cooker = J::Null;
    if let Some(m) = details["mod"].as_object() {
        let mut m = m.clone();
        for k in ["name", "id", "author", "version"] {
            m.insert(k.into(), json!(s(k)));
        }
        if let Some(i) = m.get("icon").and_then(|i| i.as_str()).map(str::to_string) {
            let i = if take(&i) { local_path(&dir, &i) } else { String::new() };
            m.insert("icon".into(), json!(i));
        }
        if let Some(x) = m.get("extras").and_then(|x| x.as_array()) {
            let x = x.iter().filter(|e| take(e["src"].as_str().unwrap_or_default())).map(|e| json!({ "src": local_path(&dir, e["src"].as_str().unwrap_or_default()), "dest": e["dest"] })).collect();
            m.insert("extras".into(), J::Array(x));
        }
        if local["dismissed"].is_object() {
            m.insert("dismissed".into(), local["dismissed"].clone());
        }
        cooker = J::Object(m);
    }
    let ranges = if details["idRanges"].is_object() { details["idRanges"].clone() } else { json!({}) };
    let p = Project { file: file.to_string(), name: s("name"), id: s("id"), author: s("author"), version: s("version"), files: strings(&local["files"]), cooker, ranges };
    (p, left)
}

/// The block of ids `who` takes, given the ones taken: theirs, the one in
/// use here when nobody has it, or the next free one.
fn block_for(ranges: &J, who: &str, current: Option<(i64, i64)>) -> (i64, i64) {
    let taken: Vec<(i64, i64, &str)> = ranges.as_object().into_iter().flatten().filter_map(|(s, r)| Some((s.parse().ok()?, r["end"].as_i64()?, r["who"].as_str().unwrap_or("")))).collect();
    if let Some((s, e)) = current {
        if taken.contains(&(s, e, who)) || !taken.iter().any(|t| s < t.1 && t.0 < e) {
            return (s, e);
        }
    }
    if let Some(t) = taken.iter().find(|t| t.2 == who) {
        return (t.0, t.1);
    }
    let start = taken.iter().map(|t| t.1).max().unwrap_or(FIRST).max(FIRST);
    (start, start + BLOCK)
}

impl Studio {
    /// `project.save`'s parameters.
    pub(super) fn folder_params(&self, p: &Project, take: J) -> J {
        let dir = p.dir();
        json!({
            "dir": dir.to_string_lossy(),
            "details": {
                "name": p.name,
                "id": p.id,
                "author": p.author,
                "version": p.version,
                "mod": shared_details(&dir, &p.cooker),
                "idRanges": if p.ranges.is_object() { p.ranges.clone() } else { json!({}) },
            },
            "local": {
                "gameDir": self.dir,
                "view": self.view.name(),
                "package": self.selected_package,
                "export": self.selected_export,
                "files": p.files,
                "dismissed": p.cooker["dismissed"],
                "idRange": self.prefs.id_range.map(|(start, end)| json!({ "start": start, "end": end })),
            },
            "take": take,
        })
    }

    /// Open the project folder of `file` (its `project.json`): its game
    /// folder on this computer, then its edits.
    pub(super) fn open_folder(&mut self, file: String, cx: &mut Context<Self>) {
        let dir = Path::new(&file).parent().map(|d| d.to_string_lossy().to_string()).unwrap_or_default();
        let read = self.backend.call("project.read", json!({ "dir": dir }));
        let current = self.dir.clone();
        // Changes open without a mod go into this one, and to everybody in it.
        let loose = if self.project.is_none() { self.unsaved_total(cx) } else { 0 };
        let cooked = |g: &str| Some(Path::new(g).join("ChaosGame").join("CookedPCConsole")).filter(|d| d.is_dir()).map(|d| d.to_string_lossy().to_string());
        let found = self.games.iter().find_map(|g| cooked(&g.path));
        cx.spawn(async move |this, cx| {
            let fail = |this: &gpui::WeakEntity<Studio>, cx: &mut gpui::AsyncApp, text: String| {
                let _ = this.update(cx, |this, cx| this.toast(Tone::Error, text, cx));
            };
            let name = super::project::label_of(&file);
            let read = match read.await {
                Ok(r) => r.json,
                Err(e) => return fail(&this, cx, format!("Could not open {name}: {e}")),
            };
            // The game it was open with here, else the one on screen, else one found.
            let game = read["local"]["gameDir"].as_str().filter(|d| !is_network(d) && Path::new(d).is_dir()).map(str::to_string).or(current.clone()).or(found);
            let Some(game) = game else { return fail(&this, cx, format!("Open the game folder {name} is for first, then open the mod again")) };
            if current.as_deref() != Some(game.as_str()) {
                let Ok(open) = this.update(cx, |this, cx| {
                    this.set_status(format!("Opening {game}…"), cx);
                    this.backend.call("workspace.open", json!({ "dir": game }))
                }) else { return };
                match open.await {
                    Ok(o) => {
                        let _ = this.update(cx, |this, cx| this.entered_folder(&game, &o.json, cx));
                    }
                    Err(e) => return fail(&this, cx, format!("Could not open {game}: {e}")),
                }
            }
            let Ok(open) = this.update(cx, |this, cx| {
                this.set_status(format!("Opening {name}…"), cx);
                this.backend.call("project.open", json!({ "dir": dir }))
            }) else { return };
            match open.await {
                Ok(r) => {
                    let _ = this.update(cx, |this, cx| {
                        this.folder_opened(file, &r.json, cx);
                        if loose > 0 && current.is_some() && current == this.dir {
                            this.toast(Tone::Warning, format!("The changes you had open ({loose} {}) are part of {name} now. Undo or discard them if they do not belong in it.", if loose == 1 { "file" } else { "files" }), cx);
                        }
                    });
                }
                Err(e) => fail(&this, cx, format!("Could not open {name}: {e}")),
            }
        })
        .detach();
    }

    fn folder_opened(&mut self, file: String, r: &J, cx: &mut Context<Self>) {
        let (details, local) = (&r["details"], &r["local"]);
        let p = self.taken(&file, details, local, cx);
        for d in [p.mod_files().join("scripts"), p.builds()] {
            let _ = std::fs::create_dir_all(d);
        }
        let name = p.name.clone();
        self.adopt(p);
        self.movies.clear();
        self.focus_mode = false;
        self.folder_loaded(r, cx);
        self.sync_cooker(cx);
        if let (Some(start), Some(end)) = (local["idRange"]["start"].as_i64(), local["idRange"]["end"].as_i64()) {
            self.use_id_range((start, end), cx);
        }
        let n = r["packages"].as_array().map_or(0, |p| p.len());
        let docs = r["docs"].as_array().map_or(0, |p| p.len());
        self.toast(Tone::Success, format!("Opened {name}: {n} changed {} and {docs} changed game data {}", if n == 1 { "package" } else { "packages" }, if docs == 1 { "file" } else { "files" }), cx);
        let differ = strings(&r["gameDiffers"]);
        if !differ.is_empty() {
            let names: Vec<&str> = differ.iter().take(3).map(|f| f.rsplit('/').next().unwrap_or(f)).collect();
            let more = if differ.len() > 3 { format!(" and {} more", differ.len() - 3) } else { String::new() };
            self.toast(Tone::Warning, format!("Your game's {}{more} is not the version this mod was made with. Its changes were put in; check that they look right, or repair the game's files.", names.join(", ")), cx);
        }
        if let Some(pkg) = local["package"].as_str().filter(|p| self.packages.iter().any(|q| q.path == *p)) {
            let place = Place::package(pkg, local["export"].as_u64().map(|i| i as usize));
            self.record(place.clone());
            self.selected_package = None;
            self.go_later(place, cx);
        }
        self.read_git(true, cx);
    }

    /// The project of `details`, saying what it names on somebody else's computer.
    fn taken(&mut self, file: &str, details: &J, local: &J, cx: &mut Context<Self>) -> Project {
        let own = self.prefs.outside_files.get(file).cloned().unwrap_or_default();
        let (p, left) = project_of(file, details, local, &own);
        for l in left {
            if self.shared.warned.insert(l.clone()) {
                self.toast(Tone::Warning, format!("{l} is on somebody else's computer, so it was left out of the mod. Whoever added it can sync once from the Studio to put it in."), cx);
            }
        }
        p
    }

    /// Remember which files outside the project the person chose here.
    pub(super) fn note_outside(&mut self) {
        let Some(p) = self.project.as_ref().filter(|p| p.is_folder()) else { return };
        let (file, now) = (p.file.clone(), outside_files(&p.dir(), &p.cooker));
        if self.prefs.outside_files.get(&file).map_or(&[][..], |v| v) != now {
            if now.is_empty() {
                self.prefs.outside_files.remove(&file);
            } else {
                self.prefs.outside_files.insert(file, now);
            }
            self.prefs.save();
        }
    }

    /// What a save answered: load what came from the folder, keep the questions.
    pub(super) fn folder_saved(&mut self, reply: &Reply, cx: &mut Context<Self>) {
        let r = &reply.json;
        self.note_outside();
        self.folder_loaded(r, cx);
        for w in strings(&r["warnings"]) {
            if self.shared.warned.insert(w.clone()) {
                self.toast(Tone::Info, w, cx);
            }
        }
        // Somebody else changed the details too.
        if r["details"].is_object() {
            if let Some(p) = self.project.clone() {
                let local = json!({ "files": p.files, "dismissed": p.cooker["dismissed"] });
                let file = p.file.clone();
                self.project = Some(self.taken(&file, &r["details"], &local, cx));
                self.cooker = None;
            }
        }
        let conflicts = r["conflicts"].as_array().cloned().unwrap_or_default();
        if !self.shared.merging {
            self.shared.ask_about(conflicts, sides_pictures(reply, "conflicts"));
        }
        if r["written"].as_u64().unwrap_or(0) + r["removed"].as_u64().unwrap_or(0) + r["loaded"].as_u64().unwrap_or(0) > 0 {
            self.shared.versions.stamp += 1;
            self.read_git(false, cx);
        }
        cx.notify();
    }

    /// Edits came in from the folder: everything on screen shows them.
    fn folder_loaded(&mut self, r: &J, cx: &mut Context<Self>) {
        let (packages, clean, docs) = (strings(&r["packages"]), strings(&r["clean"]), strings(&r["docs"]));
        if let Some(p) = &mut self.project {
            p.note_files(strings(&r["files"]));
        }
        for p in &packages {
            self.dirty.insert(p.clone());
        }
        for p in &clean {
            self.dirty.remove(p);
        }
        self.seen_dirty = self.dirty.clone();
        let touched = |p: &str| packages.iter().chain(&clean).any(|q| super::project::same_path(p, q));
        // A movie with stage edits not applied yet keeps them.
        self.movies.retain(|(p, _), m| !touched(p) || m.read(cx).has_unapplied());
        if self.map.is_some() && packages.iter().chain(&clean).any(|p| p.to_ascii_lowercase().ends_with(".upk")) {
            self.map = None;
        }
        if !docs.is_empty() {
            self.applied_docs = true;
            if let Some(a) = &self.assembly {
                a.update(cx, |a, cx| a.reopen(cx));
            }
        }
        if let Some(problems) = r["problems"].as_array() {
            self.shared.damaged = problems.iter().filter(|p| p["damaged"] == true).filter_map(|p| p["path"].as_str().map(str::to_string)).collect();
            self.shared.problems = problems.iter().map(|p| (p["path"].as_str().unwrap_or_default().to_string(), p["why"].as_str().unwrap_or_default().to_string())).collect();
        }
        let shown = self.open.as_ref().map(|t| t.path.clone()).filter(|p| touched(p));
        if let Some(path) = shown {
            let call = self.backend.call("package.tables", json!({ "path": path }));
            cx.spawn(async move |this, cx| {
                if let Ok(t) = call.await {
                    let _ = this.update(cx, |this, cx| this.reload_tables(&path, &t.json, None, cx));
                }
            })
            .detach();
        }
        if let Some(c) = self.cooker.clone() {
            c.update(cx, |c, cx| c.refresh(cx));
        }
        cx.notify();
    }

    /// The window has the person's attention again: look at the folder.
    pub(super) fn window_activated(&mut self, active: bool, cx: &mut Context<Self>) {
        self.shared.active = active;
        let busy = self.shared.busy.is_some() || self.project_saving == super::project::Saving::Writing;
        if !active || busy || !self.project.as_ref().is_some_and(|p| p.is_folder()) {
            return;
        }
        let call = self.backend.call("project.status", json!({}));
        cx.spawn(async move |this, cx| {
            let Ok(r) = call.await else { return };
            let _ = this.update(cx, |this, cx| {
                if r.json["changed"].as_array().is_some_and(|c| !c.is_empty()) && this.shared.busy.is_none() {
                    this.save_project(cx);
                }
                this.read_git(true, cx);
            });
        })
        .detach();
    }

    /// Before new content is made: ids nobody else working on the mod takes.
    pub(super) fn claim_ids(&mut self, cx: &mut Context<Self>) {
        let shared = self.shared.status.as_ref().is_some_and(|s| s.remote);
        let Some(p) = self.project.as_ref().filter(|p| p.is_folder()) else { return };
        if !shared && p.ranges.as_object().is_none_or(Map::is_empty) {
            return;
        }
        let who = self.shared.who.clone().or(Some(p.author.clone()).filter(|a| !a.trim().is_empty())).unwrap_or_else(|| "me".into());
        let (start, end) = block_for(&p.ranges, &who, self.prefs.id_range);
        let entry = json!({ "end": end, "who": who });
        if p.ranges[start.to_string()] != entry {
            let p = self.project.as_mut().expect("checked");
            if !p.ranges.is_object() {
                p.ranges = json!({});
            }
            p.ranges[start.to_string()] = entry;
            crate::backend::EDITS.fetch_add(1, Ordering::SeqCst);
            self.toast(Tone::Info, format!("Your new content takes ids from {start} to {}: written in the mod, so nobody else uses them", end - 1), cx);
        }
        if self.prefs.id_range != Some((start, end)) {
            self.use_id_range((start, end), cx);
        }
    }

    // ----- older projects --------------------------------------------------------------------

    pub(super) fn convert_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.project.clone().filter(|p| !p.is_folder()) else { return };
        let me = cx.entity().downgrade();
        dialogs::confirm(
            window,
            cx,
            format!("Make {} a folder of files?", p.name),
            format!("Every changed object, table row and sound gets its own file next to {0}, so several people can work on the mod and git can combine their changes. The Studio checks that nothing is lost and keeps {0} as {0}.bak. Studios older than this one cannot open the mod afterwards.", file_name(&p.file)),
            "Convert",
            false,
            move |window, cx| {
                let _ = me.update(cx, |this, cx| this.convert_project(window, cx));
            },
        );
    }

    pub(super) fn convert_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.project.clone().filter(|p| !p.is_folder()) else { return };
        // Stage and curve edits not applied yet belong to it.
        let Some(keep) = self.keep(cx) else { return };
        let mut params = self.folder_params(&p, J::Null);
        params["from"] = json!(p.file);
        self.shared.busy = Some("Converting…".into());
        cx.notify();
        let backend = self.backend.clone();
        cx.spawn_in(window, async move |this, cx| {
            let r = match keep.await {
                Ok(_) => backend.call("project.convert", params).await,
                Err(e) => Err(e),
            };
            let _ = this.update(cx, |this, cx| {
                this.shared.busy = None;
                match r {
                    Ok(r) => {
                        let file = p.dir().join(FOLDER_FILE).to_string_lossy().to_string();
                        this.prefs.projects.retain(|f| *f != p.file);
                        let now = this.project.clone().unwrap_or(p);
                        this.adopt(Project { file, ..now });
                        this.folder_saved(&r, cx);
                        this.toast(Tone::Success, format!("The mod is a folder of files now ({} in edits/). The old file is kept as {}", r.json["count"].as_u64().unwrap_or(1).saturating_sub(1), file_name(r.json["backup"].as_str().unwrap_or_default())), cx);
                        this.read_git(false, cx);
                    }
                    Err(e) => this.toast(Tone::Error, format!("Not converted: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ----- questions -------------------------------------------------------------------------

    /// Under the header: what waits for an answer.
    pub(super) fn render_project_banner(&mut self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        use super::commands::Cmd;
        if self.shared.busy.is_some() {
            return self.render_busy(cx);
        }
        let p = self.project.as_ref()?;
        let theme = cx.theme().clone();
        let (n, bad) = (self.shared.conflicts.len(), self.shared.problems.len());
        let bar = |tint: gpui::Hsla, text: String| h_flex().px_3().py_1().gap_3().bg(tint.opacity(0.15)).border_b_1().border_color(theme.border).text_sm().child(div().flex_1().min_w_0().child(text));
        let show = |label: &'static str, cmd: Cmd, cx: &mut Context<Self>| Button::new("project-banner").xsmall().label(label).on_click(cx.listener(move |this, _, window, cx| this.run(cmd, window, cx)));
        // The page itself says it.
        let there = self.view == super::View::Share && self.share_tab == ShareTab::Questions;
        if there && (n > 0 || bad > 0) {
            return None;
        }
        if n > 0 {
            let text = if n == 1 { "You and somebody else changed the same thing. Choose which to keep.".to_string() } else { format!("You and somebody else changed the same {n} things. Choose which to keep.") };
            return Some(bar(theme.warning, text).child(show("Choose", Cmd::ProjectQuestions, cx)).into_any_element());
        }
        if self.shared.busy.is_none() && self.shared.status.as_ref().is_some_and(|s| s.going == git::Going::Merge) {
            return Some(bar(theme.warning, "The last sync was not finished: the others' changes are half in.".into()).child(show("Go on…", Cmd::SyncProject, cx)).into_any_element());
        }
        if bad > 0 {
            let text = format!("{bad} {} of the mod could not be used as {} (nothing was deleted).", if bad == 1 { "file" } else { "files" }, if bad == 1 { "it is" } else { "they are" });
            return Some(bar(theme.warning, text).child(show("Show", Cmd::ProjectQuestions, cx)).into_any_element());
        }
        if !p.is_folder() && !self.shared.no_convert && self.shared.busy.is_none() {
            return Some(
                bar(theme.info, "This mod is one .twrk file. As a folder of files, several people can work on it and git can keep its history.".into())
                    .child(show("Convert…", Cmd::ConvertProject, cx))
                    .child(Button::new("project-banner-later").xsmall().ghost().label("Not now").on_click(cx.listener(|this, _, _, cx| {
                        this.shared.no_convert = true;
                        cx.notify();
                    })))
                    .into_any_element(),
            );
        }
        None
    }

    /// The questions a sync ended with, where there was no window to show them.
    pub(super) fn show_pending_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.shared.ask) && !self.shared.conflicts.is_empty() {
            self.visit(Place::Share(ShareTab::Questions), window, cx);
        }
    }

    fn answer(&mut self, take: J, window: &mut Window, cx: &mut Context<Self>) {
        self.shared.conflicts.clear();
        if std::mem::take(&mut self.shared.merging) {
            self.start_sync(None, true, take, window, cx);
        } else {
            self.save_project_with(take, cx);
        }
    }

    /// Answer every question with `side`.
    pub(super) fn choose_all(&mut self, side: &'static str, cx: &mut Context<Self>) {
        self.shared.answers = self.shared.questions().into_iter().map(|q| (q, side)).collect();
        cx.notify();
    }

    /// Put the chosen versions in, once every question has an answer.
    pub(super) fn use_answers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let n = self.shared.questions().len();
        if n == 0 || self.shared.answers.len() < n || self.shared.busy.is_some() {
            return;
        }
        let take = take_of(&std::mem::take(&mut self.shared.answers));
        self.answer(take, window, cx);
        self.visit(Place::Share(ShareTab::Changes), window, cx);
    }

    /// Dev: answer every question with `side`.
    pub(super) fn answer_all(&mut self, side: &str, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        let side = ["mine", "theirs"].into_iter().find(|s| *s == side).ok_or("project answer mine|theirs")?;
        self.choose_all(side, cx);
        self.use_answers(window, cx);
        Ok(())
    }

    /// For `studio_project` and the driver.
    pub(super) fn shared_json(&self) -> J {
        let s = &self.shared;
        json!({
            "folder": self.project.as_ref().map(|p| p.is_folder()),
            "conflicts": s.conflicts,
            "merging": s.merging,
            "problems": s.problems.iter().map(|(p, w)| json!({ "path": p, "why": w })).collect::<Vec<_>>(),
            "busy": s.busy.as_ref().map(|b| b.to_string()),
            "idRanges": self.project.as_ref().map(|p| p.ranges.clone()),
            "git": s.status.as_ref().map(|g| json!({ "branch": g.branch, "upstream": g.upstream, "ahead": g.ahead, "behind": g.behind, "changed": g.changed.len(), "merging": g.going == git::Going::Merge })),
        })
    }
}

/// Answers by file and place as `project.save` and `project.merge` take them.
fn take_of(answers: &BTreeMap<(String, String), &'static str>) -> J {
    let mut take = Map::new();
    for ((path, at), side) in answers {
        if at.is_empty() {
            take.insert(path.clone(), json!(side));
        } else if let Some(o) = take.entry(path.clone()).or_insert_with(|| json!({})).as_object_mut() {
            o.insert(at.clone(), json!(side));
        }
    }
    J::Object(take)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn details_travel() {
        let dir = std::env::temp_dir().join("tempest-details");
        let file = dir.join(FOLDER_FILE).to_string_lossy().to_string();
        let icon = dir.join("assets").join("icon.png").to_string_lossy().to_string();
        let cooker = json!({ "name": "A", "id": "a", "author": "x", "version": "1.0.0", "readme": "r", "icon": icon, "extras": [{ "src": icon, "dest": "d" }], "dismissed": { "/game/a.upk": 5 } });
        let kept = shared_details(&dir, &cooker);
        assert_eq!(kept, json!({ "readme": "r", "icon": "assets/icon.png", "extras": [{ "src": "assets/icon.png", "dest": "d" }] }));
        let details = json!({ "name": "A", "id": "a", "author": "x", "version": "1.0.0", "mod": kept });
        let (p, left) = project_of(&file, &details, &json!({ "files": ["a.upk"], "dismissed": { "/game/a.upk": 5 } }), &[]);
        assert!(left.is_empty());
        assert_eq!((p.cooker, p.files, p.ranges), (cooker, vec!["a.upk".to_string()], json!({})));
        assert!(Project { file, ..Default::default() }.is_folder());
        assert_eq!(shared_details(&dir, &J::Null), J::Null);
    }

    #[test]
    fn only_files_chosen_here_are_taken() {
        let dir = std::env::temp_dir().join("tempest-details");
        let file = dir.join(FOLDER_FILE).to_string_lossy().to_string();
        let bad = ["/home/me/.ssh/id_rsa", "C:\\Users\\me\\x", "\\\\server\\x", "../../x", "a/../../x"];
        let details = json!({ "mod": { "icon": bad[0], "extras": bad.iter().chain(&["assets/ok"]).map(|b| json!({ "src": b, "dest": "d" })).collect::<Vec<_>>() } });
        let (p, left) = project_of(&file, &details, &J::Null, &[]);
        assert_eq!((p.cooker["icon"].as_str(), p.cooker["extras"].as_array().unwrap().len(), left.len()), (Some(""), 1, 6));
        assert!(outside_files(&dir, &p.cooker).is_empty());
        let mine = std::env::temp_dir().join("mine.png").to_string_lossy().to_string();
        let details = json!({ "mod": { "icon": mine } });
        let (p, left) = project_of(&file, &details, &J::Null, std::slice::from_ref(&mine));
        assert_eq!((outside_files(&dir, &p.cooker), left.len()), (vec![mine], 0));
    }

    #[test]
    fn everybody_has_their_own_ids() {
        assert_eq!(block_for(&json!({}), "Ann", None), (FIRST, FIRST + BLOCK));
        let r = json!({ "2000000": { "end": 2100000, "who": "Ann" } });
        assert_eq!(block_for(&r, "Ann", None), (2000000, 2100000));
        assert_eq!(block_for(&r, "Bo", None), (2100000, 2200000));
        // The one in use stays, unless somebody has it.
        assert_eq!(block_for(&r, "Bo", Some((5000000, 5000100))), (5000000, 5000100));
        assert_eq!(block_for(&r, "Bo", Some((2050000, 2050100))), (2100000, 2200000));
        assert_eq!(block_for(&r, "Bo", Some((2000000, 2100000))), (2100000, 2200000));
    }

    #[test]
    fn answers_are_by_file_and_place() {
        let a = BTreeMap::from([(("a".to_string(), String::new()), "mine"), (("b".to_string(), "/row/X".to_string()), "theirs"), (("b".to_string(), "/row/Y".to_string()), "mine")]);
        assert_eq!(take_of(&a), json!({ "a": "mine", "b": { "/row/X": "theirs", "/row/Y": "mine" } }));
    }
}
