//! **Find and replace in the game's texts**: one string replaced by another in
//! every message of the language files (a champion's name in its hundreds of
//! lines, tooltips, voice line captions), previewed first
//! (`mcts.findText`), then done as one undo step per language
//! (`mcts.replaceText`).

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{div, prelude::*, px, App, Context, Window};
use gpui_component::button::Button;
use gpui_component::checkbox::Checkbox;
use gpui_component::{h_flex, v_flex, ActiveTheme, Disableable, Sizable, WindowExt};
use serde_json::{json, Value as J};

use super::Assembly;
use crate::studio::dialogs::{field, focus_once, footer_with_reason, new_input};
use crate::studio::Tone;

/// The dialog's switches.
#[derive(Clone, Copy, Default)]
struct Options {
    match_case: bool,
    whole_words: bool,
    english_only: bool,
}

impl Assembly {
    pub(crate) fn find_replace_texts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = new_input(window, cx, "", "Text to find, for example a champion's name");
        let with = new_input(window, cx, "", "Replace with");
        let opts = Rc::new(RefCell::new(Options::default()));
        let found: Rc<RefCell<Option<J>>> = Rc::new(RefCell::new(None));
        let me = cx.entity().downgrade();
        let focus = focus_once(&query);
        let english = self.languages().into_iter().find(|l| l.to_ascii_uppercase().contains("INT"));
        window.open_dialog(cx, move |dialog, window, cx| {
            focus(window, cx);
            let theme = cx.theme().clone();
            let (q, w) = (query.read(cx).value().to_string(), with.read(cx).value().to_string());
            let o = *opts.borrow();
            let params = json!({
                "find": q,
                "replace": w,
                "matchCase": o.match_case,
                "wholeWords": o.whole_words,
                "langs": if o.english_only { english.clone().map(|l| json!([l])).unwrap_or(J::Null) } else { J::Null },
            });
            let run = {
                let (me, found) = (me.clone(), found.clone());
                move |apply: bool, params: J, cx: &mut App| {
                    let (me2, found) = (me.clone(), found.clone());
                    let call = match me.upgrade() {
                        Some(a) => a.read(cx).backend.call(if apply { "mcts.replaceText" } else { "mcts.findText" }, params),
                        None => return,
                    };
                    cx.spawn(async move |cx| {
                        let r = call.await;
                        cx.update(|cx| {
                            let _ = me2.update(cx, |this, cx| match r {
                                Ok(r) => {
                                    if apply {
                                        let n = r.json["texts"].as_u64().unwrap_or(0);
                                        let langs: Vec<String> = r.json["langs"].as_object().map(|m| m.keys().cloned().collect()).unwrap_or_default();
                                        for l in langs {
                                            this.refresh_doc(l, cx);
                                        }
                                        this.reload_rows(cx);
                                        this.toast(Tone::Success, format!("Replaced in {n} text{} (Undo takes it back)", if n == 1 { "" } else { "s" }), cx);
                                    }
                                    *found.borrow_mut() = Some(r.json);
                                    cx.notify();
                                }
                                Err(e) => this.toast(Tone::Error, format!("Find and replace: {e}"), cx),
                            });
                            cx.refresh_windows();
                        });
                    })
                    .detach();
                }
            };
            let run = Rc::new(run);
            let mut list = v_flex().gap_0p5();
            let mut count = 0;
            let mut per_lang = String::new();
            if let Some(f) = found.borrow().as_ref() {
                count = f["texts"].as_u64().unwrap_or(0) as usize;
                per_lang = f["langs"].as_object().map(|m| m.iter().map(|(k, v)| format!("{k} {v}")).collect::<Vec<_>>().join(", ")).unwrap_or_default();
                for m in f["samples"].as_array().into_iter().flatten() {
                    list = list.child(
                        v_flex()
                            .text_xs()
                            .py_0p5()
                            .border_b_1()
                            .border_color(theme.border)
                            .child(div().text_color(theme.muted_foreground).child(format!("{} · {} {}", m["lang"].as_str().unwrap_or(""), m["id"], m["name"].as_str().unwrap_or(""))))
                            .child(div().whitespace_normal().child(m["after"].as_str().unwrap_or("").to_string())),
                    );
                }
            }
            let check = |id: &'static str, label: &'static str, on: bool, set: fn(&mut Options, bool)| {
                let (opts, found) = (opts.clone(), found.clone());
                Checkbox::new(id).label(label).checked(on).on_click(move |v, window, _| {
                    set(&mut opts.borrow_mut(), *v);
                    *found.borrow_mut() = None;
                    window.refresh();
                })
            };
            let (r1, r2) = (run.clone(), run.clone());
            let (p1, p2) = (params.clone(), params.clone());
            let empty = q.is_empty();
            dialog
                .title("Find and replace in the game's texts")
                .w(px(760.0))
                .max_w(window.viewport_size().width * 0.94)
                .child(
                    v_flex()
                        .gap_2()
                        .child(div().text_sm().text_color(theme.muted_foreground).child("Every message of the language files: names, descriptions, tooltips, voice line captions. One undo step per language."))
                        .child(field("Find", &query, cx))
                        .child(field("Replace with", &with, cx))
                        .child(
                            h_flex()
                                .gap_4()
                                .flex_wrap()
                                .child(check("txt-case", "Match case", o.match_case, |o, v| o.match_case = v))
                                .child(check("txt-words", "Whole words only", o.whole_words, |o, v| o.whole_words = v))
                                .child(check("txt-english", "English only", o.english_only, |o, v| o.english_only = v)),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .child(Button::new("txt-preview").small().label("Preview").disabled(empty).when(empty, |b| b.tooltip("Enter text to find above first")).on_click(move |_, _, cx| r1(false, p1.clone(), cx)))
                                .child(div().text_xs().text_color(theme.muted_foreground).child(if found.borrow().is_some() {
                                    format!("{count} text{} change{} ({per_lang}); the first {} below", if count == 1 { "" } else { "s" }, if count == 1 { "s" } else { "" }, count.min(200))
                                } else {
                                    "Preview lists the texts as they would read".into()
                                })),
                        )
                        .child(div().id("txt-matches").max_h(px(360.0)).overflow_y_scroll().child(list)),
                )
                .footer(footer_with_reason("Replace all", false, count > 0, "Click Preview first to find the texts", move |window, cx| {
                    r2(true, p2.clone(), cx);
                    window.close_dialog(cx);
                }))
        });
    }
}
