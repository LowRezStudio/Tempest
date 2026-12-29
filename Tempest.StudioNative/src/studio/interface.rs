//! Menus & HUD (`View::Menus`): the game's interface movies by the screen
//! they are, instead of the 1100 movies of a package list. A row opens the
//! movie editor on it.

use gpui::{div, prelude::*, px, uniform_list, AnyElement, Context, Entity, ScrollStrategy, SharedString, UniformListScrollHandle, Window};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::{h_flex, v_flex, ActiveTheme, Icon, Selectable, Sizable};
use gpui_kit_assets::IconName;
use serde_json::{json, Value as J};

use super::{ui, Place, Studio};

const GROUPS: [(&str, &str); 6] = [("lobby", "Main menu & lobby"), ("match", "In the match"), ("avatars", "Avatars"), ("frames", "Loading frames"), ("deathcards", "Death cards"), ("other", "Other files")];

/// Screens named in plain words, by the movie's name; they lead their group.
const SCREENS: [(&str, &str); 37] = [
    ("home", "Home"),
    ("play", "Play"),
    ("matchlobby", "Match lobby"),
    ("championselect", "Champion list"),
    ("champion", "Champion page"),
    ("editloadouts", "Loadouts"),
    ("championmastery", "Champion mastery"),
    ("store", "Store"),
    ("storelanding", "Store front page"),
    ("battlepass", "Battle pass"),
    ("profile", "Profile"),
    ("competitive", "Ranked"),
    ("social", "Friends"),
    ("settingsmenu", "Settings"),
    ("header", "Top bar"),
    ("footer", "Bottom bar"),
    ("login", "Login"),
    ("background", "Menu background"),
    ("gamemenu", "Game menu (Esc)"),
    ("popup", "Popups"),
    ("credits", "Credits"),
    ("hud", "HUD"),
    ("hudchampionselect", "Champion select"),
    ("huddecks", "Loadout pick"),
    ("hudoverlays", "HUD overlays"),
    ("skills", "Skills"),
    ("talents", "Talents"),
    ("scoreboard", "Scoreboard"),
    ("endofmatch", "End of match"),
    ("endofmatchlobby", "End of match lobby"),
    ("deathrecap", "Death recap"),
    ("radialmenu", "Radial menu"),
    ("radialmenuvgs", "Radial menu: voice lines"),
    ("vgs_menu", "Voice menu (VGS)"),
    ("worldoverlay", "World overlay"),
    ("subtitle", "Subtitles"),
    ("cursor", "Mouse cursor"),
];

#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    name: String,
    group: &'static str,
    package: String,
    path: String,
    index: usize,
    /// `hud.hudchampionselect`.
    object: String,
    /// Its place among the screens named by hand.
    rank: usize,
}

fn screen(package: &str, path: &str, index: usize, object: &str) -> Screen {
    let (folder, leaf) = object.split_once('.').unwrap_or(("", object));
    let leaf = leaf.rsplit('.').next().unwrap_or(leaf);
    let p = package.to_ascii_lowercase();
    let group = match folder.to_ascii_lowercase().as_str() {
        "avatars" => "avatars",
        "loadingframes" => "frames",
        "deathcards" => "deathcards",
        _ if p.starts_with("lobbyui") => "lobby",
        _ if p.starts_with("gameui") => "match",
        _ => "other",
    };
    let known = SCREENS.iter().position(|s| s.0.eq_ignore_ascii_case(leaf));
    let name = match known {
        Some(k) => SCREENS[k].1.to_string(),
        None => {
            let words = leaf.trim_start_matches("avatar_").trim_start_matches("loadingframe_").trim_start_matches("deathcards_").trim_start_matches("deathcard_").replace('_', " ");
            let mut c = words.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
        }
    };
    Screen { name, group, package: package.trim_end_matches(".upk").to_string(), path: path.to_string(), index, object: object.to_string(), rank: known.unwrap_or(SCREENS.len()) }
}

pub struct Interface {
    list: Option<Vec<Screen>>,
    error: Option<String>,
    filter: Entity<InputState>,
    group: &'static str,
    scroll: UniformListScrollHandle,
}

impl Interface {
    pub(super) fn filter_input(&self) -> Entity<InputState> {
        self.filter.clone()
    }

    fn shown(&self, cx: &gpui::App) -> Vec<usize> {
        let q = self.filter.read(cx).value().trim().to_lowercase();
        let list = self.list.as_deref().unwrap_or(&[]);
        (0..list.len()).filter(|&i| list[i].group == self.group && (q.is_empty() || list[i].name.to_lowercase().contains(&q) || list[i].object.to_lowercase().contains(&q))).collect()
    }
}

impl Studio {
    pub(super) fn interface_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.interface.is_some() {
            return;
        }
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Search screens and pictures"));
        cx.subscribe(&filter, |this, _, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Change) {
                if let Some(i) = &this.interface {
                    i.scroll.scroll_to_item(0, ScrollStrategy::Top);
                }
                cx.notify();
            }
        })
        .detach();
        self.interface = Some(Interface { list: None, error: None, filter, group: "lobby", scroll: UniformListScrollHandle::new() });
        let call = self.backend.call("workspace.search", json!({ "query": "", "isA": "swfmovie", "limit": 5000 }));
        cx.spawn(async move |this, cx| {
            let r = call.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(i) = &mut this.interface {
                    match r {
                        Ok(r) => {
                            let s = |x: &J, k: &str| x[k].as_str().unwrap_or_default().to_string();
                            let mut list: Vec<Screen> = r.json["results"].as_array().into_iter().flatten().filter(|x| !s(x, "object").starts_with("Default__")).map(|x| screen(&s(x, "package"), &s(x, "path"), x["index"].as_u64().unwrap_or(0) as usize, &s(x, "object"))).collect();
                            list.sort_by_cached_key(|s| (s.rank, s.name.to_lowercase(), s.package.clone()));
                            i.list = Some(list);
                        }
                        Err(e) => i.error = Some(e),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn render_screen_rows(&mut self, range: std::ops::Range<usize>, _: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let theme = cx.theme().clone();
        let Some(i) = &self.interface else { return Vec::new() };
        let shown = i.shown(cx);
        let rows: Vec<(usize, Screen)> = range.filter_map(|k| Some((k, i.list.as_ref()?.get(*shown.get(k)?)?.clone()))).collect();
        rows.into_iter()
            .map(|(k, s)| {
                let pictures = matches!(s.group, "avatars" | "frames" | "deathcards");
                let image = if pictures { self.thumb(&format!("object:{}.swf", s.object.replace('.', "/")), cx) } else { None };
                let edited = self.dirty.contains(&s.path);
                // The game keeps a copy for the lobby and one for the match.
                let place = match (pictures, s.package.to_ascii_lowercase().starts_with("lobby")) {
                    (true, true) => "Shown in the menus · ",
                    (true, false) => "Shown in the match · ",
                    _ => "",
                };
                let to = Place::package(s.path.clone(), Some(s.index));
                let row = h_flex()
                    .id(("screen", k))
                    .relative()
                    .w_full()
                    .gap_3()
                    .px_3()
                    .py_1p5()
                    .rounded_md()
                    .child(ui::picture(image, 40.0, 40.0, if pictures { IconName::Image } else { IconName::AppWindow }, &theme))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(div().text_sm().font_weight(gpui::FontWeight::MEDIUM).overflow_hidden().text_ellipsis().whitespace_nowrap().child(s.name.clone()))
                            .child(h_flex().text_xs().text_color(theme.muted_foreground).child(place).child(div().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().font_family(ui::mono()).child(format!("{}.{}", s.package, s.object)))),
                    )
                    .when(edited, |d| d.child(ui::badge(None, "file changed", theme.warning, &theme)))
                    .child(Icon::new(IconName::ChevronRight).small().text_color(theme.muted_foreground))
                    .child(crate::driver::probe(format!("screen-{k}")));
                ui::clickable(row, &theme, cx, move |this: &mut Studio, window, cx| this.visit(to.clone(), window, cx)).into_any_element()
            })
            .collect()
    }

    pub(super) fn render_interface(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.interface_view(window, cx);
        let theme = cx.theme().clone();
        let i = self.interface.as_ref().expect("made above");
        let shown = i.shown(cx).len();
        let mut chips = h_flex().gap_1().flex_wrap().pb_2();
        for (g, label) in GROUPS {
            chips = chips.child(
                div()
                    .relative()
                    .child(Button::new(SharedString::from(format!("menus-{g}"))).small().ghost().selected(i.group == g).label(label).on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(i) = &mut this.interface {
                            i.group = g;
                            i.scroll.scroll_to_item(0, ScrollStrategy::Top);
                        }
                        cx.notify();
                    })))
                    .child(crate::driver::probe(format!("menus-{g}"))),
            );
        }
        let body: AnyElement = if let Some(e) = &i.error {
            ui::error("The menus could not be listed", ui::explain_error(e), &theme)
                .child(Button::new("menus-retry").small().icon(Icon::new(IconName::RefreshCw)).label("Try again").on_click(cx.listener(|this, _, _, cx| {
                    this.interface = None;
                    cx.notify();
                })))
                .into_any_element()
        } else if i.list.is_none() {
            ui::loading("Looking for the menus… (the first time, every game file is listed)", &theme).into_any_element()
        } else if shown == 0 {
            ui::empty(IconName::Search, "Nothing matches", "Try another word, or one of the other groups above.", &theme).into_any_element()
        } else {
            uniform_list("screen-rows", shown, cx.processor(Self::render_screen_rows)).track_scroll(&i.scroll).size_full().into_any_element()
        };
        ui::page()
            .size_full()
            .child(ui::page_title("Menus & HUD", "Every screen of the game: open one to move, recolour or replace what is on it.", div(), &theme))
            .child(chips)
            .child(
                h_flex()
                    .flex_none()
                    .gap_2()
                    .pb_3()
                    .child(div().w(px(280.0)).child(Input::new(&i.filter).small().cleanable(true).prefix(Icon::new(IconName::Search).small().text_color(theme.muted_foreground))))
                    .child(div().flex_1())
                    .child(div().text_xs().text_color(theme.muted_foreground).child(format!("{shown} shown"))),
            )
            .child(div().flex_1().min_h_0().pb_2().child(body))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screens_by_name() {
        let s = |p: &str, o: &str| {
            let s = screen(p, "p", 1, o);
            (s.name, s.group)
        };
        assert_eq!(s("GameUI_SF", "hud.hudchampionselect"), ("Champion select".into(), "match"));
        assert_eq!(s("LobbyUI_SF", "home.home"), ("Home".into(), "lobby"));
        assert_eq!(s("LobbyUI_SF", "avatars.avatar_blue_dragon"), ("Blue dragon".into(), "avatars"));
        assert_eq!(s("GFxUI", "console"), ("Console".into(), "other"));
    }
}
