//! Whether players can buy an item, and for how much.
//!
//! The game's data has no prices: the server sends them. A shop is a loot
//! table (types 656 and 17230) whose entries are the items it sells, and a
//! server prices them by their type and rarity. An entry can say otherwise in
//! `DATA_SET_PRICES`, with rows shaped like those of a price point
//! (`CURRENCY_TYPE_VALUE_ID`, `PRICE`, `QUANTITY`): what the item costs in each
//! currency, or only a price of 0 when nobody can buy it. The game's own
//! entries have none and its client skips the field; Rift reads it
//! (`docs/server-mods.md` there).

use std::collections::{BTreeMap, HashMap, HashSet};

use serde_json::{json, Value as J};
use tempest_upk::io::{Error, Result};

use super::workspace::Workspace;
use super::{Row, Value};

const SHOPS: [u64; 2] = [656, 17230];
const FOR_SALE: u64 = 10145;
const CHARACTER_CLASS: u64 = 10149;
const CURRENCY: u64 = 10247;
const CRYSTALS: u64 = 1605;
const GOLD: u64 = 1604;
/// Account and battle pass experience: balances, but nothing to pay with.
const EXPERIENCE: [u64; 5] = [10233, 20646, 20647, 20691, 20692];
const MAX_PRICE: u64 = 10_000_000;

/// What an entry says about its price.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sale {
    /// Nothing: the server's usual price for its type and rarity.
    Usual,
    /// Currency and amount; players pay with one of them.
    Prices(Vec<(u64, u64)>),
    /// Nobody can buy it.
    Never,
}

impl Sale {
    /// `"usual"`, `"never"` or `[{currency, price}]`.
    pub fn from_json(v: &J) -> Result<Sale> {
        let bad = |m: String| Err(Error::Format(m));
        let list = match v {
            J::String(s) if s == "usual" => return Ok(Sale::Usual),
            J::String(s) if s == "never" => return Ok(Sale::Never),
            J::Array(list) if !list.is_empty() => list,
            _ => return bad("a sale is \"usual\", \"never\" or a list of {currency, price}".into()),
        };
        let mut prices = Vec::new();
        for p in list {
            let (Some(currency), Some(price)) = (p["currency"].as_u64(), p["price"].as_u64()) else { return bad("a price needs a currency and an amount".into()) };
            if !(1..=MAX_PRICE).contains(&price) {
                return bad(format!("a price is between 1 and {MAX_PRICE}"));
            }
            if prices.iter().any(|(c, _)| *c == currency) {
                return bad("a currency can only have one price".into());
            }
            prices.push((currency, price));
        }
        Ok(Sale::Prices(prices))
    }

    fn to_json(&self) -> J {
        match self {
            Sale::Usual => json!("usual"),
            Sale::Never => json!("never"),
            Sale::Prices(list) => list.iter().map(|(c, p)| json!({ "currency": c, "price": p })).collect(),
        }
    }
}

impl Workspace {
    fn sale_of(&self, entry: &Row) -> Result<Sale> {
        let (currency_t, price_t) = (self.t("CURRENCY_TYPE_VALUE_ID")?, self.t("PRICE")?);
        let Some(rows) = entry.rows(self.t("DATA_SET_PRICES")?).filter(|r| !r.is_empty()) else { return Ok(Sale::Usual) };
        let prices: Vec<(u64, u64)> = rows.iter().filter_map(|r| Some((r.num(currency_t)?, r.num(price_t).filter(|p| *p > 0)?))).collect();
        Ok(if prices.is_empty() { Sale::Never } else { Sale::Prices(prices) })
    }

    /// Where shops sell `item`: the indices of the loot table and the entry.
    fn sale_entries(&self, item: u64) -> Result<Vec<(usize, usize)>> {
        let (type_t, entries_t, item_t) = (self.t("LOOT_TABLE_TYPE_VALUE_ID")?, self.t("DATA_SET_LOOT_TABLE_ITEMS")?, self.t("ITEM_ID")?);
        let mut out = Vec::new();
        for (ti, table) in self.top_rows("DATA_SET_LOOT_TABLES")?.iter().enumerate() {
            if table.num(type_t).is_some_and(|t| SHOPS.contains(&t)) {
                let entries = table.rows(entries_t).map(|v| v.as_slice()).unwrap_or(&[]);
                out.extend(entries.iter().enumerate().filter(|(_, e)| e.num(item_t) == Some(item)).map(|(i, _)| (ti, i)));
            }
        }
        Ok(out)
    }

    /// What can be paid with: `(id, name)`, crystals and gold first.
    pub fn currencies(&self) -> Result<Vec<(u64, String)>> {
        let (type_t, sub_t, item_t, name_t) = (self.t("ITEM_TYPE_VALUE_ID")?, self.t("ITEM_SUBTYPE_VALUE_ID")?, self.t("ITEM_ID")?, self.t("NAME_MSG_ID")?);
        // The oldest item of a currency is the one named after it.
        let mut first: BTreeMap<u64, (u64, Option<u64>)> = BTreeMap::new();
        for r in self.top_rows("DATA_SET_ITEMS")?.iter().filter(|r| r.num(type_t) == Some(CURRENCY)) {
            let (Some(id), Some(item)) = (r.num(sub_t).filter(|s| *s > 0), r.num(item_t)) else { continue };
            let e = first.entry(id).or_insert((item, r.num(name_t)));
            if item < e.0 {
                *e = (item, r.num(name_t));
            }
        }
        first.retain(|id, _| !EXPERIENCE.contains(id) && *id != CRYSTALS && *id != GOLD);
        let texts = self.texts_of(&first.values().filter_map(|(_, name)| *name).collect())?;
        let mut out: Vec<(u64, String)> = Vec::new();
        for (id, (_, name)) in first {
            let name = name.and_then(|n| texts.get(&n)).cloned().unwrap_or_default();
            // Every season's pass has its own experience.
            if !name.is_empty() && !name.split_whitespace().any(|w| w == "XP") && !name.starts_with("Battle Pass") {
                out.push((id, name));
            }
        }
        out.sort_by_key(|(_, name)| name.to_lowercase());
        out.splice(0..0, [(CRYSTALS, "Crystals".to_string()), (GOLD, "Gold".to_string())]);
        Ok(out)
    }

    /// `mcts.currencies`: `[{id, name}]`.
    pub fn currencies_json(&self) -> Result<J> {
        Ok(self.currencies()?.into_iter().map(|(id, name)| json!({ "id": id, "name": name })).collect())
    }

    /// The English texts of `ids`, in one pass over the messages.
    fn texts_of(&self, ids: &HashSet<u64>) -> Result<HashMap<u64, String>> {
        let (set, id_t, text_t) = (self.t("DATA_SET")?, self.t("MSG_ID")?, self.t("MESSAGE")?);
        let rows = self.doc("INT").ok().and_then(|d| d.marshal.root.rows(set)).map(|v| v.as_slice()).unwrap_or(&[]);
        Ok(rows.iter().filter_map(|r| Some((r.num(id_t).filter(|id| ids.contains(id))?, r.str(text_t)?.to_string()))).collect())
    }

    /// The item shops sell for `{item}` or `{bot}`: a champion is sold as its
    /// Character Class item.
    fn sold_item(&self, p: &J) -> Result<u64> {
        let id = |k: &str| p.get(k).and_then(|v| v.as_u64());
        let Some(bot) = id("bot") else {
            let item = id("item").ok_or_else(|| Error::Format("missing item or bot".into()))?;
            return self.item_row(item)?.map(|_| item).ok_or_else(|| Error::Format(format!("no item {item}")));
        };
        let (ref_t, type_t, item_t) = (self.t("REF_BOT_ID")?, self.t("ITEM_TYPE_VALUE_ID")?, self.t("ITEM_ID")?);
        let class = self.top_rows("DATA_SET_ITEMS")?.iter().find(|r| r.num(ref_t) == Some(bot) && r.num(type_t) == Some(CHARACTER_CLASS));
        class.and_then(|r| r.num(item_t)).ok_or_else(|| Error::Format(format!("bot {bot} is not a champion shops could sell")))
    }

    /// `mcts.sale {item | bot}`: `{item, name, sale: "usual" | "never" |
    /// [{currency, price}], shops, canList, currencies: [{id, name}]}`.
    /// `shops` is how many entries sell it; with 0, `canList` tells whether
    /// `mcts.setSale` can add one. The sale is that of the first entry.
    pub fn sale(&self, p: &J) -> Result<J> {
        let item = self.sold_item(p)?;
        let row = self.item_row(item)?.unwrap_or_default();
        let entries = self.sale_entries(item)?;
        let sale = match entries.first() {
            Some(&at) => self.sale_of(self.entry_at(at)?)?,
            None => Sale::Usual,
        };
        Ok(json!({
            "item": item,
            "name": self.message_text(row.num(self.t("NAME_MSG_ID")?)),
            "sale": sale.to_json(),
            "shops": entries.len(),
            "canList": !entries.is_empty() || self.usual_store(item)?.is_some(),
            "currencies": self.currencies_json()?,
        }))
    }

    /// `mcts.setSale {item | bot, sale}`: what players pay for it, in every
    /// shop that sells it, as one undo step. An item no shop has is added to
    /// the list of its type. The result is that of `mcts.sale`.
    pub fn set_sale(&mut self, p: &J) -> Result<J> {
        let item = self.sold_item(p)?;
        let sale = Sale::from_json(p.get("sale").unwrap_or(&J::Null))?;
        self.one_step(&format!("price of item {item}"), |ws| ws.sell(item, &sale))?;
        self.sale(&json!({ "item": item }))
    }

    pub(super) fn sell(&mut self, item: u64, sale: &Sale) -> Result<()> {
        if let Sale::Prices(prices) = sale {
            let known: HashSet<u64> = self.currencies()?.into_iter().map(|(id, _)| id).collect();
            if let Some((c, _)) = prices.iter().find(|(c, _)| !known.contains(c)) {
                return Err(Error::Format(format!("the game has no currency {c}")));
            }
        }
        if self.sale_entries(item)?.is_empty() {
            self.list_item(item, item)?;
        }
        let entries = self.sale_entries(item)?;
        if entries.is_empty() {
            return Err(Error::Format("no shop sells this kind of item".into()));
        }
        let (tables_t, entries_t) = (self.t("DATA_SET_LOOT_TABLES")?, self.t("DATA_SET_LOOT_TABLE_ITEMS")?);
        let (prices_t, active_t, ownership_t) = (self.t("DATA_SET_PRICES")?, self.t("ACTIVE_FLAG")?, self.t("OWNERSHIP_VALUE_ID")?);
        let price = |currency: u64, price: u64| json!({ "CURRENCY_TYPE_VALUE_ID": currency, "PRICE": price, "QUANTITY": 1 });
        let rows = match sale {
            Sale::Usual => J::Null,
            Sale::Never => json!([price(CRYSTALS, 0)]),
            Sale::Prices(list) => list.iter().map(|(c, p)| price(*c, *p)).collect(),
        };
        let tokens = self.tokens.clone();
        for &(ti, i) in &entries {
            let path = [(tables_t, ti), (entries_t, i)];
            let unowned = self.entry_at((ti, i))?.num(ownership_t).unwrap_or(0) == 0;
            let doc = self.doc_mut("assembly")?;
            doc.set(&tokens, &path, prices_t, &rows)?;
            if unowned && matches!(sale, Sale::Prices(_)) {
                doc.set(&tokens, &path, ownership_t, &json!(FOR_SALE))?;
            }
        }
        // A price for something every shop has switched off would sell nothing.
        let mut active = false;
        for &at in &entries {
            active |= self.entry_at(at)?.str(active_t) != Some("n");
        }
        if !active && matches!(sale, Sale::Prices(_)) {
            let (ti, i) = entries[0];
            self.doc_mut("assembly")?.set(&tokens, &[(tables_t, ti), (entries_t, i)], active_t, &json!("y"))?;
        }
        Ok(())
    }

    fn entry_at(&self, (table, entry): (usize, usize)) -> Result<&Row> {
        self.doc("assembly")?.row_at(&[(self.t("DATA_SET_LOOT_TABLES")?, table), (self.t("DATA_SET_LOOT_TABLE_ITEMS")?, entry)])
    }
}

/// The price of a copied entry is not the copy's.
pub(super) fn without_price(ws: &Workspace, entry: &mut Row) {
    if let Some(t) = ws.tokens.token("DATA_SET_PRICES") {
        entry.entries.retain(|(k, v)| *k != t || !matches!(v, Value::Rows(_)));
    }
}
