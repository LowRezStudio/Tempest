//! The versions of a shared mod: what changed since the last one, the
//! history, what each version changed, and going back. `share.rs` draws it;
//! `git.rs` reads and writes; `project.diff` puts it in words.
//!
//! Going back never removes a version: the files become what they were and
//! that is a new version, so going back can be gone back on. What is open is
//! committed first, and a change undone alone is kept in `.studio/replaced`.

use std::collections::{BTreeSet, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use gpui::{div, prelude::*, px, AsyncApp, Context, Image, ImageFormat, WeakEntity, Window};
use gpui_component::{h_flex, v_flex, ActiveTheme, WindowExt};
use serde_json::{json, Value as J};
use tempest_assets::project::{under, write_file, FILE, LOCAL};

use super::project_git::{background, describe, on, plural};
use super::{dialogs, Place, Studio, Tone};
use crate::git::{Commit, Git, Going};

/// Versions read at a time.
const PAGE: usize = 40;
/// Files of one version that are listed; the rest is counted.
const FILES: usize = 200;
/// So few changes are shown open.
const OPEN: usize = 3;

/// The page's part that is shown.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ShareTab {
    #[default]
    Changes,
    History,
    /// One version, by its id.
    Version(String),
    /// What two people changed, to choose from.
    Questions,
}

/// What is compared.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scope {
    /// The last version with what is on this computer.
    Now,
    /// A version with the one before it.
    Version(String),
    /// The last version with an older one: what going back would do.
    Back(String),
}

/// A file's change in words, with its pictures.
#[derive(Clone, Default)]
pub struct Full {
    pub json: J,
    pub was: Option<Arc<Image>>,
    pub now: Option<Arc<Image>>,
}

pub struct DiffFile {
    pub path: String,
    /// `A`, `M` or `D`.
    pub kind: char,
    /// What it is (`project.diff` with `brief`).
    pub info: J,
    pub full: Option<Full>,
}

#[derive(Default)]
pub struct Diff {
    pub scope: Option<Scope>,
    key: String,
    asked: String,
    pub files: Vec<DiffFile>,
    /// Those not listed.
    pub more: usize,
    pub loading: bool,
    pub error: Option<String>,
    pub open: BTreeSet<String>,
    /// Files whose every field is shown.
    pub all: HashSet<String>,
    reading: HashSet<String>,
}

#[derive(Default)]
pub struct Versions {
    /// Moves whenever the project's files were written or loaded.
    pub stamp: usize,
    pub log: Vec<Commit>,
    /// The others' versions this computer does not have in the mod yet.
    pub incoming: Vec<Commit>,
    pub unsent: HashSet<String>,
    /// There are older ones.
    pub more: bool,
    pub loading: bool,
    pub error: Option<String>,
    key: String,
    pub diff: Diff,
    /// On a version's page: what going back would change, not what it changed.
    pub back: bool,
}

impl Versions {
    pub fn commit(&self, id: &str) -> Option<&Commit> {
        self.log.iter().chain(&self.incoming).find(|c| c.id == id)
    }
}

/// A picture from a reply's payload.
pub fn picture(png: &[u8]) -> Arc<Image> {
    let format = if png.starts_with(b"\xff\xd8") { ImageFormat::Jpeg } else { ImageFormat::Png };
    Arc::new(Image::from_bytes(format, png.to_vec()))
}

/// The first line of a version's message.
pub fn title(c: &Commit) -> String {
    let t = c.message.lines().next().unwrap_or_default().trim();
    if t.is_empty() { "(nothing was written)".into() } else { t.to_string() }
}

/// Ids a mod gave out stay given out, whatever version it goes back to:
/// somebody's new content would get numbers that are in use.
fn keep_ranges(dir: &Path, before: &J) -> std::io::Result<()> {
    let file = dir.join(FILE);
    let Ok(mut now) = serde_json::from_slice::<J>(&std::fs::read(&file)?) else { return Ok(()) };
    let mut all = now["idRanges"].as_object().cloned().unwrap_or_default();
    let count = all.len();
    for (k, v) in before["idRanges"].as_object().into_iter().flatten() {
        all.entry(k.clone()).or_insert_with(|| v.clone());
    }
    if all.len() != count {
        now["idRanges"] = J::Object(all);
        std::fs::write(&file, tempest_assets::project::text(&now))?;
    }
    Ok(())
}

impl Studio {
    fn versions_ready(&self) -> bool {
        self.shared.status.is_some() && self.shared.busy.is_none()
    }

    /// Called while the page is drawn: reads what it shows when that is new.
    pub(super) fn sync_versions(&mut self, tab: &ShareTab, cx: &mut Context<Self>) {
        if !self.versions_ready() {
            return;
        }
        let s = self.shared.status.clone().unwrap_or_default();
        let v = &mut self.shared.versions;
        let key = format!("{} {} {}", s.head, s.ahead, s.behind);
        if !v.loading && v.key != key && s.born {
            v.key = key;
            self.read_log(false, cx);
        }
        let v = &self.shared.versions;
        let (scope, key) = match tab {
            ShareTab::Changes => (Scope::Now, format!("{} {} {:?} {:?}", v.stamp, s.head, s.changed, s.kinds)),
            ShareTab::Version(id) if v.back => (Scope::Back(id.clone()), format!("{id} {}", s.head)),
            ShareTab::Version(id) => (Scope::Version(id.clone()), id.clone()),
            _ => return,
        };
        let d = &mut self.shared.versions.diff;
        if d.scope.as_ref() != Some(&scope) {
            *d = Diff { scope: Some(scope.clone()), ..Default::default() };
        }
        if d.asked != key {
            d.asked = key.clone();
            self.read_diff(scope, key, cx);
        }
    }

    /// The history: its newest versions, or (`older`) the next ones down.
    pub(super) fn read_log(&mut self, older: bool, cx: &mut Context<Self>) {
        let Ok(g) = self.shared.git() else { return };
        let (dir, upstream) = (self.shared.dir.clone(), self.shared.status.as_ref().is_some_and(|s| s.upstream.is_some()));
        let v = &mut self.shared.versions;
        let (skip, n) = if older { (v.log.len(), PAGE) } else { (0, PAGE.max(v.log.len())) };
        v.loading = true;
        cx.spawn(async move |this, cx| {
            let r = on(cx, &g, move |g| {
                let log = g.log("HEAD", skip, n + 1)?;
                // A repository nobody else has: everything is only here.
                let (incoming, unsent) = if upstream { (g.log("HEAD..@{upstream}", 0, PAGE)?, g.ids("@{upstream}..HEAD")?) } else { Default::default() };
                Ok((log, incoming, unsent))
            })
            .await;
            let _ = this.update(cx, |this, cx| {
                if this.shared.dir != dir {
                    return;
                }
                let v = &mut this.shared.versions;
                v.loading = false;
                match r {
                    Ok((mut log, incoming, unsent)) => {
                        v.more = log.len() > n;
                        log.truncate(n);
                        if !older {
                            v.log.clear();
                        }
                        v.log.extend(log);
                        (v.incoming, v.unsent, v.error) = (incoming, unsent.into_iter().collect(), None);
                    }
                    Err(e) => v.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Both versions of `files` to the backend, and what it says about them.
    async fn compare(this: &WeakEntity<Studio>, cx: &mut AsyncApp, g: &Git, revs: (Option<String>, Option<String>), files: Vec<(char, String)>, brief: bool) -> Result<Vec<Full>, String> {
        static SERIAL: AtomicUsize = AtomicUsize::new(0);
        let gone = || "the mod was closed".to_string();
        let dir = this.update(cx, |this, _| this.shared.dir.clone()).map_err(|_| gone())?;
        let temp = super::state_file("git").ok_or("no settings folder")?.join(format!("diff-{}-{}", std::process::id(), SERIAL.fetch_add(1, Ordering::SeqCst)));
        let t = temp.clone();
        let made = on(cx, g, move |g| {
            let io = |e: std::io::Error| crate::git::Error::Failed(format!("{}: {e}", t.display()));
            std::fs::create_dir_all(&t).map_err(io)?;
            // (file, side) of each version asked for; naming a file takes one.
            let mut ask = Vec::new();
            let mut at = Vec::new();
            let mut out: Vec<J> = Vec::new();
            for (n, (kind, path)) in files.iter().enumerate() {
                out.push(json!({ "path": path }));
                for (side, rev) in [("was", &revs.0), ("now", &revs.1)] {
                    let there = if side == "was" { *kind != 'A' } else { *kind != 'D' };
                    if !there || (brief && side == "was" && *kind != 'D') {
                        continue;
                    }
                    match rev {
                        Some(r) => {
                            ask.push((r.clone(), path.clone()));
                            at.push((n, side));
                        }
                        None if side == "now" => out[n][side] = json!(under(&dir, path).to_string_lossy()),
                        None => {}
                    }
                }
            }
            for ((n, side), bytes) in at.into_iter().zip(g.contents(&ask)?) {
                if let Some(b) = bytes {
                    let to = t.join(format!("{n}.{side}"));
                    std::fs::write(&to, b).map_err(io)?;
                    out[n][side] = json!(to.to_string_lossy());
                }
            }
            Ok(out)
        })
        .await;
        let r = async {
            let call = this.update(cx, |this, _| Ok::<_, String>(this.backend.call("project.diff", json!({ "files": made?, "brief": brief })))).map_err(|_| gone())??;
            call.await
        }
        .await;
        let _ = background(cx, move || std::fs::remove_dir_all(temp)).await;
        let r = r?;
        let side = |f: &J, k: &str| r.bin(&f["pictures"][k]).map(picture);
        Ok(r.json["files"].as_array().into_iter().flatten().map(|f| Full { json: f.clone(), was: side(f, "was"), now: side(f, "now") }).collect())
    }

    /// The two sides of a scope (`None` second: the files here).
    fn sides(&self, scope: &Scope) -> (Option<String>, Option<String>) {
        match scope {
            Scope::Now => (Some("HEAD".into()), None),
            Scope::Version(id) => (self.shared.versions.commit(id).and_then(|c| c.parents.first().cloned()), Some(id.clone())),
            Scope::Back(id) => (Some("HEAD".into()), Some(id.clone())),
        }
    }

    fn read_diff(&mut self, scope: Scope, key: String, cx: &mut Context<Self>) {
        let Ok(g) = self.shared.git() else { return };
        let v = &mut self.shared.versions;
        v.diff.loading = true;
        // A version opened by its id alone (Back, a tab from before).
        let lone = match &scope {
            Scope::Version(id) | Scope::Back(id) if v.commit(id).is_none() => Some(id.clone()),
            _ => None,
        };
        let (dir, status) = (self.shared.dir.clone(), self.shared.status.clone().unwrap_or_default());
        cx.spawn(async move |this, cx| {
            let r: Result<(Vec<DiffFile>, usize), String> = async {
                if let Some(id) = lone {
                    let c = on(cx, &g, move |g| g.log(&id, 0, 1)).await?;
                    let _ = this.update(cx, |this, _| this.shared.versions.incoming.extend(c));
                }
                let revs = this.update(cx, |this, _| this.sides(&scope)).map_err(|_| "the window was closed".to_string())?;
                let mut files: Vec<(char, String)> = match &revs.1 {
                    None => status.kinds.iter().copied().zip(status.changed.iter().cloned()).collect(),
                    Some(to) => {
                        let (from, to) = (revs.0.clone(), to.clone());
                        on(cx, &g, move |g| g.between(from.as_deref(), &to)).await?
                    }
                };
                // What the Studio writes for git itself says nothing about the mod.
                if files.iter().any(|(_, p)| !p.starts_with(".git")) {
                    files.retain(|(_, p)| !p.starts_with(".git"));
                }
                // The edits first, what comes with every mod last.
                files.sort_by_key(|(_, p)| (!p.starts_with("edits/"), !p.starts_with("mod-files/"), p.clone()));
                let more = files.len().saturating_sub(FILES);
                files.truncate(FILES);
                let infos = Self::compare(&this, cx, &g, revs, files.clone(), true).await?;
                Ok((files
                    .into_iter()
                    .zip(infos)
                    .map(|((kind, path), Full { json: mut info, .. })| {
                        // Named without the version before, which this one had.
                        if kind == 'M' && info["change"] == "added" {
                            info["change"] = json!("changed");
                        }
                        DiffFile { path, kind, info, full: None }
                    })
                    .collect(), more))
            }
            .await;
            let _ = this.update(cx, |this, cx| {
                let d = &mut this.shared.versions.diff;
                if this.shared.dir != dir || d.asked != key {
                    return;
                }
                d.loading = false;
                match r {
                    Ok((mut files, more)) => {
                        // What was read stays on screen until it is read again.
                        // A few are open from the start, the ones that come later too.
                        if files.len() <= OPEN {
                            d.open.extend(files.iter().filter(|f| !d.files.iter().any(|o| o.path == f.path)).map(|f| f.path.clone()));
                        }
                        for f in &mut files {
                            f.full = d.files.iter_mut().find(|o| o.path == f.path).and_then(|o| o.full.take());
                        }
                        d.reading.clear();
                        (d.files, d.more, d.error, d.key) = (files, more, None, key);
                        let open: Vec<String> = d.files.iter().map(|f| f.path.clone()).filter(|p| d.open.contains(p)).collect();
                        this.read_files(open, cx);
                    }
                    Err(e) => d.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Everything about these files of the list shown.
    fn read_files(&mut self, paths: Vec<String>, cx: &mut Context<Self>) {
        let Ok(g) = self.shared.git() else { return };
        let Some(scope) = self.shared.versions.diff.scope.clone() else { return };
        let revs = self.sides(&scope);
        let d = &mut self.shared.versions.diff;
        let files: Vec<(char, String)> = d.files.iter().filter(|f| paths.contains(&f.path) && !d.reading.contains(&f.path)).map(|f| (f.kind, f.path.clone())).collect();
        if files.is_empty() {
            return;
        }
        d.reading.extend(files.iter().map(|f| f.1.clone()));
        let key = d.key.clone();
        cx.spawn(async move |this, cx| {
            let r = Self::compare(&this, cx, &g, revs, files.clone(), false).await;
            let _ = this.update(cx, |this, cx| {
                let d = &mut this.shared.versions.diff;
                if d.scope.as_ref() != Some(&scope) || d.key != key {
                    return;
                }
                let full = r.unwrap_or_else(|e| vec![Full { json: json!({ "note": e }), ..Default::default() }; files.len()]);
                for ((_, path), full) in files.into_iter().zip(full) {
                    d.reading.remove(&path);
                    if let Some(f) = d.files.iter_mut().find(|f| f.path == path) {
                        f.full = Some(full);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn toggle_file(&mut self, path: String, cx: &mut Context<Self>) {
        let d = &mut self.shared.versions.diff;
        if !d.open.remove(&path) {
            d.open.insert(path.clone());
            self.read_files(vec![path], cx);
        }
        cx.notify();
    }

    /// Where a changed thing is edited.
    pub(super) fn open_diff(&mut self, info: &J, window: &mut Window, cx: &mut Context<Self>) {
        let o = &info["open"];
        if let Some(doc) = o["doc"].as_str() {
            return self.visit(Place::Assembly { file: doc.into(), path: Vec::new(), table: o["table"].as_str().map(str::to_string), row: None }, window, cx);
        }
        let Some(path) = o["path"].as_str() else { return };
        match (o["export"].as_u64(), self.packages.iter().find(|p| !p.map && super::project::same_path(&p.path, path)).map(|p| p.path.clone())) {
            (Some(i), Some(p)) => self.visit(Place::package(p, Some(i as usize)), window, cx),
            _ => self.open_changed(path.to_string(), None, window, cx),
        }
    }

    // ----- going back ------------------------------------------------------------------------

    /// Run `then` once git knows whose name to put on a version.
    fn with_name(&mut self, window: &mut Window, cx: &mut Context<Self>, then: impl Fn(&mut Studio, &mut Window, &mut Context<Studio>) + 'static) {
        if self.shared.who.is_some() || self.shared.identity.is_some() {
            return then(self, window, cx);
        }
        let author = self.project.as_ref().map(|p| p.author.clone()).unwrap_or_default();
        let (name, email) = (dialogs::new_input(window, cx, &author, "the name others see"), dialogs::new_input(window, cx, "", "you@example.com"));
        let focus = dialogs::focus_once(&name);
        let me = cx.entity().downgrade();
        let then = std::rc::Rc::new(then);
        window.open_dialog(cx, move |dialog, window, cx| {
            focus(window, cx);
            let theme = cx.theme().clone();
            let (n, e) = (name.read(cx).value().trim().to_string(), email.read(cx).value().trim().to_string());
            let ok = !n.is_empty() && e.contains('@');
            let (me, then) = (me.clone(), then.clone());
            dialog
                .title("Whose version is it?")
                .w(px(520.0))
                .child(
                    v_flex()
                        .gap_2()
                        .child(h_flex().gap_2().child(div().flex_1().child(dialogs::field("Your name", &name, cx))).child(div().flex_1().child(dialogs::field("Your email", &email, cx))))
                        .child(super::ui::hint("Git writes both on every version, for everybody who can see the repository. GitHub has a private address for this in its email settings.", &theme)),
                )
                .footer(dialogs::footer("Continue", false, ok, move |window, cx| {
                    window.close_dialog(cx);
                    let (id, then) = ((n.clone(), e.clone()), then.clone());
                    let _ = me.update(cx, |this, cx| {
                        this.shared.identity = Some(id);
                        then(this, window, cx);
                    });
                }))
        });
    }

    /// Everything open into the files, and (`commit`) those into a version.
    /// `false`: there are questions first.
    async fn put_away(this: &WeakEntity<Studio>, cx: &mut AsyncApp, g: &Git, commit: bool) -> Result<bool, String> {
        while this.update(cx, |this, _| this.shared.reading).unwrap_or(false) {
            cx.background_executor().timer(Duration::from_millis(20)).await;
        }
        if !Self::write_all(this, cx).await? {
            return Ok(false);
        }
        if let Some((name, email)) = this.update(cx, |this, _| this.shared.identity.take()).ok().flatten() {
            on(cx, g, move |g| g.set_identity(&name, &email)).await?;
        }
        let s = on(cx, g, Git::status).await?;
        match s.going {
            Going::Nothing => {}
            Going::Merge => return Err("the last sync is not finished: go on with it or stop it first".into()),
            Going::Other(what) => return Err(format!("a {what} is going on in this repository: finish or cancel it with your git app first")),
        }
        if commit && s.branch.is_none() {
            return Err("this repository is not on a branch: switch to one with your git app first".into());
        }
        if commit && !s.changed.is_empty() {
            let damaged = this.update(cx, |this, _| this.shared.damaged.clone()).unwrap_or_default();
            if let Some(f) = s.changed.iter().find(|f| damaged.contains(f)) {
                return Err(format!("{f} is damaged: undo its change first"));
            }
            let text = format!("Change {}", describe(&s.changed));
            on(cx, g, move |g| g.commit(&text)).await?;
        }
        Ok(true)
    }

    /// Run one of the jobs below with the repository taken, and say how it ended.
    fn version_job<F>(&mut self, what: &str, failed: &'static str, window: &mut Window, cx: &mut Context<Self>, job: impl FnOnce(WeakEntity<Studio>, gpui::AsyncWindowContext, Git) -> F + 'static)
    where
        F: std::future::Future<Output = Result<Option<String>, String>> + 'static,
    {
        if !self.begin(what, cx) {
            return;
        }
        let g = match self.shared.git() {
            Ok(g) => g,
            Err(e) => {
                self.toast(Tone::Error, e, cx);
                return self.end(cx);
            }
        };
        cx.spawn_in(window, async move |this, cx| {
            let r = job(this.clone(), cx.clone(), g).await;
            let _ = this.update(cx, |this, cx| {
                this.shared.versions.stamp += 1;
                match r {
                    Ok(Some(said)) => this.toast(Tone::Success, said, cx),
                    Ok(None) => {}
                    Err(e) => this.toast(Tone::Error, format!("{failed}: {e}"), cx),
                }
                this.end(cx);
            });
        })
        .detach();
    }

    /// Files as they were in version `id`, here and not committed; what they
    /// are now is kept in `.studio/replaced`.
    fn bring_files(&mut self, id: String, paths: Vec<String>, said: String, window: &mut Window, cx: &mut Context<Self>) {
        let dir = self.shared.dir.clone();
        self.version_job("Changing it back…", "Not changed", window, cx, move |this, mut cx, g| async move {
            let cx = &mut cx;
            if !Self::put_away(&this, cx, &g, false).await? {
                return Ok(None);
            }
            on(cx, &g, move |g| {
                let kept = dir.join(LOCAL).join("replaced").join("undone");
                for p in &paths {
                    if let Ok(b) = std::fs::read(under(&dir, p)) {
                        let to = under(&kept, p);
                        write_file(&to, &b).map_err(|e| crate::git::Error::Failed(format!("{}: {e}", to.display())))?;
                    }
                    g.restore_file(&id, p)?;
                }
                Ok(())
            })
            .await?;
            Ok(Self::write_all(&this, cx).await?.then_some(said))
        });
    }

    /// Undo changes that were not committed yet.
    pub(super) fn undo_files(&mut self, paths: Vec<String>, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let me = cx.entity().downgrade();
        let all = paths.len() > 1;
        let title = if all { format!("Undo all {} changes?", paths.len()) } else { format!("Undo the change to {name}?") };
        let body = if all { "The mod becomes what it was at its last version." } else { "It becomes what it was at the mod's last version. Everything else stays." };
        dialogs::confirm(window, cx, title, format!("{body} What it is now is kept in the mod's .studio/replaced folder."), if all { "Undo all" } else { "Undo it" }, true, move |window, cx| {
            let (paths, name) = (paths.clone(), name.clone());
            let _ = me.update(cx, |this, cx| {
                let said = if all { "All changes since the last version are undone".to_string() } else { format!("{name} is what it was at the last version") };
                this.bring_files("HEAD".into(), paths, said, window, cx);
            });
        });
    }

    /// Take one thing as it was in version `id`.
    pub(super) fn take_file(&mut self, id: String, path: String, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(when) = self.shared.versions.commit(&id).map(|c| c.date.clone()) else { return };
        let said = format!("{name} is what it was on {when}. It is one of your changes now: sync to send it.");
        if !self.shared.status.as_ref().is_some_and(|s| s.changed.contains(&path)) {
            return self.bring_files(id, vec![path], said, window, cx);
        }
        let me = cx.entity().downgrade();
        dialogs::confirm(window, cx, format!("Replace your change to {name}?"), format!("You changed it since the last version. It becomes what it was on {when}; what it is now is kept in the mod's .studio/replaced folder."), "Replace it", true, move |window, cx| {
            let (id, path, said) = (id.clone(), path.clone(), said.clone());
            let _ = me.update(cx, |this, cx| this.bring_files(id, vec![path], said, window, cx));
        });
    }

    /// Ask, then make the whole mod what it was in version `id`.
    pub(super) fn go_back_dialog(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(c) = self.shared.versions.commit(&id).cloned() else { return };
        let since = self.shared.versions.log.iter().position(|l| l.id == id).unwrap_or(0);
        let open = self.shared.status.as_ref().is_some_and(|s| !s.changed.is_empty());
        let me = cx.entity().downgrade();
        let body = format!(
            "The mod becomes what it was on {} (“{}”, by {}). Nothing is lost: the {} made since {} in the history, and you can go back to {} the same way.{} The others get this at your next sync.",
            c.date,
            title(&c),
            c.who,
            if since == 1 { "version".to_string() } else { format!("{since} versions") },
            if since == 1 { "stays" } else { "stay" },
            if since == 1 { "it" } else { "any of them" },
            if open { " Your changes since the last version are kept as a version first." } else { "" },
        );
        self.with_name(window, cx, move |_, window, cx| {
            let (me, c) = (me.clone(), c.clone());
            dialogs::confirm(window, cx, "Go back to this version?", body.clone(), "Go back", false, move |window, cx| {
                let c = c.clone();
                let _ = me.update(cx, |this, cx| this.go_back(c, window, cx));
            });
        });
    }

    fn go_back(&mut self, c: Commit, window: &mut Window, cx: &mut Context<Self>) {
        let dir = self.shared.dir.clone();
        self.version_job("Going back…", "The mod did not go back", window, cx, move |this, mut cx, g| async move {
            let cx = &mut cx;
            if !Self::put_away(&this, cx, &g, true).await? {
                return Ok(None);
            }
            let (id, message) = (c.id.clone(), format!("Go back to \"{}\"\n\nThe mod as it was on {} ({}).", title(&c), c.date, &c.id[..c.id.len().min(8)]));
            let d = dir.clone();
            on(cx, &g, move |g| {
                let before = std::fs::read(d.join(FILE)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(J::Null);
                g.restore(&id)?;
                keep_ranges(&d, &before).map_err(|e| crate::git::Error::Failed(format!("{FILE}: {e}")))
            })
            .await?;
            if !Self::write_all(&this, cx).await? {
                return Ok(None);
            }
            let any = on(cx, &g, move |g| g.commit(&message)).await?;
            let _ = this.update_in(cx, |this, window, cx| this.visit(Place::Share(ShareTab::History), window, cx));
            Ok(Some(if any { format!("The mod is what it was on {}. Sync to send it to the others.", c.date) } else { "The mod is already what it was then".into() }))
        });
    }

    /// Ask, then take back what version `id` changed and nothing else.
    pub(super) fn undo_version_dialog(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(c) = self.shared.versions.commit(&id).cloned() else { return };
        let me = cx.entity().downgrade();
        let body = format!("What “{}” changed becomes what it was before it; everything done since stays. Values that were changed again later are left alone, and you are told which. This makes a new version, so it can be undone too.", title(&c));
        self.with_name(window, cx, move |_, window, cx| {
            let (me, c) = (me.clone(), c.clone());
            dialogs::confirm(window, cx, "Undo only this version?", body.clone(), "Undo it", false, move |window, cx| {
                let c = c.clone();
                let _ = me.update(cx, |this, cx| this.undo_version(c, window, cx));
            });
        });
    }

    fn undo_version(&mut self, c: Commit, window: &mut Window, cx: &mut Context<Self>) {
        let dir = self.shared.dir.clone();
        self.version_job("Undoing that version…", "Not undone", window, cx, move |this, mut cx, g| async move {
            let cx = &mut cx;
            if !Self::put_away(&this, cx, &g, true).await? {
                return Ok(None);
            }
            let temp = super::state_file("git").ok_or("no settings folder")?.join(format!("undo-{}", std::process::id()));
            let r = Self::take_back(&this, cx, &g, &c, &dir, &temp).await;
            let _ = background(cx, move || std::fs::remove_dir_all(temp)).await;
            let (done, left) = r?;
            let left_text = {
                let names: Vec<&str> = left.iter().take(4).map(String::as_str).collect();
                format!("{}{}", names.join(", "), if left.len() > 4 { format!(" and {} more", left.len() - 4) } else { String::new() })
            };
            if done == 0 {
                return Err(if left.is_empty() { "nothing it changed is in the mod any more".into() } else { format!("what it changed was changed again since ({left_text}). Open the version and take back the parts you want.") });
            }
            if !Self::write_all(&this, cx).await? {
                return Ok(None);
            }
            let message = format!("Undo \"{}\"\n\nThe version of {} ({}).", title(&c), c.date, &c.id[..c.id.len().min(8)]);
            on(cx, &g, move |g| g.commit(&message)).await?;
            let _ = this.update_in(cx, |this, window, cx| {
                this.visit(Place::Share(ShareTab::History), window, cx);
                if !left.is_empty() {
                    this.toast(Tone::Warning, format!("Left as they are, because they were changed again since: {left_text}"), cx);
                }
            });
            Ok(Some(format!("“{}” is undone. Sync to send that to the others.", title(&c))))
        });
    }

    /// A merge the other way round: from the version to what was before it,
    /// into what is here. How many files changed, and what was left alone.
    async fn take_back(this: &WeakEntity<Studio>, cx: &mut AsyncApp, g: &Git, c: &Commit, dir: &Path, temp: &Path) -> Result<(usize, Vec<String>), String> {
        let (id, parent, t) = (c.id.clone(), c.parents.first().cloned(), temp.to_path_buf());
        let files = on(cx, g, move |g| {
            let io = |e: std::io::Error| crate::git::Error::Failed(format!("{}: {e}", t.display()));
            std::fs::create_dir_all(&t).map_err(io)?;
            let paths: Vec<String> = g.between(parent.as_deref(), &id)?.into_iter().map(|f| f.1).collect();
            let mut files: Vec<J> = paths.iter().enumerate().map(|(n, p)| json!({ "path": p, "out": t.join(format!("{n}.out")).to_string_lossy() })).collect();
            for (side, rev) in [("base", Some(id.clone())), ("mine", Some("HEAD".to_string())), ("theirs", parent.clone())] {
                let Some(rev) = rev else { continue };
                let ask: Vec<(String, String)> = paths.iter().map(|p| (rev.clone(), p.clone())).collect();
                for (n, b) in g.contents(&ask)?.into_iter().enumerate() {
                    if let Some(b) = b {
                        let to = t.join(format!("{n}.{side}"));
                        std::fs::write(&to, b).map_err(io)?;
                        files[n][side] = json!(to.to_string_lossy());
                    }
                }
            }
            Ok(files)
        })
        .await?;
        let call = this.update(cx, |this, _| this.backend.call("project.merge", json!({ "files": files, "take": J::Null }))).map_err(|_| "the window was closed".to_string())?;
        let merged = call.await?.json["files"].as_array().cloned().unwrap_or_default();
        let dir = dir.to_path_buf();
        on(cx, g, move |_| {
            let before = std::fs::read(dir.join(FILE)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(J::Null);
            let (mut done, mut left) = (0, Vec::new());
            for (m, f) in merged.iter().zip(&files) {
                let path = f["path"].as_str().unwrap_or_default();
                if m["done"] != true {
                    left.push(m["detail"].as_str().filter(|_| m["kind"] == "row").or(m["name"].as_str()).unwrap_or(path).to_string());
                    continue;
                }
                let to = under(&dir, path);
                let io = |e: std::io::Error| crate::git::Error::Failed(format!("{}: {e}", to.display()));
                let now = std::fs::read(&to).ok();
                let new = if m["deleted"] == true { None } else { Some(std::fs::read(f["out"].as_str().unwrap_or_default()).map_err(io)?) };
                if now == new {
                    continue;
                }
                match new {
                    // The mod itself stays, even without its first version.
                    None if path == FILE => continue,
                    None => std::fs::remove_file(&to).map_err(io)?,
                    Some(b) => write_file(&to, &b).map_err(io)?,
                }
                done += 1;
            }
            keep_ranges(&dir, &before).map_err(|e| crate::git::Error::Failed(format!("{FILE}: {e}")))?;
            Ok((done, left))
        })
        .await
    }

    /// What the page's top says: `3 changes to send, 1 new version to get`.
    pub(super) fn sync_words(&self) -> String {
        let Some(s) = &self.shared.status else { return String::new() };
        let mut out = Vec::new();
        if !s.changed.is_empty() {
            out.push(plural(s.changed.len(), "change since the last version", "changes since the last version"));
        }
        if s.ahead > 0 {
            out.push(plural(s.ahead, "version not sent yet", "versions not sent yet"));
        }
        if s.behind > 0 {
            out.push(plural(s.behind, "new version from the others", "new versions from the others"));
        }
        if out.is_empty() { "Everything is sent, and you have everything.".into() } else { out.join(" · ") }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn given_ids_stay_given() {
        let dir = std::env::temp_dir().join(format!("tempest-ranges-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(FILE);
        std::fs::write(&file, r#"{"name":"A","idRanges":{"1":{"end":2}}}"#).unwrap();
        keep_ranges(&dir, &json!({ "idRanges": { "1": { "end": 9 }, "5": { "end": 6 } } })).unwrap();
        let now: J = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(now, json!({ "name": "A", "idRanges": { "1": { "end": 2 }, "5": { "end": 6 } } }));
        let bytes = std::fs::read(&file).unwrap();
        keep_ranges(&dir, &J::Null).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), bytes);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
