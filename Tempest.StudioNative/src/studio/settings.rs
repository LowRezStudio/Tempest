//! Settings (⌘,) and what the Studio remembers per game folder: pinned
//! packages, packages opened lately (the palette lists them first), and the
//! place the user left (reopened with the folder). Also the small
//! clipboard / file manager actions of the context menus.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{div, prelude::*, px, rems, App, ClipboardItem, Context, Div, Entity, FontWeight, KeyDownEvent, SharedString, Window};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::switch::Switch;
use gpui_component::{h_flex, v_flex, ActiveTheme, Disableable, Icon, Selectable, Sizable, Theme, WindowExt};
use gpui_kit_assets::IconName;

use super::{prefs, ui, Place, Studio, Tone, View};

impl Studio {
    pub(crate) fn pinned(&self) -> Vec<String> {
        self.dir.as_deref().map(|d| self.prefs.folder(d).pinned).unwrap_or_default()
    }

    pub(crate) fn is_pinned(&self, path: &str) -> bool {
        self.pinned().iter().any(|p| p == path)
    }

    pub(crate) fn toggle_pin(&mut self, path: String, cx: &mut Context<Self>) {
        let Some(dir) = self.dir.clone() else { return };
        let f = self.prefs.folder_mut(&dir);
        if let Some(k) = f.pinned.iter().position(|p| *p == path) {
            f.pinned.remove(k);
            self.set_status(format!("Unpinned {}", super::file_name(&path)), cx);
        } else {
            f.pinned.push(path.clone());
            self.set_status(format!("Pinned {}: it stays at the top of the list", super::file_name(&path)), cx);
        }
        self.prefs.save();
        self.refilter_packages(cx);
    }

    /// Packages opened lately in this folder, newest first.
    pub(crate) fn recent_packages(&self) -> Vec<String> {
        self.dir.as_deref().map(|d| self.prefs.folder(d).recent).unwrap_or_default()
    }

    /// Where the user is, for the next run (written on every move: a small file).
    pub(super) fn remember_place(&mut self) {
        let Some(dir) = self.dir.clone() else { return };
        let Some(place) = self.history.get(self.history_at).cloned() else { return };
        let f = self.prefs.folder_mut(&dir);
        match place {
            Place::Home => f.view = Some("home".into()),
            Place::Items | Place::Item { .. } => f.view = Some("items".into()),
            Place::Menus => f.view = Some("menus".into()),
            Place::Share(_) => f.view = Some("share".into()),
            Place::Champions(..) => f.view = Some("champions".into()),
            Place::Package { package, export, .. } => {
                f.view = Some("packages".into());
                if f.recent.first() != Some(&package) {
                    f.recent.retain(|p| *p != package);
                    f.recent.insert(0, package.clone());
                    f.recent.truncate(20);
                }
                f.package = Some(package);
                f.export = export;
            }
            Place::Assembly { .. } => f.view = Some("assembly".into()),
            Place::Audio(_) => f.view = Some("audio".into()),
            Place::Mod(_) => f.view = Some("mod".into()),
            Place::Map { .. } => f.view = Some("map".into()),
        }
        self.prefs.save();
    }

    /// Back where the user left this folder (unless turned off).
    pub(super) fn restore_session(&mut self, cx: &mut Context<Self>) {
        let Some(dir) = self.dir.clone() else { return };
        if !self.prefs.restore {
            return;
        }
        let f = self.prefs.folder(&dir);
        if let Some(pkg) = f.package.filter(|p| self.packages.iter().any(|e| e.path == *p)) {
            let place = Place::package(pkg, f.export);
            self.record(place.clone());
            self.go_later(place, cx);
        }
        if let Some(v) = f.view.as_deref().and_then(View::from_name).filter(|v| !matches!(v, View::Packages)) {
            self.pending_view = Some(v);
        }
    }

    pub(crate) fn copy_text(&mut self, text: String, what: &str, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        self.set_status(format!("Copied the {what}: {text}"), cx);
    }

    pub(crate) fn reveal_file(&mut self, path: &str, cx: &mut Context<Self>) {
        cx.reveal_path(std::path::Path::new(path));
    }

    /// Bigger or smaller text (0: back to the default size).
    pub(crate) fn zoom_by(&mut self, step: f32, cx: &mut Context<Self>) {
        let z = if step == 0.0 { 1.0 } else { ((self.prefs.zoom.max(0.7) + step) * 10.0).round() / 10.0 };
        self.prefs.zoom = z.clamp(0.7, 1.6);
        self.prefs.save();
        prefs::apply_zoom(self.prefs.zoom, cx);
        self.set_status(format!("Text size {} %", (self.prefs.zoom * 100.0).round()), cx);
    }

    /// The settings: sections on the left, one setting to a row on the right.
    pub(super) fn show_settings(&mut self, at: Section, window: &mut Window, cx: &mut Context<Self>) {
        let me = cx.entity().downgrade();
        let shown = Rc::new(Cell::new(at));
        window.open_dialog(cx, move |dialog, window, cx| {
            let theme = cx.theme().clone();
            let Some(studio) = me.upgrade() else { return dialog };
            let at = shown.get();
            let body = match at {
                Section::Look => look(&studio, &theme, cx),
                Section::Lists => lists(&studio, &theme, cx),
                Section::Files => files(&studio, &theme, cx),
                Section::Agents => agents(&studio, &theme, cx),
                Section::About => about(&studio, &theme, cx),
            };
            let mut menu = v_flex().flex_none().w(rems(11.5)).gap_0p5().pr_3().border_r_1().border_color(theme.border);
            for (section, id, icon, label) in Section::ALL {
                let on = section == at;
                let (go, go_key) = (shown.clone(), shown.clone());
                menu = menu.child(
                    h_flex()
                        .id(id)
                        .focusable()
                        .tab_index(0)
                        .relative()
                        .w_full()
                        .min_h(rems(2.0))
                        .px_2()
                        .gap_2()
                        .rounded_md()
                        .border_1()
                        .border_color(gpui::transparent_black())
                        .focus_visible(|s| s.border_color(theme.ring))
                        .text_sm()
                        .cursor_pointer()
                        .text_color(if on { theme.foreground } else { theme.muted_foreground })
                        .when(on, |d| d.bg(theme.list_active).font_weight(FontWeight::SEMIBOLD))
                        .when(!on, |d| d.hover(|s| s.bg(theme.list_hover)))
                        .child(Icon::new(icon).small().when(on, |i| i.text_color(theme.primary)))
                        .child(div().flex_1().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(label))
                        .child(crate::driver::probe(id))
                        .on_key_down(move |e: &KeyDownEvent, window, cx| {
                            if (e.keystroke.key == "enter" || e.keystroke.key == "space") && !e.keystroke.modifiers.modified() {
                                window.prevent_default();
                                cx.stop_propagation();
                                go_key.set(section);
                                window.refresh();
                            }
                        })
                        .on_click(move |_, window, _| {
                            go.set(section);
                            window.refresh();
                        }),
                );
            }
            // One height for every section: the dialog does not jump between them.
            let view = window.viewport_size();
            let height = (view.height * 0.86 - px(110.0)).min(px(470.0) * (f32::from(window.rem_size()) / 16.0));
            dialog.title("Settings").w(px(780.0).min(view.width * 0.94)).child(
                h_flex()
                    .items_start()
                    .h(height)
                    .child(menu.h_full())
                    .child(div().id(SharedString::from(format!("settings-page-{at:?}"))).flex_1().min_w_0().h_full().overflow_y_scroll().child(v_flex().pl_5().pr_2().pb_2().gap_4().child(body))),
            )
        });
    }
}

/// The sections of the settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Section {
    Look,
    Lists,
    Files,
    Agents,
    About,
}

impl Section {
    const ALL: [(Section, &'static str, IconName, &'static str); 5] = [
        (Section::Look, "settings-look", IconName::Palette, "Appearance"),
        (Section::Lists, "settings-lists", IconName::Eye, "What is shown"),
        (Section::Files, "settings-files", IconName::FolderOpen, "Files & saving"),
        (Section::Agents, "settings-agents", IconName::Bot, "AI agents"),
        (Section::About, "settings-about", IconName::Info, "Updates & about"),
    ];
}

/// A setting: its name and a line about it, its control on the right.
fn row(title: impl Into<SharedString>, about: impl Into<SharedString>, control: impl IntoElement, theme: &Theme) -> Div {
    let about: SharedString = about.into();
    h_flex()
        .gap_4()
        .px_4()
        .py_3()
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(div().text_sm().font_weight(FontWeight::MEDIUM).child(title.into()))
                .when(!about.is_empty(), |d| d.child(ui::hint(about, theme))),
        )
        .child(div().flex_none().child(control))
}

/// Settings of one subject: a heading and a card of rows, a rule between them.
fn card(title: &'static str, rows: Vec<Div>, theme: &Theme) -> Div {
    let mut card = v_flex().rounded_lg().border_1().border_color(theme.border).bg(theme.sidebar);
    for (k, row) in rows.into_iter().enumerate() {
        card = card.child(row.when(k > 0, |d| d.border_t_1().border_color(theme.border)));
    }
    v_flex().gap_2().child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(title)).child(card)
}

/// A setting that is on or off.
fn switch(studio: &Entity<Studio>, id: &'static str, on: bool, set: fn(&mut Studio, bool, &mut Context<Studio>)) -> Div {
    let me = studio.downgrade();
    div().relative().child(crate::driver::probe(id)).child(Switch::new(id).checked(on).on_click(move |v, window, cx| {
        let v = *v;
        let _ = me.update(cx, |this, cx| {
            set(this, v, cx);
            this.prefs.save();
            cx.notify();
        });
        window.refresh();
    }))
}

/// A button that does something to the Studio and draws the settings again.
fn act(studio: &Entity<Studio>, button: Button, f: impl Fn(&mut Studio, &mut Context<Studio>) + 'static) -> Button {
    let me = studio.downgrade();
    button.on_click(move |_, window, cx| {
        let _ = me.update(cx, |this, cx| f(this, cx));
        window.refresh();
    })
}

fn look(studio: &Entity<Studio>, theme: &Theme, cx: &App) -> Div {
    let p = &studio.read(cx).prefs;
    let mut themes = h_flex().gap_0p5().p_0p5().rounded_md().border_1().border_color(theme.border).bg(theme.background);
    for (id, label, icon, value) in [("theme-dark", "Dark", IconName::Moon, "dark"), ("theme-light", "Light", IconName::Sun, "light"), ("theme-system", "System", IconName::Settings, "system")] {
        let me = studio.downgrade();
        themes = themes.child(Button::new(id).small().ghost().selected(p.theme == value).icon(Icon::new(icon)).label(label).on_click(move |_, window, cx| {
            prefs::theme_mode(value, Some(window), cx);
            let _ = me.update(cx, |this, _| {
                this.prefs.theme = value.into();
                this.prefs.save();
            });
            window.refresh();
        }));
    }
    let zoom = p.zoom.max(0.7);
    let size = h_flex()
        .gap_1()
        .when(zoom != 1.0, |d| d.child(act(studio, Button::new("zoom-reset").small().ghost().label("Reset").tooltip("⌘0"), |s, cx| s.zoom_by(0.0, cx))))
        .child(act(studio, Button::new("zoom-out").small().outline().label("A−").tooltip("⌘−"), |s, cx| s.zoom_by(-0.1, cx)))
        .child(div().w(rems(3.0)).text_sm().text_center().child(format!("{} %", (zoom * 100.0).round())))
        .child(act(studio, Button::new("zoom-in").small().outline().label("A+").tooltip("⌘="), |s, cx| s.zoom_by(0.1, cx)));
    card(
        "Appearance",
        vec![
            row("Theme", "", themes, theme),
            row("Text size", "Everything in the Studio grows with it.", size, theme),
            row("The Studio's own title bar", "Off: the system's title bar, above the header. Changes after a restart.", switch(studio, "custom-title-bar", p.custom_title_bar, |s, v, _| s.prefs.custom_title_bar = v), theme),
        ],
        theme,
    )
}

fn lists(studio: &Entity<Studio>, theme: &Theme, cx: &App) -> Div {
    let p = &studio.read(cx).prefs;
    let hidden = switch(studio, "hidden-content", p.show_hidden, |s, v, cx| s.set_show_hidden(v, cx));
    let names = switch(studio, "sound-names", p.sound_names, |s, v, cx| {
        s.prefs.sound_names = v;
        s.sound_names_changed(cx);
    });
    card(
        "What is shown",
        vec![
            row("Hidden and unreleased content", "Champions, skins, cards and items the game does not show: unreleased, test and removed ones.", hidden, theme),
            row("Name sounds by what plays them", "The ability, card or skin and who hears it. Off: the names and ids of the game files.", names, theme),
        ],
        theme,
    )
}

fn files(studio: &Entity<Studio>, theme: &Theme, cx: &App) -> Div {
    let s = studio.read(cx);
    let (p, pinned, recent) = (&s.prefs, s.pinned().len(), s.recent.len());
    let forget = act(studio, Button::new("forget-recent").small().outline().label("Forget them").disabled(recent == 0), |this, cx| {
        this.recent.clear();
        if let Some(f) = super::state_file("recent-workspaces") {
            let _ = std::fs::write(f, "");
        }
        if let Some(f) = super::state_file("last-workspace") {
            let _ = std::fs::remove_file(f);
        }
        this.toast(Tone::Info, "The recent game folders are forgotten", cx);
    });
    let mut kept = vec![row("Recent game folders", format!("{recent} remembered. The folders themselves stay as they are."), forget, theme)];
    if s.dir.is_some() {
        let unpin = act(studio, Button::new("forget-pins").small().outline().label("Unpin all").disabled(pinned == 0), |this, cx| {
            let Some(dir) = this.dir.clone() else { return };
            let f = this.prefs.folder_mut(&dir);
            f.pinned.clear();
            f.recent.clear();
            this.prefs.save();
            this.refilter_packages(cx);
        });
        kept.push(row("Pinned game files", format!("{pinned} pinned to the top of the list in this folder."), unpin, theme));
    }
    v_flex()
        .gap_4()
        .child(card(
            "Files & saving",
            vec![
                row("Reopen where I left off", "A game folder opens on the page and object you were on.", switch(studio, "restore", p.restore, |s, v, _| s.prefs.restore = v), theme),
                row(
                    "Ask before overwriting game files",
                    "Only for \u{201c}Patch the game\u{201d}: your mod never touches the game's own files. The launcher's Verify game files puts them back.",
                    switch(studio, "ask-in-place", p.ask_in_place, |s, v, _| s.prefs.ask_in_place = v),
                    theme,
                ),
            ],
            theme,
        ))
        .child(card("Remembered", kept, theme))
}

fn agents(studio: &Entity<Studio>, theme: &Theme, cx: &App) -> Div {
    let Some((url, token)) = studio.read(cx).mcp.clone() else {
        let off = ui::badge(None, "Not running", theme.warning, theme);
        return card("AI agents", vec![row("MCP server", "Its port was taken: another Studio is open? Set TEMPEST_STUDIO_MCP_PORT to use another.", off, theme)], theme);
    };
    let command = format!("claude mcp add --transport http tempest-studio {url} --header \"Authorization: Bearer {token}\"");
    let copy = Button::new("mcp-copy").small().outline().icon(Icon::new(IconName::Copy)).label("Copy").on_click({
        let command = command.clone();
        move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(command.clone()))
    });
    let connect = v_flex()
        .child(row("Connect Claude Code", "Run this in a terminal. The token in it changes every time the Studio starts.", copy, theme))
        .child(div().mx_4().mb_4().p_3().rounded_md().bg(theme.secondary).text_xs().font_family(ui::mono()).child(command));
    v_flex()
        .gap_4()
        .child(card(
            "AI agents",
            vec![row("MCP server", format!("Claude and other agents can see what you see, open files and tables and run commands. Listening on {url}"), ui::badge(None, "Running", theme.success, theme), theme), connect],
            theme,
        ))
        .child(ui::hint("Without a window, \u{201c}tempest-studio mcp --stdio\u{201d} serves the same tools. Address and token are also in mcp.json, in the settings folder.", theme))
}

fn about(studio: &Entity<Studio>, theme: &Theme, cx: &App) -> Div {
    let p = &studio.read(cx).prefs;
    let data = super::state_file("").map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
    let check = Button::new("upd-check").small().outline().icon(Icon::new(IconName::RefreshCw)).label("Check now").on_click(|_, window, cx| {
        super::updates::check(false, cx);
        window.refresh();
    });
    let show = act(studio, Button::new("reveal-data").small().outline().icon(Icon::new(IconName::FolderOpen)).label("Show"), {
        let data = data.clone();
        move |this, cx| this.reveal_file(&data, cx)
    });
    card(
        "Updates & about",
        vec![
            row("Tempest Studio", super::updates::describe(), check, theme),
            row("Look for updates at start", "It asks before installing one.", switch(studio, "check-updates", p.check_updates, |s, v, _| s.prefs.check_updates = v), theme),
            row("Settings folder", data, show, theme),
        ],
        theme,
    )
}
