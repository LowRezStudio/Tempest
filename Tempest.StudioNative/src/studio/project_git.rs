//! Working on a project with others through git (`crate::git`): share it,
//! get somebody's, and sync, which is commit → fetch → merge → load what
//! came in → push. What two people changed in one object or row is put
//! together by the backend (`project.merge`); what cannot be is asked
//! (`project_folder.rs`), and the merge waits in the repository meanwhile.
//!
//! Git runs only in folders the person shared, cloned or allowed: the
//! settings of a repository from elsewhere can start programs.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{div, prelude::*, px, AsyncApp, Context, WeakEntity, Window};
use gpui_component::button::Button;
use gpui_component::input::Input;
use gpui_component::{h_flex, v_flex, ActiveTheme, Disableable, Icon, IconName, Sizable, WindowExt};
use serde_json::{json, Value as J};

use super::commands::Cmd;
use super::versions::ShareTab;
use super::{dialogs, Place, Studio, Tone};
use crate::git::{self, Git, Going};

/// How often the others' changes are looked for while the window is in use.
const LOOK: Duration = Duration::from_secs(5 * 60);
/// Fetch, merge and push again this often when somebody else was faster.
const TRIES: usize = 4;

/// How a sync ended.
enum End {
    /// Questions are open; the sync goes on once they are answered.
    Asked,
    Committed { any: bool, remote: bool },
    Synced { sent: usize, got: usize },
}

pub(super) async fn background<T: Send + 'static>(cx: &AsyncApp, f: impl FnOnce() -> T + Send + 'static) -> T {
    cx.background_executor().spawn(async move { f() }).await
}

/// Git off the main thread, its error as text.
pub(super) async fn on<T: Send + 'static>(cx: &AsyncApp, g: &Git, f: impl FnOnce(&Git) -> git::Result<T> + Send + 'static) -> Result<T, String> {
    let g = g.clone();
    background(cx, move || f(&g)).await.map_err(|e| e.to_string())
}

pub(super) fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// What a set of the project's files is about: `3 objects of TL_Cassie, 1 row of items`.
pub fn describe(files: &[String]) -> String {
    let (mut objects, mut rows): (BTreeMap<&str, usize>, BTreeMap<&str, usize>) = Default::default();
    let (mut sounds, mut whole, mut shipped, mut details, mut other) = (0, 0, 0, false, 0);
    for f in files {
        let p: Vec<&str> = f.split('/').collect();
        match p.as_slice() {
            ["edits", "objects", rest @ .., _] if !rest.is_empty() => *objects.entry(rest[rest.len() - 1].trim_end_matches(".upk")).or_default() += 1,
            ["edits", "tables", _, table, _] => *rows.entry(table.trim_start_matches("DATA_SET_")).or_default() += 1,
            ["edits", "sounds", ..] => sounds += 1,
            ["edits", ..] => whole += 1,
            ["mod-files", ..] | ["assets", ..] => shipped += 1,
            ["project.json"] => details = true,
            _ => other += 1,
        }
    }
    let group = |m: &BTreeMap<&str, usize>, one: &str, many: &str, where_: &str| -> Vec<String> {
        if m.len() > 3 {
            return vec![format!("{} in {} {where_}", plural(m.values().sum(), one, many), m.len())];
        }
        m.iter().map(|(k, n)| format!("{} of {k}", plural(*n, one, many))).collect()
    };
    let mut out = group(&objects, "object", "objects", "packages");
    out.extend(group(&rows, "row", "rows", "tables"));
    for (n, one, many) in [(sounds, "sound", "sounds"), (whole, "whole file", "whole files"), (shipped, "shipped file", "shipped files")] {
        if n > 0 {
            out.push(plural(n, one, many));
        }
    }
    if details {
        out.push("mod details".into());
    }
    if other > 0 {
        out.push(plural(other, "other file", "other files"));
    }
    out.join(", ")
}

/// Copy what the mod page points at outside the project into its `assets/`:
/// the others do not have this computer's files. The details to use, when
/// any was copied.
fn bring_in(dir: &Path, cooker: &J) -> Result<Option<J>, String> {
    fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
        if !from.is_dir() {
            return std::fs::copy(from, to).map(|_| ());
        }
        std::fs::create_dir_all(to)?;
        for e in std::fs::read_dir(from)? {
            let e = e?;
            // A link could lead back up.
            if !e.file_type()?.is_symlink() {
                copy(&e.path(), &to.join(e.file_name()))?;
            }
        }
        Ok(())
    }
    let assets = dir.join("assets");
    let bring = |src: &str| -> Result<Option<String>, String> {
        let from = Path::new(src);
        if src.is_empty() || !from.is_absolute() || from.starts_with(dir) || !from.exists() {
            return Ok(None);
        }
        if dir.starts_with(from) {
            return Err(format!("{src} contains the mod's own folder, so it cannot be shared with it: take it off the mod page's files"));
        }
        let (stem, ext) = (from.file_stem().unwrap_or_default().to_string_lossy().to_string(), from.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default());
        let to = (1..).map(|n| assets.join(if n == 1 { format!("{stem}{ext}") } else { format!("{stem}-{n}{ext}") })).find(|t| !t.exists()).expect("endless");
        std::fs::create_dir_all(&assets).and_then(|_| copy(from, &to)).map_err(|e| format!("{src} could not be copied into the mod: {e}"))?;
        Ok(Some(to.to_string_lossy().to_string()))
    };
    let (mut c, mut any) = (cooker.clone(), false);
    if let Some(to) = bring(cooker["icon"].as_str().unwrap_or_default())? {
        c["icon"] = json!(to);
        any = true;
    }
    for x in c["extras"].as_array_mut().into_iter().flatten() {
        if let Some(to) = bring(x["src"].as_str().unwrap_or_default())? {
            x["src"] = json!(to);
            any = true;
        }
    }
    Ok(any.then_some(c))
}

impl Studio {
    pub(super) fn in_repository(&self) -> bool {
        self.shared.repo.is_some()
    }

    /// Whether the mod can still be put somewhere others get it from.
    pub(super) fn can_share(&self) -> bool {
        self.project.is_some() && (self.shared.repo.is_none() || self.shared.status.as_ref().is_some_and(|s| !s.remote))
    }

    pub(super) fn trusted(&self) -> bool {
        self.shared.repo.as_ref().is_some_and(|r| self.prefs.git_trusted.iter().any(|t| Path::new(t) == r))
    }

    fn trust(&mut self, repo: &Path) {
        let r = repo.to_string_lossy().to_string();
        if !self.prefs.git_trusted.contains(&r) {
            self.prefs.git_trusted.push(r);
            self.prefs.save();
        }
    }

    /// Run `then` in a repository the person lets git run in.
    pub(super) fn with_trust(&mut self, window: &mut Window, cx: &mut Context<Self>, then: impl Fn(&mut Studio, &mut Window, &mut Context<Studio>) + 'static) {
        let Some(repo) = self.shared.repo.clone().filter(|_| !self.trusted()) else { return then(self, window, cx) };
        let me = cx.entity().downgrade();
        dialogs::confirm(
            window,
            cx,
            "Use git in this folder?",
            format!("{} was not shared or downloaded by the Studio. A repository's own settings can start programs on your computer: go on only if you made it, or trust whoever gave you the folder.", repo.display()),
            "Use git here",
            false,
            move |window, cx| {
                window.close_dialog(cx);
                let _ = me.update(cx, |this, cx| {
                    this.trust(&repo);
                    then(this, window, cx);
                });
            },
        );
    }

    /// Whether it is time to look for the others' changes again.
    pub(super) fn git_due(&self) -> bool {
        let s = &self.shared;
        s.active && s.busy.is_none() && !s.reading && !s.merging && s.status.as_ref().is_some_and(|g| g.remote) && s.fetched.is_none_or(|t| t.elapsed() > LOOK)
    }

    /// Read the repository's state, after getting the others' commits when
    /// that was a while ago (`fetch`). Quiet: being offline is no error here.
    pub(super) fn read_git(&mut self, fetch: bool, cx: &mut Context<Self>) {
        self.shared.repo = self.project.as_ref().filter(|p| p.is_folder()).and_then(|p| git::repository_of(&p.dir()));
        if self.shared.reading || self.shared.busy.is_some() || !self.trusted() {
            return;
        }
        self.shared.stop_reading = Arc::new(AtomicBool::new(false));
        let Ok(g) = self.shared.git().map(|g| g.with_cancel(self.shared.stop_reading.clone())) else { return };
        let fetch = fetch && self.shared.fetched.is_none_or(|t| t.elapsed() > LOOK);
        if fetch {
            self.shared.fetched = Some(Instant::now());
        }
        self.shared.reading = true;
        let dir = self.shared.dir.clone();
        cx.spawn(async move |this, cx| {
            let r = background(cx, move || {
                let first = g.status().ok()?;
                let status = if fetch && first.remote && g.fetch().is_ok() { g.status().ok()? } else { first };
                Some((status, g.identity().map(|i| i.0)))
            })
            .await;
            let _ = this.update(cx, |this, cx| {
                if this.shared.dir != dir {
                    return;
                }
                this.shared.reading = false;
                if let Some((status, who)) = r {
                    (this.shared.status, this.shared.who) = (Some(status), who);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Take the repository for a longer job, shown with a way to cancel it.
    pub(super) fn begin(&mut self, what: &str, cx: &mut Context<Self>) -> bool {
        if self.shared.busy.is_some() {
            self.toast(Tone::Info, "Wait for what git is doing to finish first", cx);
            return false;
        }
        self.shared.busy = Some(what.to_string().into());
        self.shared.cancel = Arc::new(AtomicBool::new(false));
        self.shared.stop_reading.store(true, Ordering::SeqCst);
        cx.notify();
        true
    }

    fn doing(this: &WeakEntity<Studio>, cx: &mut AsyncApp, what: &str) {
        let what = what.to_string();
        let _ = this.update(cx, |this, cx| {
            this.shared.busy = Some(what.into());
            cx.notify();
        });
    }

    pub(super) fn end(&mut self, cx: &mut Context<Self>) {
        self.shared.busy = None;
        self.read_git(false, cx);
        cx.notify();
    }

    // ----- sync ------------------------------------------------------------------------------

    /// Everything into the project's files, and what others changed there out
    /// of them. `false`: there are questions first.
    pub(super) async fn write_all(this: &WeakEntity<Studio>, cx: &mut AsyncApp) -> Result<bool, String> {
        let gone = || "the mod was closed".to_string();
        let (dir, cooker) = this.update(cx, |this, _| this.project.as_ref().map(|p| (p.dir(), p.cooker.clone()))).map_err(|_| gone())?.ok_or_else(gone)?;
        if let Some(c) = background(cx, move || bring_in(&dir, &cooker)).await? {
            let _ = this.update(cx, |this, _| {
                if let Some(p) = &mut this.project {
                    p.cooker = c;
                }
                this.cooker = None;
                this.note_outside();
            });
        }
        let save = this.update(cx, |this, cx| this.keep(cx)).map_err(|_| gone())?.ok_or_else(gone)?;
        let r = save.await?;
        let asked = r.json["conflicts"].as_array().is_some_and(|c| !c.is_empty());
        let _ = this.update(cx, |this, cx| {
            this.folder_saved(&r, cx);
            if asked {
                this.shared.ask = true;
            }
        });
        Ok(!asked)
    }

    /// Put together what both sides changed. `false`: some of it is asked.
    async fn resolve(this: &WeakEntity<Studio>, cx: &mut AsyncApp, g: &Git, conflicts: Vec<git::Conflict>, take: &J) -> Result<bool, String> {
        let gone = || "the mod was closed".to_string();
        let (dir, temp) = this.update(cx, |this, _| (this.shared.dir.clone(), super::state_file("git"))).map_err(|_| gone())?;
        let temp = temp.ok_or("no settings folder")?.join(format!("merge-{}", std::process::id()));
        let r = Self::resolve_in(this, cx, g, conflicts, take, &dir, &temp).await;
        // Only the copies made here are in it.
        let _ = background(cx, move || std::fs::remove_dir_all(temp)).await;
        r
    }

    async fn resolve_in(this: &WeakEntity<Studio>, cx: &mut AsyncApp, g: &Git, conflicts: Vec<git::Conflict>, take: &J, dir: &Path, temp: &Path) -> Result<bool, String> {
        let (t, list) = (temp.to_path_buf(), conflicts);
        let files = on(cx, g, move |g| {
            let io = |e: std::io::Error| git::Error::Failed(format!("{}: {e}", t.display()));
            std::fs::create_dir_all(&t).map_err(io)?;
            let mut files = Vec::new();
            for (n, c) in list.iter().enumerate() {
                let mut f = json!({ "path": c.path, "out": t.join(format!("{n}.out")).to_string_lossy() });
                for (side, id) in [("base", &c.base), ("mine", &c.mine), ("theirs", &c.theirs)] {
                    if let Some(id) = id {
                        let to = t.join(format!("{n}.{side}"));
                        std::fs::write(&to, g.version(&c.path, id)?).map_err(io)?;
                        f[side] = json!(to.to_string_lossy());
                    }
                }
                files.push(f);
            }
            Ok(files)
        })
        .await?;
        let merge = this.update(cx, |this, _| this.backend.call("project.merge", json!({ "files": files, "take": take }))).map_err(|_| "the window was closed".to_string())?;
        let reply = merge.await?;
        let pictures = super::project_folder::sides_pictures(&reply, "files");
        let merged = reply.json["files"].as_array().cloned().unwrap_or_default();
        let dir = dir.to_path_buf();
        let asked = on(cx, g, move |g| {
            let mut asked = Vec::new();
            for (mut m, f) in merged.into_iter().zip(&files) {
                let path = f["path"].as_str().unwrap_or_default();
                if m["done"] != true {
                    if let Some(w) = g.who_else(path) {
                        m["who"] = json!(w);
                    }
                    asked.push(m);
                    continue;
                }
                let to = path.split('/').fold(dir.clone(), |d, p| d.join(p));
                let io = |e: std::io::Error| git::Error::Failed(format!("{}: {e}", to.display()));
                if m["deleted"] == true {
                    match std::fs::remove_file(&to) {
                        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(io(e)),
                        _ => {}
                    }
                } else {
                    let bytes = std::fs::read(f["out"].as_str().unwrap_or_default()).map_err(io)?;
                    if let Some(d) = to.parent() {
                        std::fs::create_dir_all(d).map_err(io)?;
                    }
                    std::fs::write(&to, bytes).map_err(io)?;
                }
                g.resolved(path)?;
            }
            Ok(asked)
        })
        .await?;
        if asked.is_empty() {
            on(cx, g, |g| g.finish_merge()).await?;
            return Ok(true);
        }
        let _ = this.update(cx, |this, cx| {
            this.shared.ask_about(asked, pictures);
            (this.shared.merging, this.shared.ask) = (true, true);
            cx.notify();
        });
        Ok(false)
    }

    async fn sync(this: &WeakEntity<Studio>, cx: &mut AsyncApp, g: &Git, message: Option<String>, push: bool, take: J) -> Result<End, String> {
        // A quiet fetch still running would hold git's locks.
        while this.update(cx, |this, _| this.shared.reading).unwrap_or(false) {
            cx.background_executor().timer(Duration::from_millis(20)).await;
        }
        if !Self::write_all(this, cx).await? {
            return Ok(End::Asked);
        }
        if let Some((name, email)) = this.update(cx, |this, _| this.shared.identity.take()).ok().flatten() {
            on(cx, g, move |g| g.set_identity(&name, &email)).await?;
        }
        let (mut sent, mut got, mut any) = (0, 0, false);
        for _ in 0..TRIES {
            let mut s = on(cx, g, Git::status).await?;
            match &s.going {
                Going::Other(what) => return Err(format!("A {what} is going on in this repository. Finish or cancel it with your git app first.")),
                Going::Merge => {
                    let conflicts = on(cx, g, Git::conflicts).await?;
                    if conflicts.iter().any(|c| c.outside) {
                        return Err("A merge is going on, and files outside the mod need an answer too. Finish it with your git app first.".into());
                    }
                    Self::doing(this, cx, "Combining the changes…");
                    if !Self::resolve(this, cx, g, conflicts, &take).await? {
                        return Ok(End::Asked);
                    }
                    if !Self::write_all(this, cx).await? {
                        return Ok(End::Asked);
                    }
                    s = on(cx, g, Git::status).await?;
                }
                Going::Nothing => {}
            }
            if s.branch.is_none() {
                return Err("This repository is not on a branch. Switch to one with your git app first.".into());
            }
            let damaged = this.update(cx, |this, _| this.shared.damaged.clone()).unwrap_or_default();
            if let Some(f) = s.changed.iter().find(|f| damaged.contains(f)) {
                return Err(format!("{f} is damaged. Get its last good version back with your git app (discard its changes) first."));
            }
            if !s.changed.is_empty() {
                Self::doing(this, cx, "Committing…");
                let text = message.clone().filter(|m| !m.trim().is_empty()).unwrap_or_else(|| format!("Change {}", describe(&s.changed)));
                any |= on(cx, g, move |g| g.commit(&text)).await?;
            }
            if !push || !s.remote {
                return Ok(End::Committed { any, remote: s.remote });
            }
            Self::doing(this, cx, "Getting the others' changes…");
            on(cx, g, Git::fetch).await?;
            s = on(cx, g, Git::status).await?;
            if s.behind > 0 {
                got += s.behind;
                Self::doing(this, cx, "Combining the changes…");
                let conflicts = on(cx, g, Git::merge).await?;
                if conflicts.iter().any(|c| c.outside) {
                    let files: Vec<String> = conflicts.iter().filter(|c| c.outside).take(3).map(|c| c.path.clone()).collect();
                    on(cx, g, Git::abort_merge).await?;
                    return Err(format!("You and somebody else changed the same files outside the mod ({}). Merge with your git app, then sync again. Nothing was changed.", files.join(", ")));
                }
                if !conflicts.is_empty() && !Self::resolve(this, cx, g, conflicts, &J::Null).await? {
                    return Ok(End::Asked);
                }
                if !Self::write_all(this, cx).await? {
                    return Ok(End::Asked);
                }
                s = on(cx, g, Git::status).await?;
            }
            if s.upstream.is_some() && s.ahead == 0 {
                return Ok(End::Synced { sent, got });
            }
            Self::doing(this, cx, "Sending your changes…");
            sent = s.ahead.max(1);
            let g2 = g.clone();
            match background(cx, move || g2.push()).await {
                Ok(()) => return Ok(End::Synced { sent, got }),
                Err(git::Error::Behind) => continue,
                Err(e) => return Err(e.to_string()),
            }
        }
        Err(git::Error::Behind.to_string())
    }

    /// `message`: for the commit, else one made from what changed. `push`:
    /// get and send too. `take`: answers to the questions of the merge.
    pub(super) fn start_sync(&mut self, message: Option<String>, push: bool, take: J, window: &mut Window, cx: &mut Context<Self>) {
        if !self.in_repository() {
            self.toast(Tone::Info, "Share the mod with others first", cx);
            return;
        }
        self.with_trust(window, cx, move |this, window, cx| {
            if !this.begin(if push { "Syncing…" } else { "Committing…" }, cx) {
                return;
            }
            let g = match this.shared.git() {
                Ok(g) => g,
                Err(e) => {
                    this.toast(Tone::Error, e, cx);
                    return this.end(cx);
                }
            };
            this.shared.merging = false;
            let (message, take) = (message.clone(), take.clone());
            cx.spawn_in(window, async move |this, cx| {
                let r = Self::sync(&this, cx, &g, message, push, take).await;
                let _ = this.update(cx, |this, cx| {
                    match r {
                        Ok(End::Asked) => {}
                        Ok(End::Committed { any: false, .. }) => this.toast(Tone::Info, "Nothing new to commit", cx),
                        Ok(End::Committed { remote: false, .. }) => this.toast(Tone::Success, "Committed on this computer. Share the mod to send it to others.", cx),
                        Ok(End::Committed { .. }) => this.toast(Tone::Success, "Committed on this computer. Sync to send it.", cx),
                        Ok(End::Synced { sent: 0, got: 0 }) => this.toast(Tone::Success, "Everybody has the same version", cx),
                        Ok(End::Synced { sent, got }) => {
                            let what: Vec<String> = [(sent, "sent"), (got, "got")].iter().filter(|(n, _)| *n > 0).map(|(n, w)| format!("{w} {}", plural(*n, "version", "versions"))).collect();
                            this.toast(Tone::Success, format!("Synced: {}", what.join(", ")), cx);
                        }
                        Err(e) => this.toast(Tone::Error, format!("Not synced: {e}"), cx),
                    }
                    this.shared.fetched = Some(Instant::now());
                    this.end(cx);
                });
            })
            .detach();
        });
    }

    /// Call the merge off: the repository and the mod as before the sync.
    pub(super) fn stop_merge(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if !self.begin("Stopping…", cx) {
            return;
        }
        let Ok(g) = self.shared.git() else { return self.end(cx) };
        cx.spawn(async move |this, cx| {
            let r = on(cx, &g, Git::abort_merge).await;
            let _ = this.update(cx, |this, cx| {
                match &r {
                    Ok(()) => {
                        this.shared.conflicts.clear();
                        this.shared.merging = false;
                        this.toast(Tone::Info, "The sync was stopped. Your changes are committed on this computer; sync again when you like.", cx);
                    }
                    Err(e) => this.toast(Tone::Error, format!("The sync could not be stopped: {e}"), cx),
                }
                this.end(cx);
                if r.is_ok() {
                    this.save_project(cx);
                }
            });
        })
        .detach();
    }

    /// Ask what to write on the commit, when there is something to commit.
    pub(super) fn sync_dialog(&mut self, push: bool, window: &mut Window, cx: &mut Context<Self>) {
        // An unfinished merge goes on; its questions come up again.
        if self.shared.merging && !self.shared.conflicts.is_empty() {
            return self.visit(Place::Share(ShareTab::Questions), window, cx);
        }
        self.with_trust(window, cx, move |this, window, cx| {
            if !this.begin("Looking at your changes…", cx) {
                return;
            }
            let g = this.shared.git();
            cx.spawn_in(window, async move |this, cx| {
                let r = match g {
                    Err(e) => Err(e),
                    Ok(g) => match Self::write_all(&this, cx).await {
                        Err(e) => Err(e),
                        Ok(false) => Ok(None),
                        Ok(true) => on(cx, &g, |g| Ok((g.status()?, g.identity()))).await.map(Some),
                    },
                };
                let _ = this.update_in(cx, |this, window, cx| {
                    this.end(cx);
                    match r {
                        Err(e) => this.toast(Tone::Error, format!("Not synced: {e}"), cx),
                        Ok(None) => {}
                        Ok(Some((s, _))) if s.changed.is_empty() || s.going != Going::Nothing => this.start_sync(None, push, J::Null, window, cx),
                        Ok(Some((s, who))) => this.message_dialog(push, &s.changed, who.is_none(), window, cx),
                    }
                });
            })
            .detach();
        });
    }

    fn message_dialog(&mut self, push: bool, changed: &[String], nameless: bool, window: &mut Window, cx: &mut Context<Self>) {
        let what = describe(changed);
        let message = dialogs::new_input(window, cx, &format!("Change {what}"), "what you changed");
        let author = self.project.as_ref().map(|p| p.author.clone()).unwrap_or_default();
        let who = nameless.then(|| (dialogs::new_input(window, cx, &author, "the name others see"), dialogs::new_input(window, cx, "", "you@example.com")));
        let focus = dialogs::focus_once(&message);
        let me = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, window, cx| {
            focus(window, cx);
            let theme = cx.theme().clone();
            let text = |e: &gpui::Entity<gpui_component::input::InputState>, cx: &gpui::App| e.read(cx).value().trim().to_string();
            let named = who.as_ref().is_none_or(|(n, e)| !text(n, cx).is_empty() && text(e, cx).contains('@'));
            let ok = named && !text(&message, cx).is_empty();
            let (me, message2, who2) = (me.clone(), message.clone(), who.clone());
            dialog
                .title(if push { "Sync the mod" } else { "Commit on this computer" })
                .w(px(560.0))
                .child(
                    v_flex()
                        .gap_2()
                        .child(div().text_sm().text_color(theme.muted_foreground).whitespace_normal().child(if push { format!("You changed {what}. The others get it, and you get theirs.") } else { format!("You changed {what}. It is kept as a version of the mod; nobody gets it until you sync.") }))
                        .child(dialogs::field("What did you change?", &message, cx))
                        .children(who.as_ref().map(|(n, e)| {
                            v_flex()
                                .gap_2()
                                .child(h_flex().gap_2().child(div().flex_1().child(dialogs::field("Your name", n, cx))).child(div().flex_1().child(dialogs::field("Your email", e, cx))))
                                .child(super::ui::hint("Git writes both on every version, for everybody who can see the repository. GitHub has a private address for this in its email settings.", &theme))
                        })),
                )
                .footer(dialogs::footer(if push { "Sync" } else { "Commit" }, false, ok, move |window, cx| {
                    let m = text(&message2, cx);
                    let id = who2.as_ref().map(|(n, e)| (text(n, cx), text(e, cx)));
                    window.close_dialog(cx);
                    let _ = me.update(cx, |this, cx| {
                        this.shared.identity = id;
                        this.start_sync(Some(m), push, J::Null, window, cx);
                    });
                }))
        });
    }

    // ----- share and get ---------------------------------------------------------------------

    pub(super) fn share_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.project.clone() else { return };
        if !p.is_folder() {
            // One file cannot be combined with somebody else's.
            return self.convert_dialog(window, cx);
        }
        if !git::installed() {
            return self.no_git(window, cx);
        }
        self.with_trust(window, cx, move |this, window, cx| {
            let g = this.shared.git();
            cx.spawn_in(window, async move |this, cx| {
                let who = match g {
                    Ok(g) => background(cx, move || g.identity()).await,
                    Err(_) => None,
                };
                let _ = this.update_in(cx, |this, window, cx| this.address_dialog(who.is_none(), window, cx));
            })
            .detach();
        });
    }

    fn no_git(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        dialogs::confirm(window, cx, "Git is not installed", "Working on a mod with others needs git, a free program. Install it with its default choices, then try again: it also brings the window that signs you in to GitHub.", "Get git…", false, |window, cx| {
            window.close_dialog(cx);
            cx.open_url("https://git-scm.com/downloads");
        });
    }

    fn address_dialog(&mut self, nameless: bool, window: &mut Window, cx: &mut Context<Self>) {
        let address = dialogs::new_input(window, cx, "", "https://github.com/you/your-mod");
        let author = self.project.as_ref().map(|p| p.author.clone()).unwrap_or_default();
        let who = nameless.then(|| (dialogs::new_input(window, cx, &author, "the name others see"), dialogs::new_input(window, cx, "", "you@example.com")));
        let focus = dialogs::focus_once(&address);
        let me = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, window, cx| {
            focus(window, cx);
            let theme = cx.theme().clone();
            let text = |e: &gpui::Entity<gpui_component::input::InputState>, cx: &gpui::App| e.read(cx).value().trim().to_string();
            let named = who.as_ref().is_none_or(|(n, e)| !text(n, cx).is_empty() && text(e, cx).contains('@'));
            let typed = text(&address, cx);
            let bad = git::check_address(&typed).err();
            let (me, address2, who2) = (me.clone(), address.clone(), who.clone());
            dialog
                .title("Share the mod with others")
                .w(px(600.0))
                .child(
                    v_flex()
                        .gap_2()
                        .child(div().text_sm().whitespace_normal().child("1. Make a new empty repository (no readme) on GitHub, GitLab or your own server. Make it private: edited files contain the game's own content."))
                        .child(h_flex().child(Button::new("new-repository").small().icon(Icon::new(IconName::ExternalLink)).label("New GitHub repository…").on_click(|_, _, cx| cx.open_url("https://github.com/new?visibility=private"))))
                        .child(div().text_sm().whitespace_normal().child("2. Paste its address. Invite the others there; they choose \"Open a mod from git\" in their Studio."))
                        .child(dialogs::field("Address", &address, cx))
                        .when_some(bad.clone().filter(|_| !typed.is_empty()), |d, e| d.child(div().text_xs().text_color(theme.danger).child(e)))
                        .children(who.as_ref().map(|(n, e)| {
                            v_flex()
                                .gap_2()
                                .child(h_flex().gap_2().child(div().flex_1().child(dialogs::field("Your name", n, cx))).child(div().flex_1().child(dialogs::field("Your email", e, cx))))
                                .child(super::ui::hint("Git writes both on every version, for everybody who can see the repository. GitHub has a private address for this in its email settings.", &theme))
                        })),
                )
                .footer(dialogs::footer("Share", false, named && bad.is_none(), move |window, cx| {
                    let a = text(&address2, cx);
                    let id = who2.as_ref().map(|(n, e)| (text(n, cx), text(e, cx)));
                    window.close_dialog(cx);
                    let _ = me.update(cx, |this, cx| this.share_project(a, id, window, cx));
                }))
        });
    }

    pub(super) fn share_project(&mut self, address: String, identity: Option<(String, String)>, _window: &mut Window, cx: &mut Context<Self>) {
        let address = match git::check_address(&address) {
            Ok(a) => a,
            Err(e) => return self.toast(Tone::Warning, e, cx),
        };
        let Some(p) = self.project.clone().filter(|p| p.is_folder()) else { return };
        if !self.begin("Sharing…", cx) {
            return;
        }
        let g = self.shared.git();
        cx.spawn(async move |this, cx| {
            let r: Result<bool, String> = async {
                let g = g?;
                if !Self::write_all(&this, cx).await? {
                    return Ok(false);
                }
                let first = format!("Start {}", p.name);
                on(cx, &g, move |g| {
                    g.init()?;
                    if let Some((name, email)) = identity {
                        g.set_identity(&name, &email)?;
                    }
                    g.commit(&first)?;
                    g.share(&address)
                })
                .await?;
                Ok(true)
            }
            .await;
            let _ = this.update(cx, |this, cx| {
                // Made here, or allowed before the dialog.
                if let Some(repo) = git::repository_of(&p.dir()) {
                    this.trust(&repo);
                }
                match r {
                    Ok(true) => this.toast(Tone::Success, format!("{} is shared. The others open it with \"Open a mod from git\"; Sync sends your next changes.", p.name), cx),
                    Ok(false) => {}
                    Err(e) => this.toast(Tone::Error, format!("Not shared: {e}"), cx),
                }
                this.end(cx);
            });
        })
        .detach();
    }

    pub(super) fn clone_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !git::installed() {
            return self.no_git(window, cx);
        }
        let base = Some(self.prefs.clone_folder.clone()).filter(|f| Path::new(f).is_dir()).unwrap_or_else(|| super::project::documents().join("Tempest Mods").to_string_lossy().to_string());
        let address = dialogs::new_input(window, cx, "", "https://github.com/somebody/their-mod");
        let location = dialogs::new_input(window, cx, &base, "folder the mod's folder goes in");
        let focus = dialogs::focus_once(&address);
        let me = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, window, cx| {
            focus(window, cx);
            let theme = cx.theme().clone();
            let text = |e: &gpui::Entity<gpui_component::input::InputState>, cx: &gpui::App| e.read(cx).value().trim().to_string();
            let typed = text(&address, cx);
            let to = Path::new(&text(&location, cx)).join(git::name_of(&typed));
            let taken = std::fs::read_dir(&to).is_ok_and(|mut d| d.next().is_some());
            let bad = git::check_address(&typed).err().or_else(|| taken.then(|| format!("{} is there already: choose another folder, or open the mod in it", to.display()))).or_else(|| (!to.is_absolute()).then(|| "Choose a folder".to_string()));
            let (me, address2, picked) = (me.clone(), address.clone(), location.clone());
            dialog
                .title("Open a mod from git")
                .w(px(600.0))
                .child(
                    v_flex()
                        .gap_2()
                        .child(dialogs::field("Address", &address, cx))
                        .child(
                            v_flex().gap_1().child(div().text_xs().text_color(theme.muted_foreground).child("Location")).child(
                                h_flex().gap_2().child(div().flex_1().min_w_0().child(Input::new(&location).small())).child(Button::new("clone-browse").small().label("Browse…").on_click(move |_, window, cx| {
                                    let pick = cx.prompt_for_paths(gpui::PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Where the mod's folder goes".into()) });
                                    let (picked, handle) = (picked.clone(), window.window_handle());
                                    cx.spawn(async move |cx| {
                                        if let Some(d) = pick.await.ok().and_then(|r| r.ok()).flatten().and_then(|mut p| p.pop()) {
                                            let _ = cx.update_window(handle, |_, window, cx| picked.update(cx, |s, cx| s.set_value(d.to_string_lossy().to_string(), window, cx)));
                                        }
                                    })
                                    .detach();
                                })),
                            ),
                        )
                        .when_some(bad.clone().filter(|_| !typed.is_empty()), |d, e| d.child(div().text_xs().text_color(theme.danger).child(e)))
                        .child(super::ui::hint(format!("Goes to {}. A mod can contain code (scripts and DLLs): get mods only from people you trust.", to.display()), &theme)),
                )
                .footer(dialogs::footer("Get the mod", false, bad.is_none(), move |window, cx| {
                    let (a, to) = (text(&address2, cx), to.to_string_lossy().to_string());
                    window.close_dialog(cx);
                    let _ = me.update(cx, |this, cx| this.clone_project(a, to, window, cx));
                }))
        });
    }

    pub(super) fn clone_project(&mut self, address: String, dir: String, _window: &mut Window, cx: &mut Context<Self>) {
        let address = match git::check_address(&address) {
            Ok(a) => a,
            Err(e) => return self.toast(Tone::Warning, e, cx),
        };
        if !self.begin("Getting the mod…", cx) {
            return;
        }
        let dir = PathBuf::from(dir);
        let base = dir.parent().map(Path::to_path_buf).unwrap_or_default();
        let g = super::state_file("git").ok_or("no settings folder".to_string()).map(|scratch| Git::new(&base, &scratch).with_cancel(self.shared.cancel.clone()));
        cx.spawn(async move |this, cx| {
            let r: Result<Vec<PathBuf>, String> = async {
                let g = g?;
                let to = dir.clone();
                on(cx, &g, move |g| {
                    std::fs::create_dir_all(&base).map_err(|e| git::Error::Failed(format!("{}: {e}", base.display())))?;
                    g.download(&address, &to)?;
                    Ok(git::find_project(&to))
                })
                .await
            }
            .await;
            let _ = this.update(cx, |this, cx| {
                this.shared.busy = None;
                match r {
                    Ok(found) => {
                        this.trust(&dir);
                        this.prefs.clone_folder = dir.parent().map(|d| d.to_string_lossy().to_string()).unwrap_or_default();
                        this.prefs.save();
                        match found.as_slice() {
                            [one] => this.open_project(one.to_string_lossy().to_string(), cx),
                            [] => this.toast(Tone::Warning, format!("There is no Studio mod folder in it (it is in {}). A mod that is one .twrk file has to be converted by its owner first.", dir.display()), cx),
                            many => this.toast(Tone::Info, format!("There are {} mods in {}: open the one you want with \"Open a mod\"", many.len(), dir.display()), cx),
                        }
                    }
                    Err(e) => this.toast(Tone::Error, format!("The mod could not be downloaded: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ----- history ---------------------------------------------------------------------------

    /// The page with every version, in a repository git may run in.
    pub(super) fn show_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.with_trust(window, cx, |this, window, cx| {
            this.read_git(true, cx);
            this.visit(Place::Share(ShareTab::History), window, cx);
        });
    }

    // ----- on screen -------------------------------------------------------------------------

    /// The mod menu's part about others.
    pub(super) fn team_items(&self) -> Vec<(&'static str, Cmd)> {
        let mut out = Vec::new();
        if self.shared.needs_attention() {
            out.push(("What needs your attention", Cmd::ProjectQuestions));
        }
        if self.in_repository() {
            out.extend([("Sync…", Cmd::SyncProject), ("Commit on this computer only…", Cmd::CommitProject), ("History", Cmd::ProjectHistory)]);
        }
        if self.can_share() {
            out.push(("Share with others (git)…", Cmd::ShareProject));
        }
        if self.project.as_ref().is_some_and(|p| !p.is_folder()) {
            out.push(("Make it a folder of files…", Cmd::ConvertProject));
        }
        out
    }

    /// Under the header while git works, with or without a mod open.
    pub(super) fn render_busy(&mut self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let what = self.shared.busy.clone()?;
        let theme = cx.theme().clone();
        let stopping = self.shared.cancel.load(Ordering::SeqCst);
        Some(
            h_flex()
                .px_3()
                .py_1()
                .gap_3()
                .bg(theme.info.opacity(0.15))
                .border_b_1()
                .border_color(theme.border)
                .text_sm()
                .child(div().flex_1().min_w_0().child(what))
                .child(
                    div()
                        .relative()
                        .child(Button::new("git-cancel").xsmall().label("Cancel").disabled(stopping).on_click(cx.listener(|this, _, _, cx| {
                            this.shared.cancel.store(true, Ordering::SeqCst);
                            cx.notify();
                        })))
                        .child(crate::driver::probe("git-cancel")),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_in_words() {
        let f = |l: &[&str]| describe(&l.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(f(&["edits/objects/TL_Cassie/a.tdelta", "edits/objects/TL_Cassie/b.tdelta", "edits/tables/assembly/DATA_SET_ITEMS/1.json"]), "2 objects of TL_Cassie, 1 row of ITEMS");
        assert_eq!(f(&["project.json", "mod-files/scripts/a.lua", "README.txt"]), "1 shipped file, mod details, 1 other file");
        assert_eq!(f(&["edits/objects/a/1.tdelta", "edits/objects/b/1.tdelta", "edits/objects/c/1.tdelta", "edits/objects/d/1.tdelta"]), "4 objects in 4 packages");
    }

    #[test]
    fn files_from_elsewhere_come_along() {
        let root = std::env::temp_dir().join(format!("tempest-bring-{}", std::process::id()));
        let (dir, out) = (root.join("mod"), root.join("elsewhere"));
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        std::fs::create_dir_all(out.join("pack/sub")).unwrap();
        std::fs::write(out.join("icon.png"), "i").unwrap();
        std::fs::write(out.join("pack/sub/x"), "x").unwrap();
        std::fs::write(dir.join("assets/icon.png"), "other").unwrap();
        let s = |p: PathBuf| p.to_string_lossy().to_string();
        let c = json!({ "icon": s(out.join("icon.png")), "extras": [{ "src": s(out.join("pack")), "dest": "d" }, { "src": s(dir.join("assets/icon.png")), "dest": "e" }] });
        let r = bring_in(&dir, &c).unwrap().unwrap();
        assert_eq!(r, json!({ "icon": s(dir.join("assets").join("icon-2.png")), "extras": [{ "src": s(dir.join("assets").join("pack")), "dest": "d" }, { "src": s(dir.join("assets/icon.png")), "dest": "e" }] }));
        assert_eq!(std::fs::read_to_string(dir.join("assets/pack/sub/x")).unwrap(), "x");
        assert_eq!(bring_in(&dir, &r).unwrap(), None);
        assert!(bring_in(&dir, &json!({ "extras": [{ "src": s(root.clone()), "dest": "d" }] })).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }
}
