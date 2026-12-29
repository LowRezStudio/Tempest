//! The side menu: the mod being made on top, its pages, what of the game can
//! be changed, the raw files for who wants them, and Build & install. In a
//! narrow window or with large text it is a rail of icons.

use std::path::Path;

use gpui::{div, prelude::*, px, rems, AnyElement, Context, Window};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::menu::{DropdownMenu, PopupMenuItem};
use gpui_component::{h_flex, v_flex, ActiveTheme, Disableable, Icon, Sizable};
use gpui_kit_assets::IconName;

use super::champions::ChampTab;
use super::commands::key_hint;
use super::cooker::{problem_tab, ModTab};
use super::project::Saving;
use super::{ui, Cmd, Place, Studio, Tone, View};

/// The menu's widths, in rems.
const WIDE: f32 = 14.5;
const RAIL: f32 = 3.5;

/// What an entry of the menu shows.
struct Entry {
    id: &'static str,
    icon: IconName,
    label: &'static str,
    tip: String,
    badge: Option<String>,
    on: bool,
}

fn tip(text: &str, cmd: Cmd) -> String {
    let keys = cmd.info().keys;
    if keys.is_empty() { text.to_string() } else { format!("{text} ({})", key_hint(keys)) }
}

impl Studio {
    /// The menu is a rail of icons: as the user chose, else when there is little room.
    pub(super) fn nav_small(&self) -> bool {
        self.prefs.nav_small.unwrap_or_else(|| self.nav_small_by_itself())
    }

    fn nav_small_by_itself(&self) -> bool {
        self.panes.get().compact || self.prefs.zoom > 1.3
    }

    pub(super) fn toggle_nav(&mut self, cx: &mut Context<Self>) {
        let small = !self.nav_small();
        // Back to what it does by itself: it follows the window again.
        self.prefs.nav_small = (small != self.nav_small_by_itself()).then_some(small);
        self.prefs.save();
        cx.notify();
    }

    pub(super) fn nav_width(&self, window: &Window) -> f32 {
        if self.dir.is_none() {
            return 0.0;
        }
        f32::from(window.rem_size()) * if self.nav_small() { RAIL } else { WIDE }
    }

    /// A view of the menu: where the user left it, or its first page when it is the one shown.
    fn nav_to(&mut self, view: View, window: &mut Window, cx: &mut Context<Self>) {
        if self.view != view && self.nav_view() != view {
            return self.set_view(view, window, cx);
        }
        let place = match view {
            View::Home => Place::Home,
            View::Champions => Place::Champions(None, ChampTab::Skins),
            View::Items => Place::Items,
            View::Menus => Place::Menus,
            View::Share => Place::Share(Default::default()),
            View::Map => Place::map_list(),
            View::Mod | View::Packages | View::Assembly | View::Audio => return,
        };
        self.visit(place, window, cx);
    }

    /// Build & install, from wherever the user is: what is missing first, then the build.
    pub(super) fn build_mod(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.unsaved_total(cx) == 0 && self.project.is_none() {
            self.toast(Tone::Info, "Nothing to build yet: change something first", cx);
            return;
        }
        let c = self.cooker_view(window, cx);
        if c.read(cx).busy_with().is_some() {
            return;
        }
        // The list of what goes in is read again first: it may be from before the last edits.
        c.update(cx, |c, cx| c.refresh(cx));
        self.build_wanted = true;
        cx.notify();
    }

    /// Called at every frame: builds once the mod's page knows every change.
    pub(super) fn build_when_ready(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.build_failed) && self.view != View::Mod {
            self.toast(Tone::Error, "The build did not finish: Last build says why", cx);
            self.visit(Place::Mod(ModTab::Changes), window, cx);
        }
        let Some(c) = self.cooker.clone().filter(|c| self.build_wanted && c.read(cx).up_to_date()) else { return };
        self.build_wanted = false;
        let problem = c.read(cx).problems(cx).into_iter().next();
        let Some(problem) = problem else {
            c.update(cx, |c, cx| c.build_and_install(window, cx));
            return;
        };
        if self.project.is_none() && problem.starts_with("Give the mod a name") {
            self.toast(Tone::Info, "Give your mod a name first, then build it", cx);
            self.new_project_dialog(window, cx);
            return;
        }
        self.toast(Tone::Warning, format!("Before building: {problem}"), cx);
        self.visit(Place::Mod(problem_tab(&problem).unwrap_or(ModTab::Changes)), window, cx);
    }

    fn nav_entry(&self, e: Entry, small: bool, cx: &mut Context<Self>, f: impl Fn(&mut Studio, &mut Window, &mut Context<Studio>) + 'static) -> AnyElement {
        let theme = cx.theme().clone();
        let Entry { id, icon, label, tip, badge, on } = e;
        let row = h_flex()
            .id(id)
            .relative()
            .w_full()
            .min_h(rems(if small { 1.75 } else { 2.0 }))
            .gap_2()
            .rounded_md()
            .text_sm()
            .when(small, |d| d.justify_center())
            .when(!small, |d| d.px_2())
            .text_color(if on { theme.foreground } else { theme.muted_foreground })
            .when(on, |d| d.bg(theme.list_active).font_weight(gpui::FontWeight::SEMIBOLD))
            .child(Icon::new(icon).small().when(on, |i| i.text_color(theme.primary)))
            .when(!small, |d| d.child(div().flex_1().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(label)))
            .when_some(badge.clone().filter(|_| !small), |d, b| d.child(div().flex_none().px_1p5().rounded_full().bg(theme.secondary).text_xs().font_weight(gpui::FontWeight::NORMAL).text_color(theme.foreground).child(b)))
            // The rail has no room for a number: a dot says there is one.
            .when(small && badge.is_some(), |d| d.child(div().absolute().top(px(5.0)).right(px(7.0)).size(px(7.0)).rounded_full().bg(theme.warning)))
            .child(crate::driver::probe(id));
        let tip = if small { format!("{label}{}{}", badge.map(|b| format!(" · {b}")).unwrap_or_default(), if tip == label { String::new() } else { format!(": {tip}") }) } else { tip };
        ui::clickable(row, &theme, cx, f).tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(tip.clone()).build(window, cx)).into_any_element()
    }

    pub(super) fn render_nav(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.dir.as_ref()?;
        let theme = cx.theme().clone();
        let small = self.nav_small();
        let view = self.nav_view();
        let mod_tab = self.cooker.as_ref().map(|c| c.read(cx).tab()).unwrap_or(ModTab::Changes);
        let changes = self.unsaved_total(cx);
        let title = |text: &'static str| {
            if small {
                div().mx_2().my_1().h(px(1.0)).bg(theme.border)
            } else {
                div().px_2().pt_4().pb_1().text_xs().font_weight(gpui::FontWeight::SEMIBOLD).text_color(theme.muted_foreground).child(text)
            }
        };
        let to = |id: &'static str, icon: IconName, label: &'static str, about: &str, cmd: Cmd, v: View, this: &Self, cx: &mut Context<Self>| {
            this.nav_entry(Entry { id, icon, label, tip: tip(about, cmd), badge: None, on: view == v }, small, cx, move |s, window, cx| s.nav_to(v, window, cx))
        };
        let changed = self.nav_entry(
            Entry { id: "view-mod", icon: IconName::FileDiff, label: "Changes", tip: tip("What you changed, and what goes into your mod", Cmd::ShowMod), badge: (changes > 0).then(|| changes.to_string()), on: view == View::Mod && mod_tab == ModTab::Changes },
            small,
            cx,
            |s, window, cx| s.visit(Place::Mod(ModTab::Changes), window, cx),
        );
        let details = self.nav_entry(
            Entry { id: "nav-details", icon: IconName::Send, label: "Details & publish", tip: "Its name, icon and description; publishing it for others to install".into(), badge: None, on: view == View::Mod && mod_tab != ModTab::Changes },
            small,
            cx,
            |s, window, cx| s.visit(Place::Mod(ModTab::Details), window, cx),
        );
        let shared = self.in_repository() && !self.can_share();
        let share = self.nav_entry(
            Entry {
                id: "view-share",
                icon: if shared { IconName::RefreshCw } else { IconName::Share2 },
                label: if shared { "Sync with others" } else { "Share with others" },
                tip: tip(if shared { "Send your changes and get the others'" } else { "Work on this mod with other people" }, Cmd::ShowShare),
                badge: if self.shared.needs_attention() { Some("!".into()) } else { self.sync_counts() },
                on: view == View::Share,
            },
            small,
            cx,
            |s, window, cx| s.nav_to(View::Share, window, cx),
        );
        let menu = v_flex()
            .id("nav-items")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap_0p5()
            .p_2()
            .child(to("view-home", IconName::House, "Start", "What do you want to change?", Cmd::ShowHome, View::Home, self, cx))
            .child(title("My mod"))
            .child(div().relative().child(changed).when(changes > 0, |d| d.child(crate::driver::probe("unsaved"))))
            .child(details)
            .child(share)
            .child(title("Change the game"))
            .child(to("view-champions", IconName::Users, "Champions", "Skins, abilities, cards, health and sounds of each", Cmd::ShowChampions, View::Champions, self, cx))
            .child(to("view-items", IconName::CreditCard, "Items & cards", "Every card, talent, ability and cosmetic", Cmd::ShowItems, View::Items, self, cx))
            .child(to("view-audio", IconName::Volume2, "Sounds", "Voice lines, music and effects", Cmd::ShowAudio, View::Audio, self, cx))
            .child(to("view-map", IconName::Map, "Maps", "In 3D, with their scripts and cutscenes", Cmd::ShowMap, View::Map, self, cx))
            .child(to("view-menus", IconName::AppWindow, "Menus & HUD", "Every screen of the game's interface", Cmd::ShowMenus, View::Menus, self, cx))
            .child(title("Advanced"))
            .child(to("view-packages", IconName::Package, "All game files", "Textures, models, materials, interface, scripts", Cmd::ShowPackages, View::Packages, self, cx))
            .child(to("view-assembly", IconName::Database, "All data tables", "Every table of the game's data, and its texts", Cmd::ShowAssembly, View::Assembly, self, cx));
        let switcher = self.render_mod_switcher(small, cx);
        let bottom = self.render_nav_bottom(small, cx);
        let width = self.nav_width(window);
        Some(v_flex().id("nav").flex_none().w(px(width)).h_full().bg(theme.title_bar).border_r_1().border_color(theme.title_bar_border).child(switcher).child(menu).child(bottom).into_any_element())
    }

    /// Build & install, the game folder, the shortcuts and settings: always in sight.
    fn render_nav_bottom(&mut self, small: bool, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let busy = self.cooker.as_ref().and_then(|c| c.read(cx).busy_with());
        let nothing = self.unsaved_total(cx) == 0 && self.project.is_none();
        let build_tip = match &busy {
            Some(b) => b.clone(),
            None if nothing => "Change something first: a skin, a number, a sound…".to_string(),
            None => format!("Pack your changes into a mod and install it into this game ({})", key_hint("⌘⇧B")),
        };
        let build = Button::new("build")
            .primary()
            .w_full()
            .icon(Icon::new(IconName::Hammer))
            .when(!small, |b| b.label(busy.clone().unwrap_or_else(|| if self.build_wanted { "Getting ready…".into() } else { "Build & install".into() })))
            .tooltip(build_tip)
            .disabled(nothing || busy.is_some() || self.build_wanted)
            .on_click(cx.listener(|this, _, window, cx| this.run(Cmd::BuildAndInstall, window, cx)));
        let label = self.game_label();
        let folder_tip = format!("{label} ({}): switch or open another game folder", self.dir.clone().unwrap_or_default());
        let (me, recent) = (cx.entity().downgrade(), self.recent.clone());
        let workspace = Button::new("workspace")
            .small()
            .ghost()
            .when(!small, |b| {
                b.w_full().child(
                    h_flex().w_full().gap_1p5().child(Icon::new(IconName::Gamepad2)).child(div().flex_1().min_w_0().text_left().overflow_hidden().text_ellipsis().whitespace_nowrap().child(label.clone())),
                )
            })
            .when(small, |b| b.icon(Icon::new(IconName::Gamepad2)))
            .accessibility_label(label)
            .tooltip(folder_tip)
            .dropdown_menu_with_anchor(gpui::Anchor::BottomLeft, move |menu, _, _| {
                let open = |label: String, dir: Option<String>| {
                    let me = me.clone();
                    PopupMenuItem::new(label).on_click(move |_, window, cx| {
                        let _ = me.update(cx, |this, cx| this.switch_workspace_or_ask(dir.clone(), window, cx));
                    })
                };
                let menu = menu.item(open("Open game folder…".into(), None));
                if recent.is_empty() {
                    return menu;
                }
                recent.iter().take(8).fold(menu.separator().label("Recent"), |m, d| m.item(open(super::folder_label(d), Some(d.clone()))))
            });
        let icon = |id: &'static str, icon: IconName, tip: String, cmd: Cmd, cx: &mut Context<Self>| {
            div().relative().flex_none().child(Button::new(id).small().ghost().icon(Icon::new(icon)).tooltip(tip).on_click(cx.listener(move |this, _, window, cx| this.run(cmd, window, cx)))).child(crate::driver::probe(id))
        };
        let tools = if small { v_flex().items_center() } else { h_flex() };
        v_flex()
            .flex_none()
            .gap_2()
            .p_2()
            .border_t_1()
            .border_color(theme.title_bar_border)
            .child(div().relative().w_full().child(build).child(crate::driver::probe("build")).child(crate::driver::probe("cook-build")))
            .child(
                tools
                    .gap_0p5()
                    .child(div().relative().when(!small, |d| d.flex_1().min_w_0()).child(workspace).child(crate::driver::probe("workspace")))
                    .child(icon("view-shortcuts", IconName::Keyboard, tip("Keyboard shortcuts", Cmd::Shortcuts), Cmd::Shortcuts, cx))
                    .child(icon("view-settings", IconName::Settings, tip("Settings", Cmd::Settings), Cmd::Settings, cx)),
            )
            .into_any_element()
    }

    /// The mod being made: its name, whether it is saved, and its menu.
    fn render_mod_switcher(&mut self, small: bool, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let changes = self.unsaved_total(cx);
        let unapplied = self.unapplied_movie_count(cx) + self.unapplied_particle_count();
        let (name, state, color, tip) = match &self.project {
            Some(p) => {
                let (state, color) = match &self.project_saving {
                    Saving::Failed(_) => ("Could not be saved".to_string(), theme.danger),
                    Saving::Saved if unapplied > 0 => (format!("{unapplied} edit{} to apply", if unapplied == 1 { "" } else { "s" }), theme.warning),
                    s => (ui::capital(s.label()), if *s == Saving::Saved { theme.success } else { theme.warning }),
                };
                let tip = match &self.project_saving {
                    Saving::Failed(e) => format!("The mod could not be saved: {e}"),
                    _ if unapplied > 0 => "Some edits of a menu or an effect are not applied yet: Changes lists them".to_string(),
                    _ => format!("Every change is kept in {}", if p.is_folder() { p.dir().display().to_string() } else { super::file_name(&p.file) }),
                };
                (p.name.clone(), state, color, tip)
            }
            None => {
                let draft = match &self.cooker {
                    Some(c) => c.read(cx).meta.text("name", cx),
                    None => super::cooker::read_draft_meta(self.dir.as_deref().unwrap_or_default())["name"].as_str().unwrap_or_default().trim().to_string(),
                };
                let state = if changes > 0 { "Draft, kept here" } else { "No changes yet" };
                let tip = if changes > 0 { "Your changes are kept, even if the Studio closes. Name the mod to give it its own folder." } else { "Change anything and it is kept in a mod here" };
                (if draft.is_empty() { "Unnamed mod".to_string() } else { draft }, state.to_string(), if changes > 0 { theme.warning } else { theme.muted_foreground }, tip.to_string())
            }
        };
        let me = cx.entity().downgrade();
        let item = {
            let me = me.clone();
            move |label: &str, f: fn(&mut Studio, &mut Window, &mut Context<Studio>)| {
                let me = me.clone();
                PopupMenuItem::new(label.to_string()).on_click(move |_, window, cx| {
                    let _ = me.update(cx, |this, cx| f(this, window, cx));
                })
            }
        };
        let earlier = self.recovery_offer.as_ref().filter(|_| self.project.is_none() && changes > 0).map(|o| o.2.clone());
        let (named, folder) = (self.project.is_some(), self.project.as_ref().is_some_and(|p| p.mod_files().is_dir()));
        let team = self.team_items();
        let current = self.project.as_ref().map(|p| p.file.clone());
        let others: Vec<String> = self.prefs.projects.iter().filter(|f| Some(*f) != current.as_ref() && Path::new(f).is_file()).take(5).cloned().collect();
        let dot = div().flex_none().size(px(7.0)).rounded_full().bg(color);
        let content = if small {
            div().relative().child(Icon::new(IconName::Briefcase)).child(dot.absolute().top(px(-3.0)).right(px(-4.0))).into_any_element()
        } else {
            h_flex()
                .w_full()
                .gap_2()
                .child(Icon::new(IconName::Briefcase).small().text_color(theme.muted_foreground))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .items_start()
                        .child(div().max_w_full().text_sm().font_weight(gpui::FontWeight::SEMIBOLD).overflow_hidden().text_ellipsis().whitespace_nowrap().child(name.clone()))
                        .child(h_flex().max_w_full().gap_1p5().text_xs().font_weight(gpui::FontWeight::NORMAL).text_color(theme.muted_foreground).child(dot).child(div().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(state.clone()))),
                )
                .child(Icon::new(IconName::ChevronsUpDown).small().text_color(theme.muted_foreground))
                .into_any_element()
        };
        let button = Button::new("project")
            .ghost()
            .w_full()
            .h_auto()
            .py_1p5()
            .accessibility_label(format!("{name}: {state}"))
            .tooltip(if small { format!("{name}: {state}. {tip}") } else { tip })
            .child(content)
            .dropdown_menu(move |menu, _, _| {
                let mut menu = if named {
                    menu.item(item("Save now", |s, _, cx| s.save_project(cx)))
                } else {
                    menu.item(item(if changes > 0 { "Name this mod…" } else { "New mod…" }, |s, w, cx| s.new_project_dialog(w, cx)))
                };
                if let Some(what) = &earlier {
                    menu = menu.item(item(&format!("Add the earlier session's changes ({what})"), |s, _, cx| {
                        if let Some((file, ..)) = s.recovery_offer.take() {
                            s.open_workspace_file(file, cx);
                        }
                    }));
                }
                if !team.is_empty() {
                    menu = team.iter().fold(menu.separator(), |m, (label, cmd)| {
                        let (me, cmd) = (me.clone(), *cmd);
                        m.item(PopupMenuItem::new(*label).on_click(move |_, window, cx| {
                            let _ = me.update(cx, |this, cx| this.run(cmd, window, cx));
                        }))
                    });
                }
                if named {
                    menu = menu.separator().item(item("Show the mod's folder", |s, w, cx| s.run(Cmd::ProjectFolder, w, cx)));
                    if folder {
                        menu = menu.item(item("Open mod-files/ (scripts and extra files)", |s, _, cx| {
                            if let Some(p) = &s.project {
                                cx.open_with_system(&p.mod_files());
                            }
                        }));
                    }
                }
                menu = menu.separator().item(item("Open a mod…", |s, w, cx| s.run(Cmd::OpenProject, w, cx))).item(item("Open a mod from git…", |s, w, cx| s.run(Cmd::CloneProject, w, cx)));
                for f in &others {
                    let (me, file) = (me.clone(), f.clone());
                    menu = menu.item(PopupMenuItem::new(super::project::label_of(f)).icon(Icon::new(IconName::Briefcase)).on_click(move |_, _, cx| {
                        let _ = me.update(cx, |this, cx| this.open_project(file.clone(), cx));
                    }));
                }
                if changes > 0 || named {
                    menu = menu.separator().item(item(if named { "Discard all changes…" } else { "Discard the draft…" }, |s, w, cx| s.run(Cmd::DiscardAll, w, cx)));
                }
                if named {
                    menu = menu.item(item("Close the mod…", |s, w, cx| s.close_project(w, cx)));
                }
                menu
            });
        div().flex_none().relative().p_2().border_b_1().border_color(theme.title_bar_border).child(button).child(crate::driver::probe("project")).into_any_element()
    }
}
