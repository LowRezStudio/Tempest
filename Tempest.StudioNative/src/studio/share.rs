//! Share (`View::Share`): the mod and the others who work on it. The way there
//! for a mod only you have; then what changed since the last version, the
//! history with what each version changed, and what two people both changed,
//! to choose from (`versions.rs`, `project_git.rs`, `project_folder.rs`).

use gpui::{div, prelude::*, px, AnyElement, Context, Div, Hsla, SharedString};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{h_flex, v_flex, ActiveTheme, Disableable, Icon, Sizable, Theme};
use gpui_kit_assets::IconName;

use serde_json::Value as J;

use super::project_git::{describe, plural};
use super::thing::{field_words, number_text};
use super::versions::{title as title_of, DiffFile, ShareTab};
use super::{ui, Cmd, Place, Studio};
use crate::git::{Commit, Going};

fn card(theme: &Theme) -> Div {
    v_flex().gap_3().p_4().rounded_lg().border_1().border_color(theme.border).bg(theme.sidebar)
}

/// One line of what a sync would do.
fn fact(icon: IconName, title: String, detail: String, theme: &Theme) -> Div {
    h_flex()
        .items_start()
        .gap_3()
        .child(div().flex_none().pt_1().child(Icon::new(icon).small().text_color(theme.muted_foreground)))
        .child(v_flex().flex_1().min_w_0().child(div().text_sm().child(title)).when(!detail.is_empty(), |d| d.child(ui::hint(detail, theme))))
}

/// Fields of one change shown before "Show all".
const SHOWN: usize = 12;
/// A picture's box in a comparison.
const PICTURE: f32 = 220.0;

/// `DATA_SET_BOT_DEVICES[3].DEVICE_ID` → `Bot devices 4, Device id`.
fn place_words(at: &str) -> String {
    at.split('.')
        .map(|p| {
            let (name, n) = p.split_once('[').map_or((p, None), |(a, b)| (a, b.trim_end_matches(']').parse::<usize>().ok()));
            let words = if name.contains('_') || name.chars().all(|c| !c.is_lowercase()) { field_words(name.trim_start_matches("DATA_SET_")) } else { ui::capital(name) };
            n.map_or(words.clone(), |n| format!("{words} {}", n + 1).trim().to_string())
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// A question's place (`/row/DATA_SET_EFFECTS/0/VALUE`) the way a comparison
/// writes it (`DATA_SET_EFFECTS[0].VALUE`).
fn place_of(at: &str) -> String {
    let mut o = String::new();
    for p in at.trim_start_matches("/row/").trim_start_matches('/').split('/') {
        if !o.is_empty() && p.parse::<usize>().is_ok() {
            o += &format!("[{p}]");
        } else {
            o += if o.is_empty() { "" } else { "." };
            o += p;
        }
    }
    o
}

/// A file's name, and where it is when that says more.
fn file_names(path: &str) -> (String, String) {
    path.rsplit_once('/').map_or((path.to_string(), String::new()), |(_, n)| (n.to_string(), path.to_string()))
}

/// A changed thing by the name people know it by, and what it is.
fn names(info: &J, path: &str) -> (String, String) {
    let s = |v: &J| v.as_str().unwrap_or_default().to_string();
    let (name, detail, file) = (s(&info["name"]), s(&info["detail"]), s(&info["file"]));
    let join = |parts: &[&str]| parts.iter().filter(|p| !p.is_empty()).copied().collect::<Vec<_>>().join(" · ");
    match info["kind"].as_str() {
        Some("row") => {
            // `DEVICES 7204` without the prefix every table has.
            let (table, key) = match info["open"]["table"].as_str() {
                Some(t) => (t.to_string(), s(&info["open"]["key"])),
                None => name.rsplit_once(' ').map(|(t, k)| (format!("DATA_SET_{t}"), k.to_string())).unwrap_or((name.clone(), String::new())),
            };
            let of = super::assembly::friendly_table(&table).map(str::to_string).unwrap_or_else(|| field_words(table.trim_start_matches("DATA_SET_")));
            let id = format!("{of} {key}").trim().to_string();
            if detail.is_empty() { (id, file) } else { (detail, join(&[&id, &file])) }
        }
        Some("object") => (name.rsplit('.').next().unwrap_or(&name).to_string(), join(&[&detail, &file, &name])),
        Some("sound") => (format!("Sound {name}"), file),
        Some("file") => file_names(path),
        Some(_) => (name.clone(), if file == name { String::new() } else { file }),
        None => file_names(path),
    }
}

/// One value of a comparison on its tint.
fn value_box(v: &J, tint: Hsla, theme: &Theme) -> Div {
    let there = !v.is_null();
    let text = if there { number_text(v) } else { "nothing".into() };
    div()
        .flex_1()
        .min_w_0()
        .px_2()
        .py_0p5()
        .rounded_sm()
        .text_sm()
        .whitespace_normal()
        .overflow_hidden()
        .bg(tint.opacity(if there { 0.13 } else { 0.04 }))
        .text_color(if there { theme.foreground } else { theme.muted_foreground })
        .child(if text.is_empty() { "(empty)".to_string() } else { text })
}

fn picture_box(caption: &'static str, image: Option<std::sync::Arc<gpui::Image>>, theme: &Theme) -> Div {
    v_flex()
        .gap_1()
        .child(div().text_xs().text_color(theme.muted_foreground).child(caption))
        .child(div().size(px(PICTURE)).rounded_md().border_1().border_color(theme.border).bg(theme.secondary).flex().items_center().justify_center().overflow_hidden().child(match image {
            Some(i) => gpui::img(i).max_w_full().max_h_full().object_fit(gpui::ObjectFit::Contain).into_any_element(),
            None => div().text_xs().text_color(theme.muted_foreground).child("No picture").into_any_element(),
        }))
}

impl Studio {
    /// What the side menu writes beside Sync: `↑3 ↓1`.
    pub(super) fn sync_counts(&self) -> Option<String> {
        let s = self.shared.status.as_ref().filter(|_| self.in_repository())?;
        let up = s.changed.len() + s.ahead;
        let mut out = Vec::new();
        if up > 0 {
            out.push(format!("↑{up}"));
        }
        if s.behind > 0 {
            out.push(format!("↓{}", s.behind));
        }
        (!out.is_empty()).then(|| out.join(" "))
    }

    pub(super) fn render_share(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let run = |id: &'static str, icon: IconName, label: &'static str, cmd: Cmd, cx: &mut Context<Self>| {
            div().relative().child(Button::new(id).small().icon(Icon::new(icon)).label(label).on_click(cx.listener(move |this, _, window, cx| this.run(cmd, window, cx)))).child(crate::driver::probe(id))
        };
        let step = |n: &'static str, title: &'static str, body: &'static str| {
            h_flex()
                .items_start()
                .gap_3()
                .child(div().flex_none().size(px(20.0)).rounded_full().border_1().border_color(theme.border).flex().items_center().justify_center().text_xs().text_color(theme.muted_foreground).child(n))
                .child(v_flex().flex_1().min_w_0().child(div().text_sm().font_weight(gpui::FontWeight::MEDIUM).child(title)).child(ui::hint(body, &theme)))
        };
        let mut page = v_flex().w_full().max_w(px(760.0)).gap_4();
        let title;
        match &self.project {
            None => {
                title = "Share with others";
                page = page.child(
                    card(&theme)
                        .child(fact(IconName::Briefcase, "Name your mod first".into(), "A named mod has its own folder: that folder is what you share.".into(), &theme))
                        .child(h_flex().child(run("share-name", IconName::Briefcase, "Name this mod…", Cmd::NewProject, cx))),
                );
            }
            Some(p) if !p.is_folder() => {
                title = "Share with others";
                page = page.child(
                    card(&theme)
                        .child(fact(IconName::FolderOpen, "Make the mod a folder of files first".into(), "It is one .twrk file now. As a folder, with one file per change, two people can work on it at the same time.".into(), &theme))
                        .child(h_flex().child(run("share-convert", IconName::FolderOpen, "Make it a folder…", Cmd::ConvertProject, cx))),
                );
            }
            Some(_) if self.can_share() => {
                title = "Share with others";
                page = page.child(
                    card(&theme)
                        .child(step("1", "Make an empty private repository", "On GitHub, or anywhere else that hosts git. Private: the edited files contain the game's own content."))
                        .child(step("2", "Give its address to the Studio", "It puts the mod there. Your changes stay on this computer too."))
                        .child(step("3", "Invite the others", "They press Open a mod from git… with the same address. From then on, Sync sends and gets changes."))
                        .child(h_flex().child(run("share-start", IconName::Share2, "Share this mod…", Cmd::ShareProject, cx))),
                );
            }
            Some(_) => return self.render_versions(cx),
        }
        if self.shared.needs_attention() {
            return self.render_versions(cx);
        }
        page = page.child(
            card(&theme)
                .child(fact(IconName::Users, "Work on somebody else's mod".into(), "Give the address of their repository: the mod opens here, and Sync keeps you both up to date.".into(), &theme))
                .child(h_flex().child(run("share-clone", IconName::GitBranch, "Open a mod from git…", Cmd::CloneProject, cx))),
        );
        div().id("share").size_full().overflow_y_scroll().child(ui::page().pb_8().child(ui::page_title(title, "Several people can work on one mod: each changes something else, and the Studio puts it together.", div(), &theme)).child(page)).into_any_element()
    }

    /// A mod that is shared (or has questions): its page with tabs.
    fn render_versions(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let tab = match self.share_tab.clone() {
            ShareTab::Questions if !self.shared.needs_attention() => ShareTab::Changes,
            t => t,
        };
        self.sync_versions(&tab, cx);
        let repo = self.in_repository();
        let allowed = repo && self.trusted();
        let (merging, busy) = (self.shared.merging, self.shared.busy.is_some());
        let half = self.shared.status.as_ref().is_some_and(|s| s.going == Going::Merge);
        let stop = if merging { Some("Choose what to keep first") } else if busy { Some("Wait for what git is doing to finish first") } else { None };
        let sync = |label: &'static str, id: &'static str, tip: &'static str, cmd: Cmd, cx: &mut Context<Self>| {
            let b = Button::new(id).small().label(label).tooltip(stop.unwrap_or(tip)).disabled(stop.is_some()).on_click(cx.listener(move |this, _, window, cx| this.run(cmd, window, cx)));
            div().relative().child(if id == "sync" { b.icon(Icon::new(IconName::RefreshCw)) } else { b.ghost() }).child(crate::driver::probe(id))
        };
        let actions = h_flex().gap_2().when(repo, |d| {
            d.child(sync("Commit here only…", "share-commit", "Keep a version of the mod on this computer without sending it", Cmd::CommitProject, cx)).child(sync("Sync", "sync", "Keep a version of your changes, get the others' and send yours", Cmd::SyncProject, cx))
        });
        let s = self.shared.status.clone().unwrap_or_default();
        let place = s.branch.as_ref().filter(|b| !matches!(b.as_str(), "main" | "master")).map(|b| format!(" · branch {b}")).unwrap_or_default();
        let about = if !repo { "Something of this mod needs your answer.".to_string() } else if merging { "The sync waits for your answer.".into() } else if allowed { format!("{}{place}", self.sync_words()) } else { "The Studio has not used git in this folder yet.".into() };
        let go = |t: ShareTab| move |this: &mut Studio, window: &mut gpui::Window, cx: &mut Context<Studio>| this.visit(Place::Share(t.clone()), window, cx);
        let questions = self.shared.questions().len() + self.shared.problems.len();
        let tabs = h_flex()
            .flex_none()
            .gap_4()
            .border_b_1()
            .border_color(theme.border)
            .when(questions > 0, |d| d.child(ui::page_tab("share-tab-questions", "Choose what to keep", Some(questions), tab == ShareTab::Questions, &theme, cx, go(ShareTab::Questions))))
            .when(repo, |d| {
                // In the middle of a sync the others' are among them.
                d.when(!merging && !half, |d| d.child(ui::page_tab("share-tab-changes", "Your changes", Some(s.changed.len()), tab == ShareTab::Changes, &theme, cx, go(ShareTab::Changes))))
                    .child(ui::page_tab("share-tab-history", "History", None, matches!(tab, ShareTab::History | ShareTab::Version(_)), &theme, cx, go(ShareTab::History)))
            });
        let body = match &tab {
            ShareTab::Questions => self.render_questions(cx),
            _ if !allowed => card(&theme)
                .child(fact(IconName::GitBranch, "This folder is in a git repository".into(), "It was not shared or downloaded by the Studio, so it asks before using git there.".into(), &theme))
                .child(h_flex().child(Button::new("share-allow").small().label("Use git here…").on_click(cx.listener(|this, _, window, cx| this.show_history(window, cx)))))
                .into_any_element(),
            ShareTab::Changes if half => div().into_any_element(),
            ShareTab::Changes => self.render_changes(cx),
            ShareTab::History => self.render_history(cx),
            ShareTab::Version(id) => self.render_version(id.clone(), cx),
        };
        let content = v_flex().w_full().gap_4().pt_4().when(half && !merging && !busy, |d| {
            d.child(card(&theme).border_color(theme.warning).child(fact(IconName::TriangleAlert, "The last sync was not finished".into(), "The others' changes are half in. Go on with it, and choose where you both changed the same thing.".into(), &theme)).child(h_flex().child(sync("Go on", "sync-on", "", Cmd::SyncProject, cx))))
        });
        div()
            .id("share")
            .size_full()
            .track_scroll(&self.share_scroll)
            .overflow_y_scroll()
            .child(ui::page().pb_8().child(ui::page_title("Sync with others", about, actions, &theme)).child(tabs).child(content.child(body)))
            .into_any_element()
    }

    fn render_changes(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let s = self.shared.status.clone().unwrap_or_default();
        let mut out = v_flex().gap_3();
        if s.behind > 0 {
            out = out.child(
                card(&theme).child(fact(IconName::Download, format!("{} from the others", plural(s.behind, "new version", "new versions")), "Sync gets them. Where you both changed the same value, you choose.".into(), &theme)).child(
                    h_flex().child(div().relative().child(Button::new("see-incoming").small().label("See what is new").on_click(cx.listener(|this, _, window, cx| this.visit(Place::Share(ShareTab::History), window, cx)))).child(crate::driver::probe("see-incoming"))),
                ),
            );
        }
        if s.changed.is_empty() {
            let more = if s.ahead > 0 { format!("{} waiting to be sent: Sync does that.", plural(s.ahead, "version is", "versions are")) } else { "Change something in the game and it shows here, with what it was before.".into() };
            return out.child(ui::empty(IconName::CircleCheck, "Nothing changed since the last version", more, &theme).h(px(260.0))).into_any_element();
        }
        let paths = s.changed.clone();
        out = out.child(
            h_flex()
                .gap_2()
                .child(div().flex_1().min_w_0().text_sm().text_color(theme.muted_foreground).whitespace_normal().child(ui::capital(&describe(&s.changed))))
                .when(paths.len() > 1, |d| {
                    d.child(
                        div()
                            .relative()
                            .child(Button::new("undo-all").xsmall().ghost().icon(Icon::new(IconName::Undo2)).label("Undo all…").tooltip("Everything as it was at the last version").disabled(self.shared.busy.is_some()).on_click(cx.listener(move |this, _, window, cx| this.undo_files(paths.clone(), String::new(), window, cx))))
                            .child(crate::driver::probe("undo-all")),
                    )
                }),
        );
        out.child(self.render_diff(cx)).into_any_element()
    }

    /// The files of a comparison, each opening to what changed in it.
    fn render_diff(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let d = &self.shared.versions.diff;
        if let Some(e) = &d.error {
            return ui::error("What changed could not be read", e.clone(), &theme).h(px(220.0)).into_any_element();
        }
        if d.files.is_empty() {
            return if d.loading { ui::loading("Comparing…", &theme).h(px(160.0)).into_any_element() } else { ui::hint("It changes nothing in the mod's files.", &theme).into_any_element() };
        }
        let more = d.more;
        let list = v_flex().rounded_lg().border_1().border_color(theme.border).bg(theme.sidebar).overflow_hidden();
        let rows: Vec<AnyElement> = (0..d.files.len()).map(|n| self.render_file(n, cx)).collect();
        v_flex().gap_2().child(list.children(rows)).when(more > 0, |d| d.child(ui::hint(format!("And {} more.", plural(more, "file", "files")), &theme))).into_any_element()
    }

    fn render_file(&self, n: usize, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let d = &self.shared.versions.diff;
        let f: &DiffFile = &d.files[n];
        let open = d.open.contains(&f.path);
        let (name, about) = names(&f.info, &f.path);
        let (word, tint) = match f.info["change"].as_str() {
            Some("added") => ("Added", theme.success),
            Some("removed") => ("Removed", theme.danger),
            _ => ("Changed", theme.info),
        };
        let path = f.path.clone();
        let head = h_flex()
            .id(SharedString::from(format!("diff-{n}")))
            .relative()
            .w_full()
            .min_h(px(44.0))
            .px_3()
            .py_1()
            .gap_3()
            .child(Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight }).small().text_color(theme.muted_foreground))
            .child(div().flex_none().w(gpui::rems(4.25)).text_xs().font_weight(gpui::FontWeight::MEDIUM).text_color(tint).child(word))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(div().text_sm().overflow_hidden().text_ellipsis().whitespace_nowrap().child(name.clone()))
                    .when(!about.is_empty(), |d| d.child(div().text_xs().text_color(theme.muted_foreground).overflow_hidden().text_ellipsis().whitespace_nowrap().child(about))),
            )
            .child(crate::driver::probe(format!("diff-{n}")));
        let row = v_flex().when(n > 0, |d| d.border_t_1().border_color(theme.border)).child(ui::clickable(head, &theme, cx, move |this, _, cx| this.toggle_file(path.clone(), cx)));
        if !open {
            return row.into_any_element();
        }
        let Some(full) = &f.full else { return row.child(div().px_4().pb_3().child(ui::hint("Comparing…", &theme))).into_any_element() };
        let j = &full.json;
        let mut body = v_flex().px_4().pt_1().pb_3().gap_2();
        if let Some(note) = j["note"].as_str() {
            body = body.child(ui::hint(note.to_string(), &theme));
        }
        if full.was.is_some() || full.now.is_some() {
            body = body.child(h_flex().flex_wrap().items_start().gap_4().child(picture_box("Before", full.was.clone(), &theme)).child(picture_box("After", full.now.clone(), &theme)));
        }
        let fields = j["fields"].as_array().cloned().unwrap_or_default();
        let lines = j["lines"].as_array().cloned().unwrap_or_default();
        let all = d.all.contains(&f.path);
        // Of a whole file only the objects are named.
        let named = !fields.is_empty() && fields.iter().all(|c| c["was"].is_null() && c["now"].is_null());
        if !fields.is_empty() && !named {
            let caption = |t: &'static str| div().flex_1().min_w_0().px_2().text_xs().text_color(theme.muted_foreground).child(t);
            body = body.child(h_flex().gap_2().child(div().w(gpui::relative(0.3)).flex_none()).child(caption("Before")).child(caption("After")));
        }
        let shown = if all { fields.len() } else { SHOWN };
        for c in fields.iter().take(shown) {
            let at = c["at"].as_str().unwrap_or_default();
            if named {
                body = body.child(div().text_xs().font_family(ui::mono()).whitespace_normal().child(at.to_string()));
                continue;
            }
            body = body.child(self.field_row(at, &theme).child(value_box(&c["was"], theme.danger, &theme)).child(value_box(&c["now"], theme.success, &theme)));
        }
        if !lines.is_empty() {
            let cut = if all { lines.len() } else { SHOWN * 2 };
            body = body.child(v_flex().rounded_md().border_1().border_color(theme.border).py_1().overflow_hidden().text_xs().font_family(ui::mono()).children(lines.iter().take(cut).map(|l| {
                let (kind, text) = (l[0].as_str().unwrap_or(" "), l[1].as_str().unwrap_or_default().to_string());
                let row = h_flex().w_full().items_start().px_2().gap_2();
                match kind {
                    "@" => row.py_1().text_color(theme.muted_foreground).font_family(theme.font_family.clone()).child(place_words(&text)),
                    "…" => row.text_color(theme.muted_foreground).child(format!("… {text}")),
                    k => {
                        let tint = match k {
                            "-" => Some(theme.danger),
                            "+" => Some(theme.success),
                            _ => None,
                        };
                        row.when_some(tint, |d, t| d.bg(t.opacity(0.13))).child(div().flex_none().w_2().text_color(theme.muted_foreground).child(k.to_string())).child(div().flex_1().min_w_0().whitespace_normal().child(text))
                    }
                }
            })));
        }
        let hidden = if all { 0 } else { fields.len().saturating_sub(SHOWN) + lines.len().saturating_sub(SHOWN * 2) };
        let mut actions = h_flex().flex_wrap().gap_2().pt_1();
        if hidden > 0 {
            let path = f.path.clone();
            actions = actions.child(
                div().relative().child(Button::new(SharedString::from(format!("diff-all-{n}"))).xsmall().label(format!("Show {hidden} more")).on_click(cx.listener(move |this, _, _, cx| {
                    this.shared.versions.diff.all.insert(path.clone());
                    cx.notify();
                }))).child(crate::driver::probe(format!("diff-all-{n}"))),
            );
        }
        if let Some(more) = j["more"].as_u64().filter(|n| *n > 0 && hidden == 0) {
            body = body.child(ui::hint(format!("And {more} more that are not listed."), &theme));
        }
        let busy = self.shared.busy.is_some();
        let (path, what) = (f.path.clone(), name.clone());
        let bring = |id: &'static str, label: &'static str, tip: &'static str| Button::new(SharedString::from(format!("{id}-{n}"))).xsmall().icon(Icon::new(IconName::Undo2)).label(label).tooltip(tip).disabled(busy);
        match &self.share_tab {
            ShareTab::Version(id) if self.shared.versions.log.iter().any(|c| c.id == *id) => {
                let id = id.clone();
                actions = actions.child(div().relative().child(bring("diff-take", "Take this one as it was then", "Only this: the rest of the mod stays as it is now").on_click(cx.listener(move |this, _, window, cx| this.take_file(id.clone(), path.clone(), what.clone(), window, cx)))).child(crate::driver::probe(format!("diff-take-{n}"))));
            }
            ShareTab::Version(_) => {}
            _ => actions = actions.child(div().relative().child(bring("diff-undo", "Undo this change…", "As it was at the last version").on_click(cx.listener(move |this, _, window, cx| this.undo_files(vec![path.clone()], what.clone(), window, cx)))).child(crate::driver::probe(format!("diff-undo-{n}")))),
        }
        if j["open"].is_object() {
            let info = j.clone();
            actions = actions.child(div().relative().child(Button::new(SharedString::from(format!("diff-open-{n}"))).xsmall().ghost().icon(Icon::new(IconName::ArrowUpRight)).label("Open").tooltip("Show it where it is edited").on_click(cx.listener(move |this, _, window, cx| this.open_diff(&info, window, cx)))).child(crate::driver::probe(format!("diff-open-{n}"))));
        }
        row.child(body.child(actions)).into_any_element()
    }

    /// A line of a comparison: the field's name; the values follow.
    fn field_row(&self, at: &str, theme: &Theme) -> Div {
        let words = place_words(at);
        h_flex().items_start().gap_2().child(
            v_flex()
                .w(gpui::relative(0.3))
                .flex_none()
                .min_w_0()
                .py_0p5()
                .child(div().text_sm().whitespace_normal().child(words.clone()))
                .when(words != at && !at.starts_with("Text "), |d| d.child(div().text_xs().font_family(ui::mono()).text_color(theme.muted_foreground).overflow_hidden().text_ellipsis().whitespace_nowrap().child(at.trim_start_matches("DATA_SET_").to_string()))),
        )
    }

    fn render_history(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let v = &self.shared.versions;
        if let Some(e) = &v.error {
            return ui::error("The history could not be read", e.clone(), &theme).h(px(220.0)).into_any_element();
        }
        if v.log.is_empty() && v.incoming.is_empty() {
            return if v.loading || self.shared.status.is_none() {
                ui::loading("Reading the history…", &theme).h(px(200.0)).into_any_element()
            } else {
                ui::empty(IconName::Clock, "No version yet", "Sync makes the first one: from then on every version is listed here, and you can go back to any of them.", &theme).h(px(260.0)).into_any_element()
            };
        }
        let (log, incoming, more, loading) = (v.log.clone(), v.incoming.iter().filter(|c| !v.log.iter().any(|l| l.id == c.id)).cloned().collect::<Vec<_>>(), v.more, v.loading);
        let group = |title: &'static str| v_flex().gap_1().child(div().text_sm().font_weight(gpui::FontWeight::SEMIBOLD).child(title));
        let frame = || v_flex().rounded_lg().border_1().border_color(theme.border).bg(theme.sidebar).overflow_hidden();
        let mut out = v_flex().gap_4();
        if !incoming.is_empty() && self.shared.status.as_ref().is_some_and(|s| s.behind > 0) {
            let rows: Vec<AnyElement> = incoming.iter().enumerate().map(|(n, c)| self.render_commit(format!("incoming-{n}"), n, c, None, cx)).collect();
            out = out.child(group("New from the others").child(ui::hint("Not in your mod yet: Sync gets them.", &theme)).child(frame().children(rows)));
        }
        let head = self.shared.status.as_ref().map(|s| s.head.clone()).unwrap_or_default();
        let rows: Vec<AnyElement> = log
            .iter()
            .enumerate()
            .map(|(n, c)| {
                let mark = if c.id == head { Some(("Your version", theme.primary)) } else { None };
                self.render_commit(format!("commit-{n}"), n, c, mark, cx)
            })
            .collect();
        out.child(group("Versions of the mod").child(ui::hint("Newest first. Open one to see what it changed, or to go back to it.", &theme)).child(frame().children(rows)))
            .when(more, |d| {
                d.child(h_flex().justify_center().child(div().relative().child(Button::new("history-older").small().label("Show older versions").loading(loading).on_click(cx.listener(|this, _, _, cx| {
                    if !this.shared.versions.loading {
                        this.read_log(true, cx);
                    }
                }))).child(crate::driver::probe("history-older"))))
            })
            .into_any_element()
    }

    fn render_commit(&self, id: String, n: usize, c: &Commit, mark: Option<(&'static str, Hsla)>, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let files: Vec<String> = c.files.iter().map(|f| f.1.clone()).collect();
        let what = if c.parents.len() > 1 { "Two people's changes put together".to_string() } else { ui::capital(&describe(&files)) };
        let unsent = self.shared.versions.unsent.contains(&c.id);
        let to = c.id.clone();
        let row = h_flex()
            .id(SharedString::from(id.clone()))
            .relative()
            .w_full()
            .min_h(px(52.0))
            .px_3()
            .py_1p5()
            .gap_3()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(div().text_sm().overflow_hidden().text_ellipsis().whitespace_nowrap().child(title_of(c)))
                    .child(div().text_xs().text_color(theme.muted_foreground).overflow_hidden().text_ellipsis().whitespace_nowrap().child(what)),
            )
            .when_some(mark, |d, (t, color)| d.child(ui::badge(None, t, color, &theme)))
            .when(unsent, |d| d.child(ui::badge(Some(IconName::CloudUpload), "Not sent yet", theme.muted_foreground, &theme)))
            .child(v_flex().flex_none().w(gpui::rems(8.0)).items_end().text_xs().text_color(theme.muted_foreground).child(div().max_w_full().overflow_hidden().text_ellipsis().whitespace_nowrap().text_color(theme.foreground).child(c.who.clone())).child(c.when.clone()))
            .child(Icon::new(IconName::ChevronRight).small().text_color(theme.muted_foreground))
            .child(crate::driver::probe(id));
        div().when(n > 0, |d| d.border_t_1().border_color(theme.border)).child(ui::clickable(row, &theme, cx, move |this, window, cx| this.visit(Place::Share(ShareTab::Version(to.clone())), window, cx))).into_any_element()
    }

    /// One version: who, when, what it changed, and the ways back.
    fn render_version(&mut self, id: String, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let back = ui::back_link("History", &theme, cx, |this, window, cx| this.visit(Place::Share(ShareTab::History), window, cx)).pt_0();
        let Some(c) = self.shared.versions.commit(&id).cloned() else {
            return v_flex().gap_3().child(back).child(self.render_diff(cx)).into_any_element();
        };
        let here = self.shared.versions.log.iter().any(|l| l.id == id);
        let current = self.shared.status.as_ref().is_some_and(|s| s.head == id);
        let unchanged = self.shared.status.as_ref().is_some_and(|s| s.changed.is_empty());
        let busy = self.shared.busy.is_some();
        let rest = c.message.lines().skip(1).collect::<Vec<_>>().join("\n").trim().to_string();
        let (a, b) = (id.clone(), id.clone());
        let ways = h_flex()
            .flex_wrap()
            .gap_2()
            .child(
                div()
                    .relative()
                    .child(Button::new("go-back").small().icon(Icon::new(IconName::RotateCcw)).label("Go back to this version…").tooltip(if current { "This is the newest version you have" } else { "The whole mod as it was then; the versions since stay in the history" }).disabled(busy || current).on_click(cx.listener(move |this, _, window, cx| this.go_back_dialog(a.clone(), window, cx))))
                    .child(crate::driver::probe("go-back")),
            )
            .child(
                div()
                    .relative()
                    .child(Button::new("undo-version").small().ghost().label("Undo only this version…").tooltip("Take back what it changed and keep everything done since").disabled(busy).on_click(cx.listener(move |this, _, window, cx| this.undo_version_dialog(b.clone(), window, cx))))
                    .child(crate::driver::probe("undo-version")),
            );
        let showing = self.shared.versions.back;
        let side = |id: &'static str, label: &'static str, on: bool, back: bool, cx: &mut Context<Self>| {
            ui::page_tab(id, label, None, on, &theme, cx, move |this, _, cx| {
                this.shared.versions.back = back;
                cx.notify();
            })
        };
        v_flex()
            .gap_3()
            .child(back)
            .child(
                v_flex()
                    .gap_1()
                    .child(div().text_lg().font_weight(gpui::FontWeight::SEMIBOLD).whitespace_normal().child(title_of(&c)))
                    .child(h_flex().flex_wrap().gap_1().text_sm().text_color(theme.muted_foreground).child(format!("{} · {} ({}) ·", c.who, c.date, c.when)).child(div().font_family(ui::mono()).text_xs().child(c.id[..c.id.len().min(8)].to_string())))
                    .when(!rest.is_empty(), |d| d.child(div().pt_1().text_sm().whitespace_normal().child(rest))),
            )
            .child(if here { ways.into_any_element() } else { ui::hint("Not in your mod yet: Sync gets it.", &theme).into_any_element() })
            .when(here && !current, |d| {
                d.child(h_flex().gap_4().border_b_1().border_color(theme.border).child(side("version-did", "What it changed", !showing, false, cx)).child(side("version-back", "What going back would change", showing, true, cx)))
            })
            .when(showing && !unchanged, |d| d.child(ui::hint("Compared with the newest version. Your changes since then are kept as a version of their own first.", &theme)))
            .child(self.render_diff(cx))
            .into_any_element()
    }

    /// What two people both changed, side by side, and files nobody can read.
    fn render_questions(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let (total, given) = (self.shared.questions().len(), self.shared.answers.len());
        let busy = self.shared.busy.is_some();
        let mut out = v_flex().gap_3();
        if total > 0 {
            let all = |id: &'static str, label: &'static str, side: &'static str, cx: &mut Context<Self>| div().relative().child(Button::new(id).xsmall().ghost().label(label).disabled(busy).on_click(cx.listener(move |this, _, _, cx| this.choose_all(side, cx)))).child(crate::driver::probe(id));
            out = out.child(
                card(&theme)
                    .child(fact(IconName::Users, if total == 1 { "You and somebody else changed the same thing".into() } else { format!("You and somebody else changed the same {total} things") }, "Everything else was put together. Click the version to keep; the other one stays in the mod's history or in its .studio/replaced folder.".into(), &theme))
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap_2()
                            .child(
                                div()
                                    .relative()
                                    .child(
                                        Button::new("questions-use")
                                            .small()
                                            .icon(Icon::new(IconName::Check))
                                            .label(if self.shared.merging { "Use these and finish the sync" } else { "Use these" })
                                            .disabled(busy || given < total)
                                            .when(given < total, |b| b.tooltip(format!("{} left to choose", total - given)))
                                            .on_click(cx.listener(|this, _, window, cx| this.use_answers(window, cx))),
                                    )
                                    .child(crate::driver::probe("questions-use")),
                            )
                            .child(div().text_xs().text_color(theme.muted_foreground).child(format!("{given} of {total} chosen")))
                            .child(div().flex_1())
                            .child(all("all-mine", "Keep all of mine", "mine", cx))
                            .child(all("all-theirs", "Take all of theirs", "theirs", cx))
                            .when(self.shared.merging, |d| {
                                d.child(div().relative().child(Button::new("stop-merge").xsmall().ghost().label("Stop this sync").tooltip("Nothing is lost: your changes stay committed here, and you can sync again later").disabled(busy).on_click(cx.listener(|this, _, window, cx| this.stop_merge(window, cx)))).child(crate::driver::probe("stop-merge")))
                            }),
                    ),
            );
        }
        let mut n = 0;
        for c in self.shared.conflicts.clone() {
            let path = c["path"].as_str().unwrap_or_default().to_string();
            let who = c["who"].as_str().and_then(|w| w.rsplit_once(", ")).map(|(n, w)| (n.to_string(), w.to_string()));
            let theirs = who.as_ref().map(|(n, _)| n.clone()).unwrap_or_else(|| "Theirs".into());
            let did = |side: &str| match c[side].as_str() {
                Some("deleted" | "none") => "deleted it",
                Some("added") => "added it",
                _ => "changed it",
            };
            let (name, detail) = names(&c, &path);
            let mut q = card(&theme).child(
                v_flex()
                    .child(div().text_sm().font_weight(gpui::FontWeight::SEMIBOLD).whitespace_normal().child(name))
                    .when(!detail.is_empty(), |d| d.child(ui::hint(detail, &theme)))
                    .child(ui::hint(
                        match &who {
                            Some((name, when)) => format!("You {}; {name} {} {when}.", did("mine"), did("theirs")),
                            None => format!("You {}; somebody else {}.", did("mine"), did("theirs")),
                        },
                        &theme,
                    )),
            );
            let clashes = c["clashes"].as_array().cloned().unwrap_or_default();
            for k in &clashes {
                let at = k["at"].as_str().unwrap_or_default().to_string();
                let field = place_of(&at);
                let was = if k["base"].is_null() { "Was not there before".to_string() } else { format!("Was {}", short(&k["base"])) };
                let pick = |side: &'static str, title: String, cx: &mut Context<Self>| {
                    let v = &k[side];
                    let text = if v.is_null() { "(nothing)".to_string() } else { short(v) };
                    self.side_box(side, n, &path, &at, title, div().text_sm().whitespace_normal().child(text), cx)
                };
                let (mine, other) = (pick("mine", "Yours".into(), cx), pick("theirs", theirs.clone(), cx));
                q = q.child(
                    v_flex()
                        .gap_1()
                        .child(h_flex().flex_wrap().gap_2().child(div().text_sm().child(place_words(&field))).child(div().text_xs().font_family(ui::mono()).text_color(theme.muted_foreground).child(field.clone())).child(div().text_xs().min_w_0().whitespace_normal().text_color(theme.muted_foreground).child(was)))
                        .child(h_flex().items_stretch().gap_2().child(mine).child(other)),
                );
                n += 1;
            }
            if clashes.is_empty() {
                let sides = c["sides"].as_array().cloned().unwrap_or_default();
                let all = self.shared.unfolded.contains(&path);
                let shown = if all { sides.len() } else { SHOWN };
                let of = |side: &'static str, gone: bool| {
                    let mut b = v_flex().gap_1();
                    let picture = self.shared.pictures.get(&(path.clone(), side.to_string()));
                    if let Some(i) = picture {
                        b = b.child(gpui::img(i.clone()).max_w(px(PICTURE)).max_h(px(PICTURE)).rounded_md().object_fit(gpui::ObjectFit::Contain));
                    }
                    if gone {
                        return b.child(div().text_sm().child("Deleted"));
                    }
                    let mut any = false;
                    for s in sides.iter().take(shown).filter(|s| s[side] != s["base"]) {
                        any = true;
                        let text = if s[side].is_null() { "(nothing)".to_string() } else { short(&s[side]) };
                        b = b.child(
                            h_flex()
                                .items_start()
                                .gap_2()
                                .text_xs()
                                .child(div().w(gpui::relative(0.4)).flex_none().text_color(if s["both"] == true { theme.warning } else { theme.muted_foreground }).whitespace_normal().child(place_words(s["at"].as_str().unwrap_or_default())))
                                .child(div().flex_1().min_w_0().whitespace_normal().child(if s["base"].is_null() { text } else { format!("{} → {text}", short(&s["base"])) })),
                        );
                    }
                    if any || (sides.is_empty() && picture.is_some()) { b } else { b.child(ui::hint(if sides.is_empty() { "What is in it cannot be shown here." } else { "No other field changed." }, &theme)) }
                };
                let gone = |side: &str| matches!(c[side].as_str(), Some("deleted" | "none"));
                let (a, b) = (of("mine", gone("mine")), of("theirs", gone("theirs")));
                let (mine, other) = (self.side_box("mine", n, &path, "", "Yours".into(), a, cx), self.side_box("theirs", n, &path, "", theirs.clone(), b, cx));
                if sides.iter().any(|s| s["both"] == true) {
                    q = q.child(ui::hint("You both changed the fields in orange. It is taken as a whole: choose one, then make the other change again if you want both.", &theme));
                }
                q = q.child(h_flex().items_stretch().gap_2().child(mine).child(other));
                if sides.len() > shown {
                    let p = path.clone();
                    q = q.child(h_flex().child(Button::new(SharedString::from(format!("unfold-{n}"))).xsmall().ghost().label(format!("Show {} more", sides.len() - shown)).on_click(cx.listener(move |this, _, _, cx| {
                        this.shared.unfolded.insert(p.clone());
                        cx.notify();
                    }))));
                }
                n += 1;
            }
            out = out.child(q);
        }
        if !self.shared.problems.is_empty() {
            let mut c = card(&theme).child(fact(IconName::TriangleAlert, "Files that could not be used as they are".into(), "The Studio left them alone; the rest of the mod works. Take a good version of them from the history, or ask whoever changed them last.".into(), &theme));
            for (path, why) in self.shared.problems.iter().take(100) {
                c = c.child(v_flex().text_xs().child(div().font_family(ui::mono()).whitespace_normal().child(path.clone())).child(div().text_color(theme.muted_foreground).whitespace_normal().child(why.clone())));
            }
            out = out.child(c);
        }
        out.into_any_element()
    }

    /// One of the two versions of a question: a click keeps it.
    #[allow(clippy::too_many_arguments)]
    fn side_box(&self, side: &'static str, n: usize, path: &str, at: &str, title: String, body: Div, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let key = (path.to_string(), at.to_string());
        let on = self.shared.answers.get(&key) == Some(&side);
        let id = format!("{side}-{n}");
        let el = v_flex()
            .id(SharedString::from(id.clone()))
            .relative()
            .flex_1()
            .min_w_0()
            .p_2()
            .gap_1()
            .rounded_md()
            .bg(if on { theme.primary.opacity(0.12) } else { theme.background })
            .child(
                h_flex()
                    .gap_1p5()
                    .text_xs()
                    .text_color(if on { theme.foreground } else { theme.muted_foreground })
                    .child(div().flex_none().size(px(14.0)).rounded_full().border_1().border_color(if on { theme.primary } else { theme.border }).flex().items_center().justify_center().when(on, |d| d.bg(theme.primary).child(Icon::new(IconName::Check).size_2p5().text_color(theme.primary_foreground))))
                    .child(title),
            )
            .child(body)
            .child(crate::driver::probe(id));
        ui::clickable(el, &theme, cx, move |this, _, cx| {
            this.shared.answers.insert(key.clone(), side);
            cx.notify();
        })
        .border_color(if on { theme.primary } else { theme.border })
        .into_any_element()
    }
}

/// A value in a question, cut when long.
fn short(v: &J) -> String {
    let s = number_text(v);
    if s.is_empty() {
        return "(empty)".into();
    }
    if s.chars().count() > 240 { format!("{}…", s.chars().take(240).collect::<String>()) } else { s }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn places_in_words() {
        assert_eq!(place_words("HIT_POINTS"), "Hit points");
        assert_eq!(place_words("DATA_SET_BOT_DEVICES[3].DEVICE_ID"), "Bot devices 4, Device id");
        assert_eq!([place_of("/row/PRICE"), place_of("/name"), place_of("/row/DATA_SET_EFFECTS/0/BASE_VALUE")], ["PRICE", "name", "DATA_SET_EFFECTS[0].BASE_VALUE"]);
        assert_eq!(place_words("SizeX"), "SizeX");
        assert_eq!(place_words("[0].X"), "1, X");
    }

    #[test]
    fn things_have_their_names() {
        let row = json!({ "kind": "row", "name": "ITEMS 7", "detail": "Blast", "file": "assembly.dat", "open": { "table": "DATA_SET_NOBODY_KNOWS", "key": "7" } });
        assert_eq!(names(&row, "x"), ("Blast".into(), "Nobody knows 7 · assembly.dat".into()));
        assert_eq!(names(&json!({ "kind": "row", "name": "NOBODY_KNOWS 7", "file": "assembly.dat" }), "x"), ("Nobody knows 7".into(), "assembly.dat".into()));
        let object = json!({ "kind": "object", "name": "a.b.Tex", "detail": "Texture2D", "file": "A.upk" });
        assert_eq!(names(&object, "x"), ("Tex".into(), "Texture2D · A.upk · a.b.Tex".into()));
        assert_eq!(names(&json!({ "kind": "file", "name": "mod-files/scripts/a.lua" }), "mod-files/scripts/a.lua"), ("a.lua".into(), "mod-files/scripts/a.lua".into()));
        assert_eq!(names(&J::Null, "edits/x.json").0, "x.json");
    }
}
