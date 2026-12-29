//! The short form of a card, ability, item or champion (`mcts.thing`): its
//! texts and the numbers people change, by their names in game, then every
//! field of its row. A field is written when it is left or on Enter, like the
//! inspector's; edits made anywhere (Undo, the data tables) show at once.

use std::collections::HashMap;

use gpui::{div, prelude::*, px, AnyElement, Context, Entity, SharedString, Subscription, WeakEntity, Window};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_component::{h_flex, v_flex, ActiveTheme, Icon, Sizable};
use gpui_kit_assets::IconName;
use serde_json::{json, Value as J};

use super::{ui, Studio, Tone};
use crate::backend::{Backend, EDITS};

/// Fields kept from sight until "All fields": the ones an edit there breaks the row with.
const LOCKED: [&str; 3] = ["DEVICE_ID", "ITEM_ID", "BOT_ID"];

enum Field {
    Line(Entity<InputState>),
    Text(Entity<TextareaState>),
}

/// What an input writes: a field of a row, or a message.
#[derive(Clone)]
enum Target {
    Row { path: J, field: String, label: String },
    Message { id: u64, label: String },
}

struct Slot {
    field: Field,
    /// The text the game data has now.
    now: String,
    error: Option<String>,
    target: Target,
    _sub: Subscription,
}

pub struct ThingForm {
    backend: Backend,
    studio: WeakEntity<Studio>,
    kind: &'static str,
    pub id: u64,
    data: Option<J>,
    error: Option<String>,
    loading: bool,
    seen: usize,
    /// The data changed: the inputs take its texts at the next frame.
    stale: bool,
    slots: HashMap<String, Slot>,
    all: bool,
}

/// A value as it is typed: `0.2`, not the `0.20000000298…` a single holds.
pub fn number_text(v: &J) -> String {
    match v {
        J::String(s) => s.clone(),
        J::Number(n) => match (n.as_i64(), n.as_f64()) {
            (Some(i), _) => i.to_string(),
            (None, Some(f)) if (f as f32) as f64 == f => (f as f32).to_string(),
            (None, Some(f)) => f.to_string(),
            _ => n.to_string(),
        },
        J::Null => String::new(),
        v => v.to_string(),
    }
}

/// `BASE_MANA_REGEN` → `Base mana regen`.
pub fn field_words(field: &str) -> String {
    let words = field.trim_end_matches("_MSG_ID").trim_end_matches("_VALUE_ID").replace('_', " ").to_lowercase();
    let mut c = words.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

impl ThingForm {
    pub fn new(backend: Backend, studio: WeakEntity<Studio>, kind: &'static str, id: u64, cx: &mut Context<Self>) -> ThingForm {
        let mut f = ThingForm { backend, studio, kind, id, data: None, error: None, loading: false, seen: 0, stale: false, slots: HashMap::new(), all: false };
        f.load(cx);
        f
    }

    pub fn text(&self, key: &str) -> String {
        self.data.as_ref().and_then(|d| d[key].as_str()).unwrap_or_default().to_string()
    }

    /// The row's table and number, once read.
    pub fn row(&self) -> Option<(String, usize)> {
        let d = self.data.as_ref()?;
        Some((d["table"].as_str()?.to_string(), d["row"].as_u64()? as usize))
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        self.loading = true;
        self.seen = EDITS.load(std::sync::atomic::Ordering::SeqCst);
        let backend = self.backend.clone();
        let params = json!({ "kind": self.kind, "id": self.id });
        cx.spawn(async move |this, cx| {
            let r = match backend.call("mcts.open", json!({})).await {
                Ok(_) => backend.call("mcts.thing", params).await,
                Err(e) => Err(e),
            };
            let _ = this.update(cx, |this, cx| {
                this.loading = false;
                match r {
                    Ok(r) => {
                        this.data = Some(r.json);
                        this.error = None;
                        this.stale = true;
                    }
                    Err(e) => this.error = Some(e),
                }
                cx.notify();
                // The page around it shows its name.
                let studio = this.studio.clone();
                cx.defer(move |cx| {
                    let _ = studio.update(cx, |s, cx| {
                        s.sync_tab();
                        cx.notify();
                    });
                });
            });
        })
        .detach();
    }

    /// The inputs of what is shown: made, or given the text the data has now.
    /// One being typed in keeps what was typed.
    fn sync_slots(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.data.clone().filter(|_| std::mem::take(&mut self.stale)) else { return };
        let mut wanted: Vec<(String, String, Target, bool)> = Vec::new();
        for t in d["texts"].as_array().into_iter().flatten() {
            let (id, label) = (t["msg"].as_u64().unwrap_or(0), t["label"].as_str().unwrap_or_default().to_string());
            wanted.push((format!("text-{id}"), t["text"].as_str().unwrap_or_default().to_string(), Target::Message { id, label: label.clone() }, label != "Name"));
        }
        for f in d["groups"].as_array().into_iter().flatten().flat_map(|g| g["fields"].as_array().into_iter().flatten()) {
            let field = f["field"].as_str().unwrap_or_default().to_string();
            wanted.push((format!("{}{field}", f["path"]), number_text(&f["value"]), Target::Row { path: f["path"].clone(), field, label: f["label"].as_str().unwrap_or_default().to_string() }, false));
        }
        if self.all {
            let path = json!([[d["table"], d["row"]]]);
            for f in d["all"].as_array().into_iter().flatten().filter(|f| !f["value"].is_object()) {
                let field = f["field"].as_str().unwrap_or_default().to_string();
                wanted.push((format!("all-{field}"), number_text(&f["value"]), Target::Row { path: path.clone(), label: field_words(&field), field }, false));
            }
        }
        self.slots.retain(|k, _| wanted.iter().any(|w| &w.0 == k));
        for (key, now, target, long) in wanted {
            if let Some(s) = self.slots.get_mut(&key) {
                s.target = target;
                if s.now != now {
                    let was = std::mem::replace(&mut s.now, now.clone());
                    s.error = None;
                    match &s.field {
                        Field::Line(i) if i.read(cx).value() == was.as_str() => i.update(cx, |i, cx| i.set_value(now, window, cx)),
                        Field::Text(i) if i.read(cx).value() == was.as_str() => i.update(cx, |i, cx| i.set_value(now, window, cx)),
                        _ => {}
                    }
                }
                continue;
            }
            let k = key.clone();
            let on = move |this: &mut Self, e: &InputEvent, cx: &mut Context<Self>| {
                if matches!(e, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    this.write(&k, cx);
                }
            };
            let slot = if long {
                let i = cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 8).default_value(now.clone()));
                // Enter is a new line in a long text: it is written when it is left.
                let _sub = cx.subscribe(&i, move |this, _, e: &InputEvent, cx| {
                    if matches!(e, InputEvent::Blur) {
                        on(this, e, cx)
                    }
                });
                Slot { field: Field::Text(i), now, error: None, target, _sub }
            } else {
                let i = cx.new(|cx| InputState::new(window, cx).default_value(now.clone()));
                let _sub = cx.subscribe(&i, move |this, _, e: &InputEvent, cx| on(this, e, cx));
                Slot { field: Field::Line(i), now, error: None, target, _sub }
            };
            self.slots.insert(key, slot);
        }
    }

    /// Write one input's text, when it was changed.
    fn write(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(s) = self.slots.get_mut(key) else { return };
        let text = match &s.field {
            Field::Line(i) => i.read(cx).value().to_string(),
            Field::Text(i) => i.read(cx).value().to_string(),
        };
        if text == s.now {
            s.error = None;
            cx.notify();
            return;
        }
        let (method, params, label) = match s.target.clone() {
            Target::Row { path, field, label } => ("mcts.set", json!({ "doc": "assembly", "path": path, "field": field, "text": text.trim() }), label),
            Target::Message { id, label } => ("mcts.setMessage", json!({ "lang": "INT", "id": id, "text": text }), label),
        };
        // Leaving the input and Enter both ask: once is enough.
        let was = std::mem::replace(&mut s.now, text);
        let call = self.backend.call(method, params);
        let key = key.to_string();
        cx.spawn(async move |this, cx| {
            let r = call.await;
            let _ = this.update(cx, |this, cx| {
                match r {
                    Ok(r) => {
                        let studio = this.studio.clone();
                        cx.defer(move |cx| {
                            let _ = studio.update(cx, |s, cx| s.data_edited(&r.json, format!("Changed: {label}"), cx));
                        });
                    }
                    Err(e) => {
                        if let Some(s) = this.slots.get_mut(&key) {
                            s.now = was;
                            s.error = Some(if e.contains("is not a valid") { "A number goes here, such as 12 or 0.5".into() } else { ui::explain_error(&e) });
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn render_slot(&self, key: &str, label: String, hint: String, unit: String, theme: &gpui_component::Theme) -> Option<AnyElement> {
        let s = self.slots.get(key)?;
        let field = match &s.field {
            Field::Line(i) => i.clone(),
            Field::Text(i) => {
                return Some(
                    v_flex()
                        .gap_1()
                        .child(div().text_sm().child(label))
                        .child(Textarea::new(i))
                        .when_some(s.error.clone(), |d, e| d.child(div().text_xs().text_color(theme.danger).child(e)))
                        .into_any_element(),
                )
            }
        };
        let wide = matches!(s.target, Target::Message { .. });
        Some(
            v_flex()
                .gap_0p5()
                .child(
                    h_flex()
                        .gap_3()
                        .child(v_flex().w(px(240.0)).flex_none().child(div().text_sm().child(label)).when(!hint.is_empty(), |d| d.child(ui::hint(hint, theme))))
                        .child(if wide { div().flex_1().min_w_0() } else { div().w(px(150.0)).flex_none() }.relative().child(Input::new(&field).small()).child(crate::driver::probe(format!("field-{key}"))))
                        .when(!unit.is_empty(), |d| d.child(div().text_sm().text_color(theme.muted_foreground).child(unit))),
                )
                .when_some(s.error.clone(), |d, e| d.child(div().pl(px(252.0)).text_xs().text_color(theme.danger).child(e)))
                .into_any_element(),
        )
    }
}

impl Render for ThingForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.seen != EDITS.load(std::sync::atomic::Ordering::SeqCst) {
            self.load(cx);
        }
        self.sync_slots(window, cx);
        let theme = cx.theme().clone();
        let Some(d) = self.data.clone() else {
            return match &self.error {
                Some(e) => ui::error("This could not be read", ui::explain_error(e), &theme).into_any_element(),
                None => div().h(px(120.0)).child(ui::loading("Reading…", &theme)).into_any_element(),
            };
        };
        let group = |title: String, hint: String| {
            v_flex()
                .gap_3()
                .p_4()
                .rounded_lg()
                .border_1()
                .border_color(theme.border)
                .bg(theme.sidebar)
                .child(v_flex().gap_0p5().child(div().text_sm().font_weight(gpui::FontWeight::SEMIBOLD).child(title)).when(!hint.is_empty(), |d| d.child(ui::hint(hint, &theme))))
        };
        let str_of = |v: &J, k: &str| v[k].as_str().unwrap_or_default().to_string();
        let mut body = v_flex().w_full().max_w(px(760.0)).gap_4();
        for g in d["groups"].as_array().into_iter().flatten() {
            let mut el = group(str_of(g, "title"), str_of(g, "hint"));
            for f in g["fields"].as_array().into_iter().flatten() {
                el = el.children(self.render_slot(&format!("{}{}", f["path"], str_of(f, "field")), str_of(f, "label"), str_of(f, "hint"), str_of(f, "unit"), &theme));
            }
            body = body.child(el);
        }
        let texts: Vec<AnyElement> = d["texts"].as_array().into_iter().flatten().filter_map(|t| self.render_slot(&format!("text-{}", t["msg"]), str_of(t, "label"), String::new(), String::new(), &theme)).collect();
        if !texts.is_empty() {
            body = body.child(group("Texts".into(), "In English. The other languages are in All data tables, one file each.".into()).children(texts));
        }
        let all = self.all;
        let fold = h_flex().id("all-fields").relative().gap_2().px_2().py_1().rounded_md().text_sm().child(Icon::new(if all { IconName::ChevronDown } else { IconName::ChevronRight }).small().text_color(theme.muted_foreground)).child("All fields").child(crate::driver::probe("all-fields"));
        body = body.child(h_flex().child(ui::clickable(fold, &theme, cx, |this: &mut Self, _, cx| {
            this.all = !this.all;
            this.stale = true;
            cx.notify();
        })));
        if all {
            let mut rows = group("Every field of its row".into(), "As the game stores them. A wrong value here can break it: Undo takes it back.".into());
            for f in d["all"].as_array().into_iter().flatten() {
                let field = str_of(f, "field");
                if let Some(n) = f["value"]["rows"].as_u64() {
                    let place = self.row().map(|(table, row)| super::Place::Assembly { file: "assembly".into(), path: vec![(table, row)], table: Some(field.clone()), row: None });
                    let studio = self.studio.clone();
                    rows = rows.child(
                        h_flex().gap_3().child(div().w(px(240.0)).flex_none().text_sm().child(super::assembly::friendly_table(&field).map(str::to_string).unwrap_or_else(|| field_words(field.trim_start_matches("DATA_SET_"))))).child(
                            Button::new(SharedString::from(format!("rows-{field}"))).xsmall().ghost().label(format!("{n} row{}", if n == 1 { "" } else { "s" })).icon(Icon::new(IconName::ArrowUpRight)).tooltip("Open them in the data tables").on_click(move |_, window, cx| {
                                let Some(place) = place.clone() else { return };
                                let _ = studio.update(cx, |s, cx| s.visit(place, window, cx));
                            }),
                        ),
                    );
                    continue;
                }
                if LOCKED.contains(&field.as_str()) {
                    rows = rows.child(h_flex().gap_3().child(div().w(px(240.0)).flex_none().text_sm().child(field_words(&field))).child(div().text_sm().font_family(ui::mono()).text_color(theme.muted_foreground).child(number_text(&f["value"]))));
                    continue;
                }
                rows = rows.children(self.render_slot(&format!("all-{field}"), field_words(&field), String::new(), str_of(f, "text").chars().take(60).collect(), &theme));
            }
            body = body.child(rows);
        }
        body.into_any_element()
    }
}

impl Studio {
    /// Game data was edited outside the data tables: they and the mod's state follow.
    pub(super) fn data_edited(&mut self, status: &J, what: String, cx: &mut Context<Self>) {
        self.last_undo_was_assembly = true;
        self.last_undo_was_wwise = false;
        if let Some(a) = &self.assembly {
            a.update(cx, |a, cx| a.edited_elsewhere(status, cx));
        }
        self.set_status(what, cx);
    }

    /// Where a row's numbers and texts are edited, for `kind` (`device`, `item`, `bot`).
    pub(super) fn thing_form(&mut self, kind: &'static str, id: u64, window: &mut Window, cx: &mut Context<Self>) -> Entity<ThingForm> {
        // Undo and the count of changes read the data tables' state.
        self.assembly_view(window, cx);
        let (backend, me) = (self.backend.clone(), cx.entity().downgrade());
        cx.new(|cx| ThingForm::new(backend, me, kind, id, cx))
    }

    /// Go to a place and remember it: what every link does.
    pub(super) fn visit(&mut self, place: super::Place, window: &mut Window, cx: &mut Context<Self>) {
        self.palette = None;
        self.record(place.clone());
        self.go(place, window, cx);
    }

    /// Where a changed file of the mod is edited: its table, sounds, map or package.
    pub(super) fn open_changed(&mut self, path: String, doc: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let place = if let Some(file) = doc {
            super::Place::Assembly { file, path: Vec::new(), table: None, row: None }
        } else if path.to_ascii_lowercase().ends_with(".pck") {
            super::Place::Audio(Some(path))
        } else if self.packages.iter().any(|p| p.map && super::project::same_path(&p.path, &path)) {
            super::Place::Map { path, level: None, export: None, view: "scene".into(), sequence: None, matinee: None }
        } else {
            let path = self.packages.iter().find(|p| super::project::same_path(&p.path, &path)).map(|p| p.path.clone()).unwrap_or(path);
            super::Place::package(path, None)
        };
        self.visit(place, window, cx);
    }

    pub(super) fn no_picture(&mut self, cx: &mut Context<Self>) {
        self.toast(Tone::Info, "It has no picture of its own in this game folder", cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_as_typed() {
        assert_eq!(number_text(&json!(0.20000000298023224)), "0.2");
        assert_eq!(number_text(&json!(450.0)), "450");
        assert_eq!(number_text(&json!(-3)), "-3");
        assert_eq!(number_text(&json!("y")), "y");
        assert_eq!(field_words("BASE_MANA_REGEN"), "Base mana regen");
        assert_eq!(field_words("NAME_MSG_ID"), "Name");
    }
}
