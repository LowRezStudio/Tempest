//! What players pay for an item: at the server's usual price, at the author's
//! in any currencies, or nobody can buy it. The choice is part of the Create
//! wizard and of the Shop price dialog of an item or champion in Game data
//! (`mcts.setSale`).

use gpui::{div, prelude::*, px, App, Context, Entity, IntoElement, Render, Window};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::menu::{DropdownMenu, PopupMenuItem};
use gpui_component::radio::Radio;
use gpui_component::{h_flex, v_flex, ActiveTheme, Icon, Sizable};
use gpui_kit_assets::IconName;
use serde_json::{json, Value as J};

const CRYSTALS: u64 = 1605;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Choice {
    Usual,
    Price,
    Never,
}

struct Line {
    currency: u64,
    amount: Entity<InputState>,
}

pub struct SaleForm {
    choice: Choice,
    lines: Vec<Line>,
    /// Currencies by id and name.
    currencies: Vec<(u64, String)>,
}

impl SaleForm {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut form = SaleForm { choice: Choice::Usual, lines: Vec::new(), currencies: vec![(CRYSTALS, "Crystals".into()), (1604, "Gold".into())] };
        form.add(CRYSTALS, String::new(), window, cx);
        form
    }

    pub fn has_all_currencies(&self) -> bool {
        self.currencies.len() > 2
    }

    /// `[{id, name}]` of `mcts.currencies`.
    pub fn set_currencies(&mut self, list: &J, cx: &mut Context<Self>) {
        let list: Vec<(u64, String)> = list.as_array().into_iter().flatten().filter_map(|c| Some((c["id"].as_u64()?, c["name"].as_str()?.to_string()))).collect();
        if !list.is_empty() {
            self.currencies = list;
        }
        cx.notify();
    }

    /// Show a sale as `mcts.sale` gives it: `"usual"`, `"never"` or `[{currency, price}]`.
    pub fn set(&mut self, sale: &J, window: &mut Window, cx: &mut Context<Self>) {
        self.choice = match sale {
            J::Array(_) => Choice::Price,
            J::String(s) if s == "never" => Choice::Never,
            _ => Choice::Usual,
        };
        self.lines.clear();
        for p in sale.as_array().into_iter().flatten() {
            self.add(p["currency"].as_u64().unwrap_or(CRYSTALS), p["price"].to_string(), window, cx);
        }
        if self.lines.is_empty() {
            self.add(CRYSTALS, String::new(), window, cx);
        }
        cx.notify();
    }

    fn add(&mut self, currency: u64, amount: String, window: &mut Window, cx: &mut Context<Self>) {
        let amount = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder("Price");
            s.set_value(amount, window, cx);
            s
        });
        cx.subscribe(&amount, |_, _, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        self.lines.push(Line { currency, amount });
    }

    fn name(&self, currency: u64) -> String {
        self.currencies.iter().find(|c| c.0 == currency).map(|c| c.1.clone()).unwrap_or_else(|| format!("Currency {currency}"))
    }

    fn unused(&self) -> Option<u64> {
        self.currencies.iter().map(|c| c.0).find(|id| !self.lines.iter().any(|l| l.currency == *id))
    }

    /// The sale for `mcts.create` and `mcts.setSale`, or what is wrong with it.
    pub fn sale(&self, cx: &App) -> Result<J, String> {
        match self.choice {
            Choice::Usual => Ok(json!("usual")),
            Choice::Never => Ok(json!("never")),
            Choice::Price => {
                let mut out = Vec::new();
                for l in &self.lines {
                    let text = l.amount.read(cx).value().trim().replace([',', ' '], "");
                    let price = text.parse::<u64>().ok().filter(|p| (1..=10_000_000).contains(p)).ok_or_else(|| format!("Enter the price in {} (1 to 10,000,000)", self.name(l.currency)))?;
                    out.push(json!({ "currency": l.currency, "price": price }));
                }
                Ok(J::Array(out))
            }
        }
    }

    /// The sale in words, for the review page.
    pub fn words(&self, cx: &App) -> String {
        match (self.choice, self.sale(cx)) {
            (Choice::Usual, _) => "at the server's usual price".into(),
            (Choice::Never, _) => "to nobody: you give it to players".into(),
            (Choice::Price, Ok(J::Array(list))) => {
                let each: Vec<String> = list.iter().map(|p| format!("{} {}", p["price"], self.name(p["currency"].as_u64().unwrap_or(0)))).collect();
                format!("for {}", each.join(" or "))
            }
            (Choice::Price, _) => "at a price".into(),
        }
    }

    /// Dev: `usual`, `never`, or prices as `1605=75 17348=3`.
    pub fn drive(&mut self, arg: &str, window: &mut Window, cx: &mut Context<Self>) {
        let sale = match arg.trim() {
            s @ ("usual" | "never") => json!(s),
            s => s.split_whitespace().filter_map(|p| p.split_once('=')).filter_map(|(c, p)| Some(json!({ "currency": c.parse::<u64>().ok()?, "price": p.parse::<u64>().ok()? }))).collect(),
        };
        self.set(&sale, window, cx);
    }
}

impl Render for SaleForm {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let options = [
            (Choice::Usual, "sale-usual", "At the server's usual price", "Servers price it by its type and rarity."),
            (Choice::Price, "sale-price", "At your price", "In any currency. With more than one, players pay with the one they like."),
            (Choice::Never, "sale-never", "Nobody can buy it", "For staff, winners or testers: only someone who runs the server can give it."),
        ];
        let mut body = v_flex().gap_1p5();
        for (choice, id, label, about) in options {
            let on = self.choice == choice;
            body = body.child(
                v_flex()
                    .relative()
                    .child(Radio::new(id).label(label).checked(on).on_click(cx.listener(move |this, _: &bool, _, cx| {
                        this.choice = choice;
                        cx.notify();
                    })))
                    .child(div().pl_6().text_xs().text_color(theme.muted_foreground).child(about))
                    .child(crate::driver::probe(id)),
            );
            if choice != Choice::Price || !on {
                continue;
            }
            let mut lines = v_flex().pl_6().gap_1();
            for (k, line) in self.lines.iter().enumerate() {
                let me = cx.entity().downgrade();
                let offered: Vec<(u64, String)> = self.currencies.iter().filter(|c| c.0 == line.currency || !self.lines.iter().any(|l| l.currency == c.0)).cloned().collect();
                lines = lines.child(
                    h_flex()
                        .gap_2()
                        .child(div().w(px(120.0)).child(Input::new(&line.amount).small()))
                        .child(Button::new(("sale-currency", k)).small().label(self.name(line.currency)).dropdown_caret(true).dropdown_menu(move |menu, _, _| {
                            let mut menu = menu.scrollable(true).max_h(px(320.0));
                            for (id, name) in &offered {
                                let (me, id) = (me.clone(), *id);
                                menu = menu.item(PopupMenuItem::new(name.clone()).on_click(move |_, _, cx| {
                                    let _ = me.update(cx, |this, cx| {
                                        if let Some(l) = this.lines.get_mut(k) {
                                            l.currency = id;
                                        }
                                        cx.notify();
                                    });
                                }));
                            }
                            menu
                        }))
                        .when(self.lines.len() > 1, |d| {
                            d.child(Button::new(("sale-remove", k)).xsmall().ghost().icon(Icon::new(IconName::X)).tooltip("Remove this currency").on_click(cx.listener(move |this, _, _, cx| {
                                this.lines.remove(k);
                                cx.notify();
                            })))
                        }),
                );
            }
            if let Some(next) = self.unused() {
                lines = lines.child(h_flex().child(Button::new("sale-add").xsmall().ghost().icon(Icon::new(IconName::Plus)).label("Another currency").on_click(cx.listener(move |this, _, window, cx| {
                    this.add(next, String::new(), window, cx);
                    cx.notify();
                }))));
            }
            body = body.child(lines);
        }
        body
    }
}
