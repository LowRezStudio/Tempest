//! The Champions view: the game's champions by their portraits, and for one
//! champion a page with a tab for each thing a mod changes about them (skins,
//! abilities, cards and talents, numbers, sounds, game files).

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{div, img, prelude::*, px, AnyElement, Context, Entity, FocusHandle, Image, ImageFormat, KeyDownEvent, ObjectFit, SharedString, Window};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::{h_flex, v_flex, ActiveTheme, Icon, Sizable};
use gpui_kit_assets::IconName;
use serde_json::{json, Value as J};

use super::{ui, Place, Studio, Tone};

/// A champion of the champion vendor.
#[derive(Clone)]
pub struct Champion {
    pub id: u64,
    pub name: String,
    /// The row's reference name (`BombKing`): its packages are `BOMBKING_*`.
    pub reference: String,
    /// Not in the champion select: unreleased, removed, or a boss or minion that plays like a champion.
    pub hidden: bool,
}

pub struct Champions {
    list: Vec<Champion>,
    loading: bool,
    error: Option<String>,
    filter: Entity<InputState>,
    /// A focus for each portrait: the arrow keys walk the grid.
    cards: Vec<FocusHandle>,
    selected: Option<u64>,
    pub(super) tab: ChampTab,
    /// The selected champion's numbers and texts.
    form: Option<Entity<super::thing::ThingForm>>,
    /// The selected champion's skins, once read: the default one, then its collections.
    skins: Option<Vec<J>>,
    /// Its skins no collection holds (unreleased, test and removed ones).
    hidden_skins: Vec<J>,
    /// Icons of the selected champion's skins, by collection item; the default skin's is the portrait.
    icons: HashMap<u64, Arc<Image>>,
    default_skin: Option<u64>,
    /// The skin unfolded, and each skin's own files once read (or why they could not be).
    open_skin: Option<u64>,
    skin_files: HashMap<u64, Result<Vec<SkinFile>, String>>,
}

/// The tabs of a champion's page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChampTab {
    #[default]
    Skins,
    Abilities,
    Cards,
    Stats,
    Sounds,
    Files,
}

impl ChampTab {
    const ALL: [(ChampTab, &'static str, &'static str); 6] = [
        (ChampTab::Skins, "skins", "Skins"),
        (ChampTab::Abilities, "abilities", "Abilities"),
        (ChampTab::Cards, "cards", "Cards & talents"),
        (ChampTab::Stats, "stats", "Health & speed"),
        (ChampTab::Sounds, "sounds", "Sounds"),
        (ChampTab::Files, "files", "Game files"),
    ];
}

/// An object a skin has of its own (its skin referencer's, less the champion's base ones).
#[derive(Clone)]
pub struct SkinFile {
    pub package: String,
    pub index: usize,
    pub path: String,
    pub class: String,
}

/// The classes a skin's look is made of, in the order they are listed (textures and materials first for reskinning).
const LOOK_CLASSES: [&str; 7] = ["texture2d", "materialinstanceconstant", "material", "materialinstancetimevarying", "skeletalmesh", "staticmesh", "particlesystem"];

/// `collections` with the skin the champion wears by default first: the shop sells it in none
/// (but Androxus'), so it is put in as one, by its own item.
fn with_default(mut collections: Vec<J>, default: &J) -> Vec<J> {
    let Some(item) = default["item"].as_u64() else { return collections };
    let holds = |c: &J| c["parts"].as_array().into_iter().flatten().any(|p| p["item"].as_u64() == Some(item));
    let first = match collections.iter().position(holds) {
        Some(at) => collections.remove(at),
        None => default.clone(),
    };
    collections.insert(0, first);
    collections
}

/// Whether an object of the champion's base set is of its default look (`pc_omen_skin00a.…`,
/// `wep_longbow_skin00a.…`), not of its effects, icons or what every champion shares.
fn of_default_look(path: &str) -> bool {
    let group = path.split('.').next().unwrap_or_default().to_ascii_lowercase();
    (group.starts_with("pc_") || group.starts_with("wep_")) && group != "pc_mastermaterial"
}

/// A portrait and its card in the grid.
const PORTRAIT: f32 = 84.0;
const CARD: f32 = 112.0;

/// Non-champion vendor entries (such as the shared mount) sit in an "Other" section at the bottom.
fn is_other_entry(ch: &Champion) -> bool {
    let r = ch.reference.trim();
    let n = ch.name.trim();
    r.eq_ignore_ascii_case("horse") || r.eq_ignore_ascii_case("mount") || n.eq_ignore_ascii_case("horse")
}

impl Champions {
    /// Every champion, the hidden ones last.
    pub(super) fn all(&self) -> &[Champion] {
        &self.list
    }

    pub(super) fn selected_id(&self) -> Option<u64> {
        self.selected
    }

    pub(super) fn clear_selection(&mut self) {
        self.selected = None;
        self.form = None;
        self.skins = None;
        self.hidden_skins.clear();
        self.icons.clear();
        self.default_skin = None;
        self.open_skin = None;
        self.skin_files.clear();
    }

    pub(super) fn filter_input(&self) -> Entity<InputState> {
        self.filter.clone()
    }

    /// Champions by package prefix (`BOMBKING` → Bomb King), to name packages.
    pub(super) fn by_prefix(&self) -> impl Iterator<Item = (String, &Champion)> {
        self.list.iter().map(|c| (prefix(&c.reference), c))
    }

    /// Plain-English `"Champion · Role"` label for a champion's package.
    pub(super) fn package_label(&self, pkg_name: &str) -> Option<String> {
        self.by_prefix().find_map(|(pre, ch)| package_role(pkg_name, &pre).map(|role| format!("{} · {role}", ch.name)))
    }
}

/// `Bomb King`/`BombKing` → `BOMBKING`: how packages start.
pub fn prefix(name: &str) -> String {
    name.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_uppercase()
}

/// What a champion's package holds, from its name (`CASSIE_LOBBY_ASSETS_SF`).
pub fn package_role(package: &str, prefix: &str) -> Option<&'static str> {
    let up = package.to_ascii_uppercase();
    let rest = up.strip_prefix(&prefix.to_ascii_uppercase())?.strip_prefix('_')?;
    Some(match rest {
        "ASSETS_SF" => "In-match models, textures, effects and sounds",
        "LOBBY_ASSETS_SF" => "Lobby and menu models",
        "UI_ASSETS_SF" => "Interface: icons and portraits",
        "TRANS_ASSETS_SF" => "Transition assets",
        _ => "Game files",
    })
}

/// Cold-start `"Champion · Role"` label derived from a champion-style package
/// name (`CASSIE_ASSETS_SF`) before `mcts.choices` has finished warming up.
pub(super) fn fallback_package_label(pkg_name: &str) -> Option<String> {
    let base = pkg_name.strip_suffix(".upk").or_else(|| pkg_name.strip_suffix(".UPK")).unwrap_or(pkg_name);
    let up = base.to_ascii_uppercase();
    let stem = ["_LOBBY_ASSETS_SF", "_UI_ASSETS_SF", "_TRANS_ASSETS_SF", "_ASSETS_SF"]
        .into_iter()
        .find_map(|suf| up.strip_suffix(suf))?;
    if stem.is_empty()
        || stem.ends_with("UI")
        || matches!(
            stem,
            "GENERALUI" | "HUD" | "GLOBAL" | "LOBBY" | "LOBBYUI" | "GAME" | "GAMEUI" | "SPECTATOR" | "LOADING" | "LOADINGSCREEN" | "COMMON" | "SHARED" | "GENERIC" | "DEVICE" | "DEVICES" | "ITEM" | "ITEMS"
        )
    {
        return None;
    }
    let role = package_role(base, stem)?;
    let champ = match stem {
        "BOMBKING" => "Bomb King".to_string(),
        "MALDAMBA" => "Mal'Damba".to_string(),
        "SHALIN" => "Sha Lin".to_string(),
        "BETTYLABOMBA" => "Betty la Bomba".to_string(),
        "VII" => "VII".to_string(),
        _ => {
            let words: Vec<String> = stem
                .split('_')
                .filter(|w| !w.is_empty())
                .map(|w| {
                    let mut chars = w.chars();
                    match chars.next() {
                        Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str().to_ascii_lowercase()),
                        None => String::new(),
                    }
                })
                .collect();
            if words.is_empty() {
                return None;
            }
            words.join(" ")
        }
    };
    Some(format!("{champ} · {role}"))
}

impl Studio {
    /// The view's state, made (and the champions read) the first time it shows.
    pub(super) fn champions_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.champions.is_some() {
            return;
        }
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter champions"));
        cx.subscribe(&filter, |_, _, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        self.champions = Some(Champions {
            list: Vec::new(),
            loading: true,
            error: None,
            filter,
            cards: Vec::new(),
            selected: None,
            tab: ChampTab::Skins,
            form: None,
            skins: None,
            hidden_skins: Vec::new(),
            icons: HashMap::new(),
            default_skin: None,
            open_skin: None,
            skin_files: HashMap::new(),
        });
        let backend = self.backend.clone();
        cx.spawn(async move |this, cx| {
            let _ = backend.call("mcts.open", json!({})).await;
            let r = backend.call("mcts.choices", json!({ "kind": "bot", "limit": 1000 })).await;
            let _ = this.update(cx, |this, cx| {
                let mut need_icons = None;
                if let Some(c) = &mut this.champions {
                    c.loading = false;
                    match r {
                        Ok(r) => {
                            let mut list: Vec<Champion> = r
                                .json
                                .as_array()
                                .into_iter()
                                .flatten()
                                .filter_map(|b| {
                                    let reference = b["detail"].as_str().filter(|_| b["champion"] == true)?.split_once(" · ")?.1.to_string();
                                    Some(Champion { id: b["id"].as_u64()?, name: b["name"].as_str().unwrap_or(&reference).to_string(), reference, hidden: b["hidden"] == true })
                                })
                                .collect();
                            list.sort_by_key(|ch| (ch.hidden, is_other_entry(ch), ch.name.to_lowercase()));
                            c.cards = list.iter().map(|_| cx.focus_handle()).collect();
                            c.list = list;
                            need_icons = c.selected.filter(|_| c.skins.is_some() && c.icons.is_empty());
                        }
                        Err(e) => c.error = Some(e),
                    }
                }
                this.sync_tab();
                if let Some(bot) = need_icons {
                    this.load_skin_icons(bot, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn select_champion(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(c) = &mut self.champions else { return };
        if let Some(name) = c.list.iter().find(|ch| ch.id == id).map(|ch| ch.name.clone()) {
            self.status = name.into();
        }
        if c.selected == Some(id) {
            return;
        }
        c.selected = Some(id);
        c.form = None;
        c.skins = None;
        c.hidden_skins.clear();
        c.icons.clear();
        c.default_skin = None;
        c.open_skin = None;
        c.skin_files.clear();
        let skins = self.backend.call("mcts.collections", json!({ "bot": id }));
        cx.spawn(async move |this, cx| {
            let s = skins.await;
            let _ = this.update(cx, |this, cx| {
                let Some(c) = this.champions.as_mut().filter(|c| c.selected == Some(id)) else { return };
                let list = |v: &J| v.as_array().cloned().unwrap_or_default();
                let (collections, loose, default) = s.map(|r| (list(&r.json["collections"]), list(&r.json["loose"]), r.json["defaults"][0].clone())).unwrap_or_default();
                c.default_skin = default["item"].as_u64();
                c.hidden_skins = loose.into_iter().filter(|s| s["item"].as_u64() != c.default_skin).collect();
                c.skins = Some(with_default(collections, &default));
                this.load_skin_icons(id, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// A page of the Champions view: the portraits (`None`) or a champion's tab.
    pub(super) fn show_champion(&mut self, bot: Option<i64>, tab: ChampTab, window: &mut Window, cx: &mut Context<Self>) {
        self.champions_view(window, cx);
        let Some(id) = bot.and_then(|b| u64::try_from(b).ok()) else {
            if let Some(c) = &mut self.champions {
                c.clear_selection();
            }
            self.status = "Pick a champion to change skins, abilities, cards or sounds".into();
            cx.notify();
            return;
        };
        self.select_champion(id, cx);
        if let Some(c) = &mut self.champions {
            c.tab = tab;
        }
        match tab {
            ChampTab::Sounds => {
                self.audio_browser(window, cx);
                let key = format!("champion:{id}");
                if self.open_audio_path() != Some(key.as_str()) {
                    self.audio_open(key, cx);
                }
            }
            ChampTab::Stats if self.champions.as_ref().is_some_and(|c| c.form.is_none()) => {
                let form = self.thing_form("bot", id, window, cx);
                if let Some(c) = &mut self.champions {
                    c.form = Some(form);
                }
            }
            _ => {}
        }
        cx.notify();
    }

    /// A champion's sounds are on screen: Undo and the player act on them.
    pub(super) fn champion_sounds_shown(&self) -> bool {
        self.view == super::View::Champions && self.champions.as_ref().is_some_and(|c| c.selected.is_some() && c.tab == ChampTab::Sounds)
    }

    /// The selected champion's package named `<PREFIX>_<suffix>`.
    fn champion_package(&self, suffix: &str) -> Option<String> {
        let c = self.champions.as_ref()?;
        let ch = c.list.iter().find(|ch| Some(ch.id) == c.selected)?;
        let name = format!("{}_{suffix}", prefix(&ch.reference));
        self.packages.iter().find(|p| p.name.eq_ignore_ascii_case(&name)).map(|p| p.path.clone())
    }

    /// The skins' icons (`mcts.icons`: item → icon texture), read from the champion's UI package.
    fn load_skin_icons(&mut self, bot: u64, cx: &mut Context<Self>) {
        let Some(items) = self.champions.as_ref().and_then(|c| Some((c.skins.as_ref()?, &c.hidden_skins))).map(|(s, h)| s.iter().chain(h).filter_map(|s| s["item"].as_u64()).collect::<Vec<_>>()) else { return };
        let Some(ui) = self.champion_package("UI_ASSETS_SF") else { return };
        let backend = self.backend.clone();
        cx.spawn(async move |this, cx| {
            let Ok(r) = backend.call("mcts.icons", json!({ "items": items, "bot": bot })).await else { return };
            let default_skin = r.json["defaultSkin"].as_u64();
            // The default skin first: it leads the list.
            let mut wanted: Vec<(u64, String)> = r.json["items"].as_object().into_iter().flatten().filter_map(|(k, v)| Some((k.parse().ok()?, v.as_str()?.to_ascii_lowercase()))).collect();
            wanted.sort_by_key(|(k, _)| Some(*k) != default_skin);
            for (item, texture) in wanted {
                // `SkinIcon_Cassie.Collection_Cassie_Default`: the cooked package keeps the first part as a group.
                let mut png = backend.call("texture.preview", json!({ "path": ui, "object": texture, "maxSize": 128 })).await.ok().and_then(|p| p.bin(&p.json["png"]).map(|b| b.to_vec()));
                if png.is_none() {
                    // In another package (Omen's default is its loading art).
                    png = backend.call("mcts.thumbs", json!({ "items": [item], "maxSize": 128 })).await.ok().and_then(|p| p.bin(&p.json[item.to_string()]["png"]).map(|b| b.to_vec()));
                }
                let Some(png) = png else { continue };
                let alive = this.update(cx, |this, cx| {
                    let Some(c) = this.champions.as_mut().filter(|c| c.selected == Some(bot)) else { return false };
                    c.icons.insert(item, Arc::new(Image::from_bytes(ImageFormat::Png, png)));
                    cx.notify();
                    true
                });
                if !matches!(alive, Ok(true)) {
                    return;
                }
            }
        })
        .detach();
    }

    /// Unfold a skin: the objects its referencer in `<PREFIX>_ASSETS_SF` has
    /// beyond the champion's base ones (`skinreferencer<part item>` less `botreferencer<bot>`).
    /// The default skin is made of the base ones: its models, weapons and their textures.
    fn toggle_skin(&mut self, item: u64, parts: Vec<u64>, cx: &mut Context<Self>) {
        let Some(c) = &mut self.champions else { return };
        if c.open_skin == Some(item) {
            c.open_skin = None;
            cx.notify();
            return;
        }
        c.open_skin = Some(item);
        let default = c.default_skin.is_some_and(|d| parts.contains(&d));
        let Some(bot) = c.selected else { return };
        cx.notify();
        if c.skin_files.contains_key(&item) {
            return;
        }
        let Some(assets) = self.champion_package("ASSETS_SF") else {
            if let Some(c) = &mut self.champions {
                c.skin_files.insert(item, Err("The champion's game files are not in this folder.".into()));
            }
            return;
        };
        // Cooked packages keep their objects under a group named after them: `CASSIE_ASSETS_SF` → `cassie_assets`.
        let group = super::file_name(&assets).trim_end_matches(".upk").to_ascii_lowercase().trim_end_matches("_sf").to_string();
        let backend = self.backend.clone();
        cx.spawn(async move |this, cx| {
            let refs = |r: Result<crate::backend::Reply, String>| -> Vec<(i64, String, String)> {
                r.ok().map(|r| r.json["references"].as_array().into_iter().flatten().filter_map(|x| Some((x["ref"].as_i64()?, x["path"].as_str()?.to_string(), x["class"].as_str().unwrap_or("").to_ascii_lowercase()))).collect()).unwrap_or_default()
            };
            let base: std::collections::HashSet<i64> = refs(backend.call("object.deps", json!({ "path": assets, "object": format!("{group}.botreferencer{bot}") })).await).into_iter().map(|r| r.0).collect();
            let mut own: Vec<SkinFile> = Vec::new();
            let mut found = false;
            for part in parts {
                let r = backend.call("object.deps", json!({ "path": assets, "object": format!("{group}.skinreferencer{part}") })).await;
                found |= r.is_ok();
                for (re, path, class) in refs(r) {
                    // Exports of this package only (imports live elsewhere), of the classes a look is made of.
                    if re > 0 && (!base.contains(&re) || (default && of_default_look(&path))) && LOOK_CLASSES.contains(&class.as_str()) && !own.iter().any(|f| f.index == (re - 1) as usize) {
                        own.push(SkinFile { package: assets.clone(), index: (re - 1) as usize, path, class });
                    }
                }
            }
            own.sort_by_key(|f| (LOOK_CLASSES.iter().position(|c| *c == f.class).unwrap_or(99), f.path.clone()));
            let _ = this.update(cx, |this, cx| {
                if let Some(c) = this.champions.as_mut().filter(|c| c.selected == Some(bot)) {
                    c.skin_files.insert(item, if found { Ok(own) } else { Err("The game files do not list this skin's objects.".into()) });
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Open the game data at the row of `table` whose `key` is `id`.
    fn open_row(&mut self, table: &'static str, key: &'static str, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let call = self.backend.call("mcts.find", json!({ "doc": "assembly", "table": table, "key": key, "value": id }));
        cx.spawn_in(window, async move |this, cx| {
            let r = call.await;
            let _ = this.update_in(cx, |this, window, cx| match r.ok().and_then(|r| r.json.as_array().and_then(|a| a.first()).and_then(|x| x.as_u64())) {
                Some(row) => {
                    let place = Place::Assembly { file: "assembly".into(), path: Vec::new(), table: Some(table.to_string()), row: Some(row as usize) };
                    this.record(place.clone());
                    this.go(place, window, cx);
                }
                None => this.toast(Tone::Warning, format!("No row with {key} {id} in the game data"), cx),
            });
        })
        .detach();
    }

    /// A skin unfolded: the textures, materials and models it has of its own.
    fn render_skin_files(&self, item: u64, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let c = self.champions.as_ref().expect("the view is shown");
        let body = v_flex().ml(px(52.0)).mb_2().gap_0p5();
        let files = match c.skin_files.get(&item) {
            None => return body.child(div().h(px(40.0)).child(ui::loading("Finding its files…", &theme))).into_any_element(),
            Some(Err(e)) => return body.child(ui::hint(e.clone(), &theme)).into_any_element(),
            Some(Ok(f)) => f,
        };
        if files.is_empty() {
            let mut body = body.child(ui::hint("It uses the champion's own models and textures (the Game files tab), with its own colours or parts set in the game data.", &theme));
            if let Some(pkg) = self.champion_package("ASSETS_SF") {
                body = body.child(
                    h_flex().pt_1().child(
                        Button::new(SharedString::from(format!("skin-base-pkg-{item}")))
                            .xsmall()
                            .ghost()
                            .label("Open champion's textures & models →")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let place = Place::package(pkg.clone(), None);
                                this.record(place.clone());
                                this.go(place, window, cx);
                            })),
                    ),
                );
            }
            return body.into_any_element();
        }
        let mut body = body.child(ui::hint("To reskin: open a Texture 2D below, click Export to save a PNG, edit it, then click Replace.", &theme).pb_1());
        for (k, f) in files.iter().enumerate().take(60) {
            let (package, key_pkg, index) = (f.package.clone(), f.package.clone(), f.index);
            let edited = self.dirty.contains(&f.package);
            let short_name = f.path.rsplit('.').next().unwrap_or(&f.path).to_string();
            let class_label = super::pretty_class(&f.class);
            body = body.child(
                h_flex()
                    .id(SharedString::from(format!("skin-file-{k}")))
                    .focusable()
                    .tab_index(0)
                    .gap_2()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(gpui::transparent_black())
                    .focus_visible(|s| s.border_color(theme.ring))
                    .text_sm()
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.list_hover))
                    .on_key_down(cx.listener(move |this, e: &KeyDownEvent, window, cx| {
                        if (e.keystroke.key == "enter" || e.keystroke.key == "space") && !e.keystroke.modifiers.modified() {
                            window.prevent_default();
                            cx.stop_propagation();
                            let place = Place::package(key_pkg.clone(), Some(index));
                            this.record(place.clone());
                            this.go(place, window, cx);
                        }
                    }))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let place = Place::package(package.clone(), Some(index));
                        this.record(place.clone());
                        this.go(place, window, cx);
                    }))
                    .child(Icon::new(super::class_icon(&f.class)).small().text_color(theme.muted_foreground))
                    .child(div().max_w(px(260.0)).flex_none().overflow_hidden().text_ellipsis().whitespace_nowrap().font_weight(gpui::FontWeight::MEDIUM).child(short_name))
                    .child(ui::badge(None, class_label, theme.muted_foreground, &theme))
                    .when(edited, |d| d.child(ui::badge(None, "edited", theme.warning, &theme)))
                    .child(div().flex_1().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().text_right().font_family(ui::mono()).text_xs().text_color(theme.muted_foreground).child(f.path.clone()))
                    .child(Icon::new(IconName::ArrowUpRight).xsmall().text_color(theme.muted_foreground)),
            );
        }
        if files.len() > 60 {
            body = body.child(ui::hint(format!("and {} more in the game files", files.len() - 60), &theme));
        }
        body.into_any_element()
    }

    pub(super) fn render_champions(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.champions_view(window, cx);
        self.items_view(window, cx);
        if self.champions.as_ref().is_some_and(|c| c.selected.is_some()) {
            return self.render_champion(window, cx);
        }
        let theme = cx.theme().clone();
        let c = self.champions.as_ref().expect("made above");
        let f = c.filter.read(cx).value().trim().to_lowercase();
        let shown: Vec<(FocusHandle, Champion)> = c
            .list
            .iter()
            .zip(&c.cards)
            .filter(|(ch, _)| self.prefs.show_hidden || !ch.hidden)
            .filter(|(ch, _)| f.is_empty() || ch.name.to_lowercase().contains(&f) || ch.reference.to_lowercase().contains(&f))
            .map(|(ch, focus)| (focus.clone(), ch.clone()))
            .collect();
        let count = c.list.iter().filter(|ch| !ch.hidden && !is_other_entry(ch)).count();
        let hidden = self.hidden_switch(c.list.iter().filter(|ch| ch.hidden).count(), cx);
        let search = div().relative().w(px(240.0)).child(Input::new(&c.filter).small().cleanable(true).prefix(Icon::new(IconName::Search).small().text_color(theme.muted_foreground))).child(crate::driver::probe("champ-search"));
        let new = Button::new("champ-new").small().icon(Icon::new(IconName::Plus)).label("New champion…").tooltip("A champion of your own, made from another one, step by step").on_click(cx.listener(|this, _, window, cx| this.open_wizard(Some(super::wizard::Kind::Champion), None, window, cx)));
        let (loading, error) = (c.loading, c.error.clone());
        let body: AnyElement = if loading {
            div().h(px(200.0)).child(ui::loading("Reading the champions…", &theme)).into_any_element()
        } else if let Some(e) = &error {
            ui::error("The champions could not be read", ui::explain_error(e), &theme)
                .child(
                    Button::new("champ-retry")
                        .small()
                        .icon(Icon::new(IconName::RefreshCw))
                        .label("Try again")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.champions = None;
                            this.champions_view(window, cx);
                            cx.notify();
                        })),
                )
                .into_any_element()
        } else if shown.is_empty() {
            ui::empty(IconName::Search, "No champion of that name", "Try a part of the name.", &theme).h(px(240.0)).into_any_element()
        } else {
            let scale = f32::from(window.rem_size()) / 16.0;
            let cols = ui::columns(self.page_inner(window), CARD * scale, 8.0);
            let handles: Rc<Vec<FocusHandle>> = Rc::new(shown.iter().map(|s| s.0.clone()).collect());
            let mut grid = div().grid().grid_cols(cols as u16).gap_2().pb_8();
            for (k, (focus, ch)) in shown.into_iter().enumerate() {
                let id = ch.id;
                let picture = self.thumb(&format!("bot:{id}"), cx);
                let handles = handles.clone();
                let card = v_flex()
                    .id(("champ", k))
                    .relative()
                    .items_center()
                    .gap_1p5()
                    .p_2()
                    .rounded_lg()
                    .child(ui::picture(picture, PORTRAIT * scale, PORTRAIT * scale, IconName::Users, &theme))
                    .child(div().max_w_full().text_sm().overflow_hidden().text_ellipsis().whitespace_nowrap().child(if is_other_entry(&ch) { format!("{} (mount)", ch.name) } else { ch.name.clone() }))
                    .when(ch.hidden, |d| d.child(div().max_w_full().text_xs().text_color(theme.muted_foreground).overflow_hidden().text_ellipsis().whitespace_nowrap().child("hidden")))
                    .child(crate::driver::probe(format!("champ-{}", prefix(&ch.reference).to_lowercase())));
                let card = ui::clickable(card, &theme, cx, move |this: &mut Studio, window, cx| this.visit(Place::Champions(Some(id as i64), ChampTab::Skins), window, cx));
                // The arrow keys, on what holds the card: the card itself takes Enter and Space.
                grid = grid.child(div().on_key_down(move |e: &KeyDownEvent, window, cx| {
                    if e.keystroke.modifiers.modified() {
                        return;
                    }
                    if let Some(to) = ui::grid_step(k, &e.keystroke.key, cols, handles.len()) {
                        window.prevent_default();
                        cx.stop_propagation();
                        handles[to].focus(window, cx);
                    }
                }).child(card.track_focus(&focus)));
            }
            grid.into_any_element()
        };
        div()
            .id("champions")
            .size_full()
            .overflow_y_scroll()
            .child(ui::page().child(ui::page_title("Champions", if count > 0 { format!("{count} champions. Pick one to change skins, abilities, cards, health, sounds or files.") } else { String::new() }, h_flex().flex_wrap().gap_3().children(hidden).child(search).child(new), &theme)).child(body))
            .into_any_element()
    }

    /// The width a page's content has.
    pub(super) fn page_inner(&self, window: &Window) -> f32 {
        (f32::from(window.viewport_size().width) - self.nav_width(window)).min(1160.0) - 48.0
    }

    /// One champion: a header, tabs, and what the tab holds.
    fn render_champion(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let c = self.champions.as_ref().expect("made by render_champions");
        let Some(ch) = c.selected.and_then(|id| c.list.iter().find(|ch| ch.id == id)).cloned() else {
            return ui::loading("Reading the champions…", &theme).into_any_element();
        };
        let (id, tab, form, n_skins) = (ch.id, c.tab, c.form.clone(), c.skins.as_ref().map(|s| s.len() + if self.prefs.show_hidden { c.hidden_skins.len() } else { 0 }));
        let abilities = self.champion_things(id, &["ability", "other"]);
        let cards = self.champion_things(id, &["card", "talent"]);
        let portrait = self.thumb(&format!("bot:{id}"), cx);
        let champ_name = ch.name.clone();
        let mut tabs = h_flex().gap_3().flex_wrap();
        for (t, name, label) in ChampTab::ALL {
            let n = match t {
                ChampTab::Skins => n_skins,
                ChampTab::Abilities => abilities.as_ref().map(|a| a.iter().filter(|t| t.group == "ability").count()),
                ChampTab::Cards => cards.as_ref().map(Vec::len),
                _ => None,
            };
            tabs = tabs.child(ui::page_tab(format!("champ-tab-{name}"), label, n, t == tab, &theme, cx, move |this: &mut Studio, window, cx| this.visit(Place::Champions(Some(id as i64), t), window, cx)));
        }
        let header = div().flex_none().bg(theme.sidebar).border_b_1().border_color(theme.border).child(
            ui::page()
                .child(ui::back_link("All champions", &theme, cx, |this: &mut Studio, window, cx| this.visit(Place::Champions(None, ChampTab::Skins), window, cx)))
                .child(
                    h_flex()
                        .flex_wrap()
                        .gap_4()
                        .pt_2()
                        .pb_2()
                        .child(ui::picture(portrait, 56.0, 56.0, IconName::Users, &theme))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w(px(200.0))
                                .child(div().text_2xl().font_weight(gpui::FontWeight::BOLD).child(ch.name.clone()))
                                .child(h_flex().gap_1().text_xs().text_color(theme.muted_foreground).child("Files start with").child(div().font_family(ui::mono()).child(format!("{}_", prefix(&ch.reference))))),
                        )
                        .child(Button::new("champ-new-skin").small().icon(Icon::new(IconName::Shirt)).label("New skin…").tooltip("A new skin for this champion, step by step").on_click(cx.listener(move |this, _, window, cx| this.open_wizard_for_champion(super::wizard::Kind::Skin, id, champ_name.clone(), window, cx)))),
                )
                .child(tabs),
        );
        let body: AnyElement = match tab {
            ChampTab::Sounds => return v_flex().size_full().child(header).child(div().flex_1().min_h_0().child(self.render_champion_sounds(window, cx))).into_any_element(),
            ChampTab::Skins => self.render_skins(cx),
            ChampTab::Files => self.render_champion_files(&ch, cx),
            ChampTab::Stats => v_flex()
                .gap_3()
                .children(form)
                .child(h_flex().child(Button::new("champ-row").small().ghost().icon(Icon::new(IconName::Table)).label("Open in the data table").tooltip("The champion's row, with every other field").on_click(cx.listener(move |this, _, window, cx| this.open_row("DATA_SET_BOTS", "BOT_ID", id, window, cx)))))
                .into_any_element(),
            ChampTab::Abilities => self.render_champion_things(abilities, &[("ability", "Weapon and abilities", "Damage, cooldown, range and speed of each."), ("other", "Passives and hidden parts", "What abilities are made of behind the scenes.")], id, cx),
            ChampTab::Cards => self.render_champion_things(cards, &[("talent", "Talents", "One is picked before a match."), ("card", "Cards", "What loadouts are made of.")], id, cx),
        };
        v_flex()
            .size_full()
            .child(header)
            .child(div().id(SharedString::from(format!("champion-{tab:?}"))).flex_1().min_h_0().overflow_y_scroll().child(ui::page().pt_4().pb_8().child(body)))
            .into_any_element()
    }

    /// A champion's abilities or cards, a section for each group.
    fn render_champion_things(&mut self, things: Option<Vec<super::items::Thing>>, groups: &[(&str, &'static str, &'static str)], bot: u64, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let Some(mut things) = things else { return div().h(px(120.0)).child(ui::loading("Reading them…", &theme)).into_any_element() };
        // What a player presses first: the weapon, the abilities, the ultimate; cards by the ability they change.
        let order = |k: &str| ["Basic Attack", "Ability", "Movement Ability", "Ultimate"].iter().position(|o| *o == k).unwrap_or(9);
        things.sort_by_cached_key(|t| (order(&t.kind), t.kind.clone(), t.name.to_lowercase()));
        let names: Vec<&str> = groups.iter().map(|g| g.0).collect();
        let hidden = self.hidden_switch(self.hidden_things(bot, &names), cx);
        let mut out = v_flex().children(hidden.map(|h| h_flex().child(h)));
        let mut k = 0;
        for (group, title, about) in groups {
            let of: Vec<super::items::Thing> = things.iter().filter(|t| t.group == *group).cloned().collect();
            if of.is_empty() {
                continue;
            }
            out = out.child(section(title, of.len(), about, &theme));
            for t in of {
                out = out.child(self.thing_row(k, &t, Some(bot as i64), false, cx));
                k += 1;
            }
        }
        if k == 0 {
            out = out.child(ui::hint("The game's data names none for this champion.", &theme));
        }
        out.into_any_element()
    }

    /// The champion's packages, each by what it holds.
    fn render_champion_files(&mut self, ch: &Champion, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let p = prefix(&ch.reference);
        let files: Vec<(String, String, bool)> = self.packages.iter().filter(|e| package_role(&e.name, &p).is_some()).map(|e| (e.name.clone(), e.path.clone(), self.dirty.contains(&e.path))).collect();
        let mut out = v_flex().child(section("Models, textures and effects", files.len(), "Open one, pick a texture, mesh or material, then Replace it with your own file.", &theme));
        if files.is_empty() {
            out = out.child(ui::hint(format!("No package of this folder starts with {p}_."), &theme));
        }
        for (k, (name, path, edited)) in files.into_iter().enumerate() {
            let row = h_flex()
                .id(("file", k))
                .relative()
                .gap_3()
                .px_3()
                .py_2()
                .rounded_md()
                .child(Icon::new(IconName::Package).small().text_color(theme.muted_foreground))
                .child(v_flex().flex_1().min_w_0().child(div().text_sm().font_weight(gpui::FontWeight::MEDIUM).child(package_role(&name, &p).unwrap_or(""))).child(div().text_xs().font_family(ui::mono()).text_color(theme.muted_foreground).child(name.clone())))
                .when(edited, |d| d.child(ui::badge(None, "changed", theme.warning, &theme)))
                .child(Icon::new(IconName::ChevronRight).small().text_color(theme.muted_foreground))
                .child(crate::driver::probe(format!("file-{k}")));
            out = out.child(ui::clickable(row, &theme, cx, move |this: &mut Studio, _, cx| this.user_open_package(path.clone(), cx)));
        }
        out.into_any_element()
    }

    /// The champion's skins; one unfolds into its own files.
    fn render_skins(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let c = self.champions.as_ref().expect("the view is shown");
        let (n_hidden, show_hidden) = (c.hidden_skins.len(), self.prefs.show_hidden);
        let listed: Option<Vec<(bool, &J)>> = c.skins.as_ref().map(|s| s.iter().map(|s| (false, s)).chain(c.hidden_skins.iter().filter(|_| show_hidden).map(|s| (true, s))).collect());
        let count = listed.as_ref().map(Vec::len).unwrap_or(0);
        // Skins.
        let mut skins = v_flex().gap_0p5();
        match &listed {
            None => skins = skins.child(div().h(px(60.0)).child(ui::loading("Reading the skins…", &theme))),
            Some(list) if list.is_empty() => skins = skins.child(ui::hint("No skin collection lists this champion.", &theme)),
            Some(list) => {
                for (k, (hidden, s)) in list.iter().enumerate() {
                    let item = s["item"].as_u64().unwrap_or(0);
                    let parts: Vec<&str> = s["parts"].as_array().into_iter().flatten().filter_map(|p| p["kind"].as_str()).collect();
                    let mut detail = if *hidden { "hidden · in no collection".to_string() } else { parts.join(", ") };
                    if s["active"].as_bool() == Some(false) {
                        detail.push_str(" · not sold");
                    }
                    let name = s["name"].as_str().filter(|n| !n.is_empty()).map(str::to_string).unwrap_or_else(|| format!("Skin {item}"));
                    let part_items: Vec<u64> = s["parts"].as_array().into_iter().flatten().filter_map(|p| p["item"].as_u64()).chain(Some(item)).collect();
                    let key_parts = part_items.clone();
                    let open = c.open_skin == Some(item);
                    let thumb = match c.icons.get(&item) {
                        Some(icon) => img(icon.clone()).size(px(36.0)).rounded_md().object_fit(ObjectFit::Cover).into_any_element(),
                        None => div().size(px(36.0)).rounded_md().bg(theme.secondary).into_any_element(),
                    };
                    let id = SharedString::from(format!("skin-{k}"));
                    skins = skins.child(
                        h_flex()
                            .id(id.clone())
                            .focusable()
                            .tab_index(0)
                            .relative()
                            .child(crate::driver::probe(id))
                            .gap_3()
                            .px_3()
                            .py_1p5()
                            .rounded_md()
                            .border_1()
                            .border_color(gpui::transparent_black())
                            .focus_visible(|s| s.border_color(theme.ring))
                            .cursor_pointer()
                            .when(open, |d| d.bg(theme.list_active))
                            .when(!open, |d| d.hover(|s| s.bg(theme.list_hover)))
                            .on_key_down(cx.listener(move |this, e: &KeyDownEvent, window, cx| {
                                if (e.keystroke.key == "enter" || e.keystroke.key == "space") && !e.keystroke.modifiers.modified() {
                                    window.prevent_default();
                                    cx.stop_propagation();
                                    this.toggle_skin(item, key_parts.clone(), cx);
                                }
                            }))
                            .on_click(cx.listener(move |this, _, _, cx| this.toggle_skin(item, part_items.clone(), cx)))
                            .child(thumb)
                            .child(v_flex().flex_1().min_w_0().child(div().text_sm().child(name)).child(div().text_xs().text_color(theme.muted_foreground).child(detail)))
                            .child(Button::new(("skin-row", k)).xsmall().ghost().icon(Icon::new(IconName::Table)).tooltip("Edit its row in the game data").on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.open_row("DATA_SET_ITEMS", "ITEM_ID", item, window, cx);
                            })))
                            .child(Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight }).small().text_color(theme.muted_foreground)),
                    );
                    if open {
                        skins = skins.child(self.render_skin_files(item, cx));
                    }
                }
            }
        }
        v_flex().child(h_flex().flex_wrap().gap_3().child(section("Skins", count, "Click one to list its textures, materials and models; the button on its right opens its row in the data table.", &theme).flex_1().min_w(px(260.0))).children(self.hidden_switch(n_hidden, cx))).child(skins).into_any_element()
    }
}

/// A heading inside a page: what follows, how many, a line about them.
fn section(title: &str, count: usize, about: &str, theme: &gpui_component::Theme) -> gpui::Div {
    v_flex()
        .pt_3()
        .pb_2()
        .child(h_flex().gap_2().child(div().text_base().font_weight(gpui::FontWeight::SEMIBOLD).child(title.to_string())).when(count > 0, |d| d.child(div().text_sm().text_color(theme.muted_foreground).child(count.to_string()))))
        .child(ui::hint(about.to_string(), theme))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_packages_by_champion() {
        assert_eq!(prefix("Bomb King"), "BOMBKING");
        assert_eq!(prefix("Mal'Damba"), "MALDAMBA");
        assert_eq!(package_role("CASSIE_LOBBY_ASSETS_SF", "CASSIE"), Some("Lobby and menu models"));
        assert_eq!(package_role("CASSIE_ASSETS_SF", "CASSIE"), Some("In-match models, textures, effects and sounds"));
        assert_eq!(package_role("CASSIEX_ASSETS_SF", "CASSIE"), None);
        assert_eq!(package_role("CASSIE", "CASSIE"), None);
        assert!(is_other_entry(&Champion { id: 1, name: "Horse".into(), reference: "Horse".into(), hidden: false }));
        assert!(!is_other_entry(&Champion { id: 2, name: "Cassie".into(), reference: "Cassie".into(), hidden: false }));
    }

    #[test]
    fn the_default_skin_leads_the_list() {
        let sold = |item: u64, skin: u64| json!({ "item": item, "parts": [{ "item": skin }] });
        let items = |list: Vec<J>| list.iter().map(|s| s["item"].as_u64().unwrap()).collect::<Vec<_>>();
        let default = sold(9, 9);
        assert_eq!(items(with_default(vec![sold(1, 5), sold(2, 6)], &default)), [9, 1, 2]);
        assert_eq!(items(with_default(vec![sold(1, 5), sold(2, 9)], &default)), [2, 1]);
        assert_eq!(items(with_default(Vec::new(), &default)), [9]);
        assert_eq!(items(with_default(vec![sold(1, 5)], &J::Null)), [1]);
        assert!(of_default_look("pc_omen_skin00a.meshes.skl_pc_omen_skin00a") && of_default_look("wep_bird_3p.textures.a"));
        assert!(!of_default_look("pc_mastermaterial.textures.a") && !of_default_look("fx_omen.materials.a") && !of_default_look("abilityicon_omen.a"));
    }

    #[test]
    fn derives_cold_start_fallback_package_labels() {
        assert_eq!(
            fallback_package_label("CASSIE_ASSETS_SF").as_deref(),
            Some("Cassie · In-match models, textures, effects and sounds")
        );
        assert_eq!(
            fallback_package_label("CASSIE_LOBBY_ASSETS_SF").as_deref(),
            Some("Cassie · Lobby and menu models")
        );
        assert_eq!(
            fallback_package_label("CASSIE_UI_ASSETS_SF").as_deref(),
            Some("Cassie · Interface: icons and portraits")
        );
        assert_eq!(
            fallback_package_label("CASSIE_TRANS_ASSETS_SF").as_deref(),
            Some("Cassie · Transition assets")
        );
        assert_eq!(
            fallback_package_label("BOMBKING_ASSETS_SF").as_deref(),
            Some("Bomb King · In-match models, textures, effects and sounds")
        );
        assert_eq!(fallback_package_label("GENERALUI_ASSETS_SF"), None);
        assert_eq!(fallback_package_label("HUD_ASSETS_SF"), None);
        assert_eq!(fallback_package_label("GLOBAL_ASSETS_SF"), None);
        assert_eq!(fallback_package_label("LOBBYUI_ASSETS_SF"), None);
        assert_eq!(fallback_package_label("GAMEUI_ASSETS_SF"), None);
        assert_eq!(fallback_package_label("LobbyUI_SF"), None);
        assert_eq!(fallback_package_label("ICE_MINES_P"), None);
    }
}
