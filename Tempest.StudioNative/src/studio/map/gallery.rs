//! Which map: the maps by their names in game, with their loading pictures,
//! a section for each mode. Shown while no map is open.

use std::sync::Arc;

use gpui::{div, prelude::*, px, AnyElement, Context, Image, ImageFormat, Window};
use gpui_component::checkbox::Checkbox;
use gpui_component::input::Input;
use gpui_component::{h_flex, v_flex, ActiveTheme, Icon, Sizable};
use gpui_kit_assets::IconName;
use serde_json::json;

use super::{names, MapEditor, MapEntry};
use crate::studio::ui;

/// The sections, in order; what has no name in game comes last.
const MODES: [&str; 7] = ["Siege", "Onslaught", "Team Deathmatch", "King of the Hill", "Payload", "PvE", "Training"];
/// Pictures read in one call: a map's is large.
const BATCH: usize = 6;
const CARD: f32 = 230.0;

impl MapEditor {
    /// Read the loading pictures of the maps listed, a few at a time.
    fn load_pictures(&mut self, cx: &mut Context<Self>) {
        if self.pictures_asked || self.list.is_none() {
            return;
        }
        self.pictures_asked = true;
        let mut wanted: Vec<&'static str> = self.list.iter().flatten().filter_map(|m| names::of(&m.name).map(|n| n.picture)).collect();
        wanted.sort();
        wanted.dedup();
        let backend = self.backend.clone();
        cx.spawn(async move |this, cx| {
            for some in wanted.chunks(BATCH) {
                let objects: Vec<String> = some.iter().map(|p| format!("loadingscreen.{p}")).collect();
                let Ok(r) = backend.call("mcts.thumbs", json!({ "objects": objects, "maxSize": 512 })).await else { return };
                let alive = this.update(cx, |this, cx| {
                    for (p, o) in some.iter().zip(&objects) {
                        if let Some(png) = r.bin(&r.json[o]["png"]) {
                            this.pictures.insert(p, Arc::new(Image::from_bytes(ImageFormat::Png, png.to_vec())));
                        }
                    }
                    cx.notify();
                });
                if alive.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    fn map_card(&self, k: usize, m: &MapEntry, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let known = names::of(&m.name);
        let file = m.name.trim_end_matches(".upk").to_string();
        let picture = match known.and_then(|n| self.pictures.get(n.picture)) {
            Some(i) => gpui::img(i.clone()).size_full().rounded_t(px(7.0)).object_fit(gpui::ObjectFit::Cover).into_any_element(),
            None => div().size_full().flex().items_center().justify_center().child(Icon::new(IconName::Map).text_color(theme.muted_foreground)).into_any_element(),
        };
        let path = m.path.clone();
        let card = v_flex()
            .id(("map-pick", k))
            .relative()
            .rounded_lg()
            .overflow_hidden()
            .bg(theme.sidebar)
            .child(div().w_full().h(gpui::rems(7.5)).overflow_hidden().bg(theme.secondary).child(picture))
            .child(
                v_flex()
                    .px_3()
                    .py_2()
                    .child(div().text_sm().font_weight(gpui::FontWeight::SEMIBOLD).overflow_hidden().text_ellipsis().whitespace_nowrap().child(known.map(|n| n.name.to_string()).unwrap_or_else(|| file.clone())))
                    .when(known.is_some(), |d| d.child(div().text_xs().font_family(ui::mono()).text_color(theme.muted_foreground).overflow_hidden().text_ellipsis().whitespace_nowrap().child(file.clone()))),
            )
            .child(crate::driver::probe(format!("map-{}", file.to_ascii_lowercase())));
        ui::clickable(card, &theme, cx, move |this: &mut Self, _, cx| this.open(path.clone(), None, true, None, cx)).border_color(theme.border).into_any_element()
    }

    pub(super) fn render_gallery(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.load_pictures(cx);
        let theme = cx.theme().clone();
        let q = self.map_filter.read(cx).value().trim().to_lowercase();
        let maps: Vec<MapEntry> = self
            .list
            .iter()
            .flatten()
            .filter(|m| !self.persistent_only || m.persistent)
            .filter(|m| q.is_empty() || m.name.to_lowercase().contains(&q) || names::of(&m.name).is_some_and(|n| n.name.to_lowercase().contains(&q) || n.mode.to_lowercase().contains(&q)))
            .cloned()
            .collect();
        let scale = f32::from(window.rem_size()) / 16.0;
        let cols = ui::columns((f32::from(window.viewport_size().width) - self.shared.get().nav_w).min(1160.0) - 48.0, CARD * scale, 12.0) as u16;
        let search = h_flex()
            .gap_3()
            .child(Checkbox::new("map-persistent").label("Playable maps only").tooltip("Only the maps you play; off: their sublevels too").checked(self.persistent_only).on_click(cx.listener(|this, v: &bool, _, cx| {
                this.persistent_only = *v;
                cx.notify();
            })))
            .child(div().w(px(240.0)).child(Input::new(&self.map_filter).small().cleanable(true).prefix(Icon::new(IconName::Search).small().text_color(theme.muted_foreground))));
        let mut page = ui::page().pb_8().child(ui::page_title("Maps", "Open one to see it in 3D, move what is in it, and edit its scripts and cutscenes.", search, &theme));
        if self.list.is_none() {
            page = page.child(div().h(px(200.0)).child(if self.list_loading { ui::loading("Looking for the maps…", &theme) } else { ui::empty(IconName::Map, "The maps could not be listed", "Open the game folder again.", &theme) }));
        } else if maps.is_empty() {
            page = page.child(ui::empty(IconName::Search, "No map of that name", "Try a part of the name, or turn off Playable maps only.", &theme).h(px(240.0)));
        }
        let mut k = 0;
        for mode in MODES.iter().map(|m| Some(*m)).chain([None]) {
            let mut of: Vec<&MapEntry> = maps.iter().filter(|m| names::of(&m.name).map(|n| n.mode) == mode).collect();
            if of.is_empty() {
                continue;
            }
            of.sort_by_key(|m| names::of(&m.name).map(|n| n.name));
            page = page.child(h_flex().gap_2().pt_4().pb_2().child(div().text_base().font_weight(gpui::FontWeight::SEMIBOLD).child(mode.unwrap_or("Other files"))).child(div().text_sm().text_color(theme.muted_foreground).child(of.len().to_string())));
            let mut grid = div().grid().grid_cols(cols).gap_3();
            for m in of {
                grid = grid.child(self.map_card(k, m, cx));
                k += 1;
            }
            page = page.child(grid);
        }
        div().id("map-gallery").track_focus(&self.focus).size_full().overflow_y_scroll().child(page).into_any_element()
    }
}
