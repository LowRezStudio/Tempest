//! Items & cards (`View::Items`): every card, talent, ability and cosmetic by
//! its name in game, with its picture, and a page for each: the numbers and
//! texts people change first (`thing.rs`), then its whole row.

use gpui::{div, prelude::*, px, uniform_list, AnyElement, Context, Entity, FocusHandle, KeyDownEvent, ScrollStrategy, SharedString, UniformListScrollHandle, Window};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::checkbox::Checkbox;
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::menu::{DropdownMenu, PopupMenuItem};
use gpui_component::{h_flex, v_flex, ActiveTheme, Icon, Selectable, Sizable};
use gpui_kit_assets::IconName;
use serde_json::{json, Value as J};

use super::champions::ChampTab;
use super::thing::ThingForm;
use super::{ui, wizard, Place, Studio, View};

/// What the list shows: a group of the catalog and its name.
const GROUPS: [(&str, &str); 5] = [("card", "Cards"), ("talent", "Talents"), ("ability", "Abilities"), ("cosmetic", "Cosmetics"), ("other", "Passives & hidden parts")];

#[derive(Clone)]
pub struct Thing {
    pub id: u64,
    pub name: String,
    pub group: String,
    /// `Card · Ability 1`, `Ultimate`, `Spray`.
    pub kind: String,
    pub champion: String,
    pub bot: Option<u64>,
    pub device: bool,
    /// A test or removed one of the makers.
    pub leftover: bool,
    find: String,
}

fn things(v: &J) -> Vec<Thing> {
    let s = |x: &J, k: &str| x[k].as_str().unwrap_or_default().to_string();
    v.as_array()
        .into_iter()
        .flatten()
        .map(|x| {
            let (name, kind, champion) = (s(x, "name"), s(x, "kind"), s(x, "champion"));
            let id = x["id"].as_u64().unwrap_or(0);
            Thing { find: format!("{name} {champion} {kind} {id}").to_lowercase(), id, name, group: s(x, "group"), kind, champion, bot: x["bot"].as_u64(), device: x["device"].as_bool().unwrap_or(false), leftover: x["leftover"].as_bool().unwrap_or(false) }
        })
        .collect()
}

pub struct Items {
    list: Vec<Thing>,
    loading: bool,
    error: Option<String>,
    /// The edit count the list was read at.
    seen: usize,
    filter: Entity<InputState>,
    group: &'static str,
    /// Cosmetics of one kind only (`Spray`).
    kind: Option<String>,
    champion: Option<u64>,
    scroll: UniformListScrollHandle,
    focus: FocusHandle,
    /// The row the arrow keys are on.
    at: Option<usize>,
    open: Option<(u64, bool, Option<i64>)>,
    form: Option<Entity<ThingForm>>,
}

impl Items {
    pub(super) fn filter_input(&self) -> Option<Entity<InputState>> {
        self.open.is_none().then(|| self.filter.clone())
    }

    pub(super) fn all(&self) -> &[Thing] {
        &self.list
    }

    pub(super) fn place(&self) -> Place {
        match self.open {
            Some((id, device, from)) => Place::Item { id, device, from },
            None => Place::Items,
        }
    }

    /// The page is one opened from a champion's.
    pub(super) fn of_champion_page(&self) -> bool {
        self.open.is_some_and(|o| o.2.is_some())
    }

    pub(super) fn name_of(&self, id: u64) -> Option<String> {
        self.list.iter().find(|t| t.id == id).map(|t| t.name.clone())
    }

    /// The rows the group, filters and search let through; words match in any order.
    fn shown(&self, hidden: bool, cx: &gpui::App) -> Vec<usize> {
        let q = self.filter.read(cx).value().to_lowercase();
        let words: Vec<&str> = q.split_whitespace().collect();
        let mut out: Vec<usize> = (0..self.list.len())
            .filter(|&i| {
                let t = &self.list[i];
                t.group == self.group && (hidden || !t.leftover) && self.champion.is_none_or(|c| t.bot == Some(c)) && self.kind.as_ref().is_none_or(|k| &t.kind == k) && words.iter().all(|w| t.find.contains(w))
            })
            .collect();
        // Names starting with what was typed first, then what belongs to a champion: the rest is of events.
        out.sort_by_key(|&i| {
            let t = &self.list[i];
            (!q.is_empty() && !t.name.to_lowercase().starts_with(q.trim()), t.champion.is_empty())
        });
        out
    }
}

/// The picture of a thing without one.
pub(super) fn thing_icon(group: &str) -> IconName {
    match group {
        "card" => IconName::CreditCard,
        "talent" => IconName::Sparkles,
        "ability" => IconName::Swords,
        "cosmetic" => IconName::Shirt,
        _ => IconName::Box,
    }
}

impl Studio {
    /// The view's state, made (and the catalog read) the first time it is needed; read again after edits.
    pub(super) fn items_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let edits = crate::backend::EDITS.load(std::sync::atomic::Ordering::SeqCst);
        match &mut self.items {
            Some(i) if i.loading || i.seen == edits => return,
            Some(i) => {
                i.loading = true;
                i.seen = edits;
            }
            None => {
                let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Search by name, champion or id"));
                cx.subscribe(&filter, |this, _, e: &InputEvent, cx| {
                    if matches!(e, InputEvent::Change) {
                        if let Some(i) = &mut this.items {
                            i.at = None;
                            i.scroll.scroll_to_item(0, ScrollStrategy::Top);
                        }
                        cx.notify();
                    }
                })
                .detach();
                self.items = Some(Items { list: Vec::new(), loading: true, error: None, seen: edits, filter, group: "card", kind: None, champion: None, scroll: UniformListScrollHandle::new(), focus: cx.focus_handle(), at: None, open: None, form: None });
            }
        }
        let backend = self.backend.clone();
        cx.spawn(async move |this, cx| {
            let r = match backend.call("mcts.open", json!({})).await {
                Ok(_) => backend.call("mcts.catalog", json!({})).await,
                Err(e) => Err(e),
            };
            let _ = this.update(cx, |this, cx| {
                if let Some(i) = &mut this.items {
                    i.loading = false;
                    match r {
                        Ok(r) => {
                            i.list = things(&r.json);
                            i.error = None;
                        }
                        Err(e) => i.error = Some(e),
                    }
                }
                this.sync_tab();
                cx.notify();
            });
        })
        .detach();
    }

    /// Show the list (`None`) or a page of the Items view.
    pub(super) fn show_item(&mut self, open: Option<(u64, bool, Option<i64>)>, window: &mut Window, cx: &mut Context<Self>) {
        self.items_view(window, cx);
        let same = self.items.as_ref().is_some_and(|i| i.open.map(|o| (o.0, o.1)) == open.map(|o| (o.0, o.1)));
        let form = open.filter(|_| !same).map(|(id, device, _)| self.thing_form(if device { "device" } else { "item" }, id, window, cx));
        let Some(i) = &mut self.items else { return };
        i.open = open;
        if !same {
            i.form = form;
        }
        cx.notify();
    }

    /// Dev: `items group|champion|search|open <…>`.
    pub(super) fn drive_items(&mut self, arg: &str, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        let (verb, rest) = arg.split_once(' ').unwrap_or((arg, ""));
        let i = self.items.as_mut().ok_or("the items are not shown")?;
        match verb {
            "group" => i.group = GROUPS.iter().find(|g| g.0 == rest).ok_or("no such group")?.0,
            "search" => {
                let (f, v) = (i.filter.clone(), rest.to_string());
                f.update(cx, |f, cx| f.set_value(v, window, cx));
            }
            "open" => {
                let t = i.list.iter().find(|t| t.name.eq_ignore_ascii_case(rest)).ok_or("no such item")?;
                let place = Place::Item { id: t.id, device: t.device, from: None };
                self.visit(place, window, cx);
            }
            _ => return Err("items group|search|open".into()),
        }
        cx.notify();
        Ok(())
    }

    fn step_item(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if e.keystroke.modifiers.modified() {
            return;
        }
        let Some(i) = &self.items else { return };
        let shown = i.shown(self.prefs.show_hidden, cx);
        let Some(last) = shown.len().checked_sub(1) else { return };
        let at = match (e.keystroke.key.as_str(), i.at) {
            ("up", at) => at.unwrap_or(0).saturating_sub(1),
            ("down", None) | ("home", _) => 0,
            ("down", Some(a)) => (a + 1).min(last),
            ("pageup", at) => at.unwrap_or(0).saturating_sub(10),
            ("pagedown", at) => (at.unwrap_or(0) + 10).min(last),
            ("end", _) => last,
            ("enter" | "space", at) => {
                let t = &i.list[shown[at.unwrap_or(0).min(last)]];
                let place = Place::Item { id: t.id, device: t.device, from: None };
                window.prevent_default();
                cx.stop_propagation();
                self.visit(place, window, cx);
                return;
            }
            _ => return,
        };
        window.prevent_default();
        cx.stop_propagation();
        if let Some(i) = &mut self.items {
            i.at = Some(at);
            i.scroll.scroll_to_item(at, ScrollStrategy::Center);
        }
        cx.notify();
    }

    /// One thing in a list: its picture, name, what it is, its id.
    pub(super) fn thing_row(&mut self, k: usize, t: &Thing, from: Option<i64>, marked: bool, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let picture = self.thumb(&format!("item:{}", t.id), cx);
        let about = match (from.is_none() && !t.champion.is_empty(), t.kind.is_empty()) {
            (true, false) => format!("{} · {}", t.champion, t.kind),
            (true, true) => t.champion.clone(),
            _ => t.kind.clone(),
        };
        let place = Place::Item { id: t.id, device: t.device, from };
        let row = h_flex()
            .id(SharedString::from(format!("thing-{}", t.id)))
            .relative()
            .w_full()
            .gap_3()
            .px_3()
            .py_1p5()
            .rounded_md()
            .when(marked, |d| d.bg(theme.list_active))
            .child(ui::picture(picture, 40.0, 40.0, thing_icon(&t.group), &theme))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(div().text_sm().font_weight(gpui::FontWeight::MEDIUM).overflow_hidden().text_ellipsis().whitespace_nowrap().child(t.name.clone()))
                    .child(div().text_xs().text_color(theme.muted_foreground).overflow_hidden().text_ellipsis().whitespace_nowrap().child(about)),
            )
            .child(div().flex_none().text_xs().font_family(ui::mono()).text_color(theme.muted_foreground).child(t.id.to_string()))
            .child(Icon::new(IconName::ChevronRight).small().text_color(theme.muted_foreground))
            .child(crate::driver::probe(format!("thing-{k}")));
        ui::clickable(row, &theme, cx, move |this: &mut Studio, window, cx| this.visit(place.clone(), window, cx)).into_any_element()
    }

    fn render_item_rows(&mut self, range: std::ops::Range<usize>, _: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(i) = &self.items else { return Vec::new() };
        let shown = i.shown(self.prefs.show_hidden, cx);
        let rows: Vec<(usize, Thing)> = range.filter_map(|k| Some((k, i.list.get(*shown.get(k)?)?.clone()))).collect();
        let at = i.at;
        rows.into_iter().map(|(k, t)| self.thing_row(k, &t, None, at == Some(k), cx)).collect()
    }

    pub(super) fn render_items(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.items_view(window, cx);
        self.champions_view(window, cx);
        if self.items.as_ref().is_some_and(|i| i.open.is_some()) {
            return self.render_item(cx);
        }
        let theme = cx.theme().clone();
        let i = self.items.as_ref().expect("made above");
        let shown = i.shown(self.prefs.show_hidden, cx).len();
        let hidden = i.list.iter().filter(|t| t.leftover && t.group == i.group && i.champion.is_none_or(|c| t.bot == Some(c)) && i.kind.as_ref().is_none_or(|k| &t.kind == k)).count();
        let me = cx.entity().downgrade();
        let mut chips = h_flex().gap_1().flex_wrap();
        for (g, label) in GROUPS {
            chips = chips.child(
                div()
                    .relative()
                    .child(Button::new(SharedString::from(format!("group-{g}"))).small().ghost().selected(i.group == g).label(label).on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(i) = &mut this.items {
                            (i.group, i.kind, i.at) = (g, None, None);
                            i.scroll.scroll_to_item(0, ScrollStrategy::Top);
                        }
                        cx.notify();
                    })))
                    .child(crate::driver::probe(format!("group-{g}"))),
            );
        }
        let champions: Vec<(u64, String)> = self.champions.as_ref().map(|c| c.all().iter().filter(|c| self.prefs.show_hidden || !c.hidden).map(|c| (c.id, c.name.clone())).collect()).unwrap_or_default();
        let champion = i.champion.and_then(|c| champions.iter().find(|x| x.0 == c)).map(|c| c.1.clone()).unwrap_or_else(|| "Every champion".into());
        let by_champion = {
            let me = me.clone();
            Button::new("items-champion").small().outline().label(champion).dropdown_caret(true).dropdown_menu(move |menu, _, _| {
                let pick = |id: Option<u64>, label: String| {
                    let me = me.clone();
                    PopupMenuItem::new(label).on_click(move |_, _, cx| {
                        let _ = me.update(cx, |this, cx| {
                            if let Some(i) = &mut this.items {
                                (i.champion, i.at) = (id, None);
                            }
                            cx.notify();
                        });
                    })
                };
                champions.iter().fold(menu.scrollable(true).max_h(px(420.0)).item(pick(None, "Every champion".into())).separator(), |m, (id, name)| m.item(pick(Some(*id), name.clone())))
            })
        };
        // Cosmetics are of many kinds: one at a time when asked.
        let by_kind = (i.group == "cosmetic").then(|| {
            let mut kinds: Vec<String> = i.list.iter().filter(|t| t.group == "cosmetic").map(|t| t.kind.clone()).collect();
            kinds.sort();
            kinds.dedup();
            let me = me.clone();
            Button::new("items-kind").small().outline().label(i.kind.clone().unwrap_or_else(|| "Every kind".into())).dropdown_caret(true).dropdown_menu(move |menu, _, _| {
                let pick = |kind: Option<String>| {
                    let me = me.clone();
                    PopupMenuItem::new(kind.clone().unwrap_or_else(|| "Every kind".into())).on_click(move |_, _, cx| {
                        let kind = kind.clone();
                        let _ = me.update(cx, |this, cx| {
                            if let Some(i) = &mut this.items {
                                (i.kind, i.at) = (kind, None);
                            }
                            cx.notify();
                        });
                    })
                };
                kinds.iter().fold(menu.scrollable(true).max_h(px(420.0)).item(pick(None)).separator(), |m, k| m.item(pick(Some(k.clone()))))
            })
        });
        let (kind, what) = match i.group {
            "card" => (Some(wizard::Kind::Card), "New card…"),
            "ability" | "talent" => (Some(wizard::Kind::Ability), "New ability…"),
            "cosmetic" => (Some(wizard::Kind::Cosmetic), "New cosmetic…"),
            _ => (None, "Create…"),
        };
        let new = Button::new("items-new").small().icon(Icon::new(IconName::Plus)).label(what).on_click(cx.listener(move |this, _, window, cx| this.open_wizard(kind, None, window, cx)));
        let tools = h_flex()
            .flex_none()
            .flex_wrap()
            .gap_2()
            .pb_3()
            .child(div().relative().w(px(280.0)).child(Input::new(&i.filter).small().cleanable(true).prefix(Icon::new(IconName::Search).small().text_color(theme.muted_foreground))).child(crate::driver::probe("items-search")))
            .child(by_champion)
            .children(by_kind)
            .children(self.hidden_switch(hidden, cx))
            .child(div().flex_1())
            .child(div().text_xs().text_color(theme.muted_foreground).child(format!("{shown} shown")));
        let (focus, scroll) = (i.focus.clone(), i.scroll.clone());
        let body: AnyElement = if let Some(e) = &i.error {
            ui::error("The items could not be read", ui::explain_error(e), &theme)
                .child(Button::new("items-retry").small().icon(Icon::new(IconName::RefreshCw)).label("Try again").on_click(cx.listener(|this, _, _, cx| {
                    this.items = None;
                    cx.notify();
                })))
                .into_any_element()
        } else if i.list.is_empty() {
            ui::loading("Reading the items…", &theme).into_any_element()
        } else if shown == 0 {
            ui::empty(IconName::Search, "Nothing matches", "Try another word, another champion, or one of the other groups above.", &theme).into_any_element()
        } else {
            uniform_list("item-rows", shown, cx.processor(Self::render_item_rows)).track_scroll(&scroll).size_full().into_any_element()
        };
        ui::page()
            .size_full()
            .child(ui::page_title("Items & cards", "Damage, cooldowns, names, descriptions and pictures: open one to change it.", new, &theme))
            .child(chips.pb_2())
            .child(tools)
            .child(
                div()
                    .id("item-list")
                    .track_focus(&focus)
                    .tab_index(0)
                    .flex_1()
                    .min_h_0()
                    .pb_2()
                    .rounded_md()
                    .border_1()
                    .border_color(gpui::transparent_black())
                    .focus_visible(|s| s.border_color(theme.ring))
                    .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| this.step_item(e, window, cx)))
                    .child(body),
            )
            .into_any_element()
    }

    fn render_item(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let Some((i, (id, device, from), form)) = self.items.as_ref().and_then(|i| Some((i, i.open?, i.form.clone()?))) else { return div().into_any_element() };
        let thing = i.list.iter().find(|t| t.id == id).cloned();
        let (name, detail, champion, row) = {
            let f = form.read(cx);
            (f.text("name"), f.text("detail"), f.text("champion"), f.row())
        };
        let name = Some(name).filter(|n| !n.is_empty()).or_else(|| thing.as_ref().map(|t| t.name.clone())).unwrap_or_else(|| format!("Item {id}"));
        let facts: Vec<String> = [detail, champion.clone()].into_iter().filter(|s| !s.is_empty()).collect();
        let key = format!("item:{id}");
        let image = self.thumb(&key, cx);
        let has_picture = image.is_some();
        let icon = thing_icon(thing.as_ref().map(|t| t.group.as_str()).unwrap_or(""));
        let back = match from {
            Some(_) => format!("Back to {}", if champion.is_empty() { "the champion" } else { &champion }),
            None => "All items & cards".to_string(),
        };
        let tab = match thing.as_ref().map(|t| t.group.as_str()) {
            Some("card" | "talent") => ChampTab::Cards,
            _ => ChampTab::Abilities,
        };
        let copy = match thing.as_ref().map(|t| t.group.as_str()) {
            Some("card") => Some((wizard::Kind::Card, "New card like this…")),
            Some("ability" | "talent") => Some((wizard::Kind::Ability, "New ability like this…")),
            _ => None,
        };
        let copy_name = name.clone();
        let actions = h_flex()
            .flex_none()
            .flex_wrap()
            .gap_2()
            .when(has_picture, |d| {
                d.child(div().relative().child(Button::new("item-picture").small().ghost().icon(Icon::new(IconName::Image)).label("Change its picture").tooltip("Opens the picture in the game files: Replace… puts your own there").on_click(cx.listener(move |this, _, window, cx| match this.thumb_place(&key) {
                    Some(place) => this.visit(place, window, cx),
                    None => this.no_picture(cx),
                }))).child(crate::driver::probe("item-picture")))
            })
            .when_some(copy, |d, (kind, label)| d.child(Button::new("item-copy").small().ghost().icon(Icon::new(IconName::Copy)).label(label).tooltip("A new one that starts as a copy of this").on_click(cx.listener(move |this, _, window, cx| this.open_wizard_with(None, Some(true), Some((kind, id, copy_name.clone())), window, cx)))))
            .when_some(row, |d, (table, row)| {
                d.child(div().relative().child(Button::new("item-row").small().ghost().icon(Icon::new(IconName::Table)).label("Open in the data table").tooltip("Its row, with every other field").on_click(cx.listener(move |this, _, window, cx| {
                    this.visit(Place::Assembly { file: "assembly".into(), path: Vec::new(), table: Some(table.clone()), row: Some(row) }, window, cx);
                }))).child(crate::driver::probe("item-row")))
            });
        div()
            .id("item-page")
            .size_full()
            .overflow_y_scroll()
            .child(
                ui::page()
                    .pb_8()
                    .child(ui::back_link(back, &theme, cx, move |this: &mut Studio, window, cx| match from {
                        Some(bot) => this.visit(Place::Champions(Some(bot), tab), window, cx),
                        None => this.visit(Place::Items, window, cx),
                    }))
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap_4()
                            .pt_3()
                            .pb_5()
                            .child(ui::picture(image, 64.0, 64.0, icon, &theme))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w(px(220.0))
                                    .gap_0p5()
                                    .child(div().text_2xl().font_weight(gpui::FontWeight::BOLD).child(name))
                                    .child(h_flex().gap_2().text_sm().text_color(theme.muted_foreground).child(facts.join(" · ")).child(div().text_xs().font_family(ui::mono()).child(format!("{} {id}", if device { "device" } else { "item" })))),
                            )
                            .child(actions),
                    )
                    .child(form),
            )
            .into_any_element()
    }

    /// The switch over a list that leaves `n` hidden things out: the same one everywhere, remembered.
    pub(super) fn hidden_switch(&self, n: usize, cx: &mut Context<Self>) -> Option<gpui::Div> {
        (n > 0).then(|| {
            div()
                .relative()
                .flex_none()
                .child(Checkbox::new("show-hidden").label(format!("Hidden & unreleased ({n})")).tooltip("What the game does not show: unreleased, test and removed ones").checked(self.prefs.show_hidden).on_click(cx.listener(|this, v: &bool, _, cx| this.set_show_hidden(*v, cx))))
                .child(crate::driver::probe("show-hidden"))
        })
    }

    pub(super) fn set_show_hidden(&mut self, on: bool, cx: &mut Context<Self>) {
        self.prefs.show_hidden = on;
        self.prefs.save();
        if let Some(i) = &mut self.items {
            i.at = None;
        }
        self.set_status(if on { "Hidden and unreleased content is listed too" } else { "Hidden and unreleased content is left out" }, cx);
        cx.notify();
    }

    /// How many things of a champion in `groups` its page leaves out unless hidden ones are asked for.
    pub(super) fn hidden_things(&self, bot: u64, groups: &[&str]) -> usize {
        self.items.as_ref().map(|i| i.list.iter().filter(|t| t.bot == Some(bot) && t.leftover && groups.contains(&t.group.as_str())).count()).unwrap_or(0)
    }

    /// The things of a champion in `groups`, as its page lists them.
    pub(super) fn champion_things(&self, bot: u64, groups: &[&str]) -> Option<Vec<Thing>> {
        let i = self.items.as_ref().filter(|i| !i.list.is_empty() || i.error.is_some())?;
        Some(i.list.iter().filter(|t| t.bot == Some(bot) && (self.prefs.show_hidden || !t.leftover) && groups.contains(&t.group.as_str())).cloned().collect())
    }

    /// The view the side menu shows as the current one.
    pub(super) fn nav_view(&self) -> View {
        match self.view {
            View::Items if self.items.as_ref().is_some_and(|i| i.of_champion_page()) => View::Champions,
            v => v,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_rows() {
        let t = things(&json!([{ "id": 12213, "name": "Blast Shower", "group": "card", "kind": "Card · Ability 1", "champion": "Cassie", "bot": 2092, "device": true, "leftover": false }]));
        assert_eq!((t[0].id, t[0].bot, t[0].device), (12213, Some(2092), true));
        assert!(["blast", "cassie", "ability 1", "12213"].iter().all(|w| t[0].find.contains(w)));
    }
}
