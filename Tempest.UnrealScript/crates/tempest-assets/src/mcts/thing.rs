//! What the Studio's simple pages show: `mcts.catalog`, every named card,
//! talent, ability and cosmetic with its champion, and `mcts.thing`, one of
//! them (or a champion) as a short form: its texts and the numbers people
//! change, each named by the game's own property table and addressed by the
//! row path and field `mcts.set` takes. The whole row comes along for "All
//! fields".

use std::collections::{HashMap, HashSet};

use serde_json::{json, Value as J};

use tempest_upk::io::{Error, Result};

use super::workspace::Workspace;
use super::{Row, Value};

/// Item types listed as cosmetics, by the game's name of the type.
const COSMETICS: [&str; 16] = [
    "Skin", "Weapon", "Accessory", "Mount", "Emote", "Spray", "Avatars", "Title", "Loading Screen", "Loading Frame", "Voice Pack", "Announcer", "Music Pack", "MVP Pose", "Death Stamp", "Death Card",
];

/// A champion's numbers, in the order a player would ask for them.
const BOT_FIELDS: [(&str, &str, &str); 9] = [
    ("HIT_POINTS", "Health", ""),
    ("DEFAULT_SPEED", "Movement speed", "Units per second."),
    ("BASE_ENERGY", "Ultimate charge", "Energy the ultimate needs."),
    ("BASE_ENERGY_REGEN", "Ultimate charge per second", ""),
    ("BASE_MANA", "Mana", ""),
    ("BASE_MANA_REGEN", "Mana per second", ""),
    ("BASE_HEALTH_REGEN", "Health per second", ""),
    ("XP_VALUE", "Experience for a kill", ""),
    ("CURRENCY_VALUE", "Credits for a kill", ""),
];

/// What a device is to a player, from its slot (`Ability1 Card`, `Talent (Weapon)`) and item type.
fn device_group(slot: &str, ty: &str) -> &'static str {
    if COSMETICS.contains(&ty) {
        "cosmetic"
    } else if slot.ends_with(" Card") {
        "card"
    } else if slot.starts_with("Talent") {
        "talent"
    } else if matches!(slot, "Basic Attack" | "Ability" | "Movement Ability" | "Ultimate") {
        "ability"
    } else {
        "other"
    }
}

/// A slot as the lists say it: `Ability1 Card` → `Card · Ability 1`.
fn slot_words(slot: &str) -> String {
    let part = |p: &str| match p {
        "Ability1" => "Ability 1".to_string(),
        "Ability2" => "Ability 2".to_string(),
        "Altfire" => "Alt fire".to_string(),
        p => p.to_string(),
    };
    if let Some(p) = slot.strip_suffix(" Card") {
        return format!("Card · {}", part(p));
    }
    if let Some(p) = slot.strip_prefix("Talent (").and_then(|p| p.strip_suffix(')')) {
        return format!("Talent · {}", part(p));
    }
    slot.to_string()
}

/// Leftovers of the makers (`(TEST) Hit Device`, `*BR2* Blast Shields Epic`, `(Deprecated) …`,
/// `z--Unused--Screech`, `zBROld Emitter`): listed only when asked for.
fn leftover(name: &str, slot: &str) -> bool {
    const STARTS: [&str; 17] = ["*", "test ", "copy of ", "(test", "(deprecated", "(old", "(unused", "(removed", "(wip", "[old", "[test", "[wip", "wip ", "do not use", "zz", "z-", "zdelete"];
    const HAS: [&str; 4] = ["deprecated", "--unused--", "not used", "[test]"];
    let n = name.to_ascii_lowercase();
    // `zBROld …`, `zOld …`: put last in the makers' lists.
    let last = name.strip_prefix('z').is_some_and(|r| r.starts_with(|c: char| c.is_ascii_uppercase()));
    slot == "Test Device" || last || STARTS.iter().any(|p| n.starts_with(p)) || HAS.iter().any(|p| n.contains(p)) || name.split(' ').any(|w| w == "TEST")
}

/// `RowPath` as `mcts.set` takes it.
fn at(steps: &[(&str, usize)]) -> J {
    J::from(steps.iter().map(|(t, i)| json!([t, i])).collect::<Vec<_>>())
}

impl Workspace {
    /// `mcts.catalog` → `[{id, name, group: card|talent|ability|cosmetic|other, kind, champion, bot, device, leftover}]`.
    /// Rows without a name in game are left out: the data table has them.
    pub fn catalog(&mut self) -> Result<J> {
        let values = self.valid_values().unwrap_or(J::Null);
        let value_text = |v: Option<u64>| v.and_then(|v| values[v.to_string()]["text"].as_str().map(str::to_string)).unwrap_or_default();
        let lk = self.lookup()?;
        let tok = |n: &str| self.tokens.token(n).ok_or_else(|| Error::Format(format!("no field {n}")));
        let (name_t, bot_t, type_t, id_t) = (tok("NAME_MSG_ID")?, tok("REF_BOT_ID")?, tok("ITEM_TYPE_VALUE_ID")?, tok("DEVICE_ID")?);
        let slot_t = self.tokens.token("SLOT_USED_VALUE_ID");
        let text = |r: &Row| r.num(name_t).and_then(|m| lk.messages.get(&m)).map(|s| s.trim().to_string()).unwrap_or_default();
        let owner = |b: Option<u64>| b.and_then(|b| lk.bots.get(&b)).map(|(_, r)| text(r)).unwrap_or_default();
        let mut out = Vec::new();
        let mut devices = HashSet::new();
        for d in self.doc("assembly")?.marshal.root.rows(tok("DATA_SET_DEVICES")?).map(|v| v.as_slice()).unwrap_or(&[]) {
            let Some(id) = d.num(id_t) else { continue };
            devices.insert(id);
            let item = lk.items.get(&id).map(|(_, r)| *r);
            let name = item.map(text).filter(|n| !n.is_empty()).unwrap_or_else(|| text(d));
            if name.is_empty() {
                continue;
            }
            let bot = item.and_then(|r| r.num(bot_t)).or_else(|| d.num(bot_t)).filter(|b| *b != 0);
            let slot = value_text(slot_t.and_then(|t| d.num(t)));
            let ty = value_text(item.and_then(|r| r.num(type_t)));
            let group = device_group(&slot, &ty);
            let kind = if group == "cosmetic" { ty } else if slot.is_empty() { "Effect".into() } else { slot_words(&slot) };
            out.push(json!({ "id": id, "name": name, "group": group, "kind": kind, "champion": owner(bot), "bot": bot, "device": true, "leftover": leftover(&name, &slot) }));
        }
        for (&id, (_, r)) in &lk.items {
            let ty = value_text(r.num(type_t));
            if devices.contains(&id) || !COSMETICS.contains(&ty.as_str()) {
                continue;
            }
            let name = text(r);
            if name.is_empty() {
                continue;
            }
            let bot = r.num(bot_t).filter(|b| *b != 0);
            out.push(json!({ "id": id, "name": name, "group": "cosmetic", "kind": ty, "champion": owner(bot), "bot": bot, "device": false, "leftover": leftover(&name, "") }));
        }
        out.sort_by_cached_key(|o| (o["name"].as_str().unwrap_or("").to_lowercase(), o["champion"].as_str().unwrap_or("").to_lowercase(), o["id"].as_u64()));
        Ok(J::Array(out))
    }

    /// `mcts.thing {kind: "device"|"item"|"bot", id}` → `{id, kind, name, detail, champion, bot,
    /// table, row, texts: [{label, msg, text}], groups: [{title, hint, fields: [{label, hint, unit,
    /// value, field, path}]}], all: [{field, kind, value, text}]}`.
    pub fn thing(&mut self, p: &J) -> Result<J> {
        let id = p.get("id").and_then(|v| v.as_u64()).ok_or_else(|| Error::Format("missing id".into()))?;
        let values = self.valid_values().unwrap_or(J::Null);
        let value_text = |v: Option<u64>| v.and_then(|v| values[v.to_string()]["text"].as_str().map(str::to_string)).unwrap_or_default();
        let wanted = p.get("kind").and_then(|v| v.as_str()).unwrap_or("device");
        let (kind, table, key) = match wanted {
            "bot" => ("bot", "DATA_SET_BOTS", "BOT_ID"),
            "device" if self.find_row("DATA_SET_DEVICES", "DEVICE_ID", id)?.is_some() => ("device", "DATA_SET_DEVICES", "DEVICE_ID"),
            _ => ("item", "DATA_SET_ITEMS", "ITEM_ID"),
        };
        let index = self.find_row(table, key, id)?.ok_or_else(|| Error::Format(format!("no row of {table} has {key} {id}")))?;
        let row = self.row_of(table, index)?;
        // A device is named by its item row (the one the shop and the menus read).
        let item = if kind == "device" { self.item_row(id)? } else { None };
        let named = item.as_ref().unwrap_or(&row);
        let num = |r: &Row, f: &str| self.num_of(r, f).filter(|v| *v != 0);

        let mut texts = Vec::new();
        let mut seen = HashSet::new();
        for (field, label) in [("NAME_MSG_ID", "Name"), ("DESC_MSG_ID", "Description"), ("SHORT_DESC_MSG_ID", "Short description"), ("LORE_MSG_ID", "Lore")] {
            let Some(msg) = num(named, field).or_else(|| num(&row, field)).filter(|m| seen.insert(*m)) else { continue };
            if let Some(text) = self.message_text(Some(msg)) {
                texts.push(json!({ "label": label, "msg": msg, "text": text }));
            }
        }
        let bot = if kind == "bot" { None } else { num(named, "REF_BOT_ID").or_else(|| num(&row, "REF_BOT_ID")) };
        let champion = match bot {
            Some(b) => match self.find_row("DATA_SET_BOTS", "BOT_ID", b)? {
                Some(i) => self.message_text(self.num_of(&self.row_of("DATA_SET_BOTS", i)?, "NAME_MSG_ID")).unwrap_or_default(),
                None => String::new(),
            },
            None => String::new(),
        };
        let detail = match kind {
            "bot" => String::new(),
            "device" => slot_words(&value_text(num(&row, "SLOT_USED_VALUE_ID"))),
            _ => value_text(num(&row, "ITEM_TYPE_VALUE_ID")),
        };

        let mut groups = Vec::new();
        match kind {
            "bot" => {
                let fields: Vec<J> = BOT_FIELDS
                    .iter()
                    .filter_map(|(field, label, hint)| {
                        let t = self.tokens.token(field)?;
                        let v = row.get(t)?;
                        Some(json!({ "label": label, "hint": hint, "unit": "", "value": super::value_json(&self.tokens, t, v), "field": field, "path": at(&[(table, index)]) }))
                    })
                    .collect();
                if !fields.is_empty() {
                    groups.push(json!({ "title": "Stats", "hint": "", "fields": fields }));
                }
            }
            "device" => groups = self.device_groups(index, &row, &values)?,
            _ => {}
        }

        let all: Vec<J> = row
            .entries
            .iter()
            .map(|(t, v)| {
                let name = self.tokens.name(*t);
                let text = match v {
                    Value::Num(n) if name.ends_with("_MSG_ID") => self.message_text(Some(*n)).unwrap_or_default(),
                    Value::Num(n) if name.ends_with("_VALUE_ID") => value_text(Some(*n)),
                    _ => String::new(),
                };
                let value = match v {
                    Value::Rows(r) => json!({ "rows": r.len() }),
                    v => super::value_json(&self.tokens, *t, v),
                };
                json!({ "field": name, "kind": self.tokens.kind(*t).name(), "value": value, "text": text })
            })
            .collect();
        let name = texts.first().filter(|t| t["label"] == "Name").and_then(|t| t["text"].as_str()).unwrap_or_default().to_string();
        Ok(json!({ "id": id, "kind": kind, "name": name, "detail": detail, "champion": champion, "bot": bot, "table": table, "row": index, "texts": texts, "groups": groups, "all": all }))
    }

    /// A device's numbers: each firing mode's properties, then the effects it applies.
    fn device_groups(&self, index: usize, row: &Row, values: &J) -> Result<Vec<J>> {
        const DEV: &str = "DATA_SET_DEVICES";
        const MODES: &str = "DATA_SET_DEVICE_MODES";
        const PROPS: &str = "DATA_SET_DEVICE_MODE_PROPERTIES";
        const MODE_EFFECTS: &str = "DATA_SET_DEVICE_MODE_EFFECT_GROUPS";
        const DEVICE_EFFECTS: &str = "DATA_SET_DEVICE_EFFECT_GROUPS";
        const GROUPS: &str = "DATA_SET_EFFECT_GROUPS";
        const EFFECTS: &str = "DATA_SET_EFFECTS";
        let text_of = |v: Option<u64>| v.and_then(|v| values[v.to_string()]["text"].as_str().map(str::to_string)).unwrap_or_default();
        let set = |r: &Row, name: &str| -> Vec<Row> { self.tokens.token(name).and_then(|t| r.rows(t)).cloned().unwrap_or_default() };
        let base = self.t("BASE_VALUE")?;
        // Property → (name, description, unit).
        let mut properties: HashMap<u64, (String, String, String)> = HashMap::new();
        let words = |r: &Row, f: &str| self.tokens.token(f).and_then(|t| r.str(t)).map(|s| s.trim().to_string()).unwrap_or_default();
        for r in self.doc("assembly")?.marshal.root.rows(self.t("DATA_SET_PROPERTIES")?).map(|v| v.as_slice()).unwrap_or(&[]) {
            if let Some(p) = self.num_of(r, "PROP_ID") {
                let unit = match text_of(self.num_of(r, "PROP_UOM_VALUE_ID")).as_str() {
                    "Seconds" => "seconds",
                    "Ft/Sec" => "feet per second",
                    "Num/Sec" => "per second",
                    "units" => "units",
                    _ => "",
                };
                properties.insert(p, (words(r, "NAME"), words(r, "DESCRIPTION"), unit.to_string()));
            }
        }
        let modes = set(row, MODES);
        let mut out = Vec::new();
        let field = |r: &Row, path: J| -> Option<J> {
            let id = self.num_of(r, "PROP_ID")?;
            let (name, hint, unit) = properties.get(&id).cloned().unwrap_or_default();
            let label = if name.is_empty() { format!("Property {id}") } else { name };
            let value = r.get(base).map(|v| super::value_json(&self.tokens, base, v)).unwrap_or(json!(0.0));
            Some(json!({ "label": label, "hint": hint, "unit": unit, "value": value, "field": "BASE_VALUE", "path": path }))
        };
        for (m, mode) in modes.iter().enumerate() {
            let fields: Vec<J> = set(mode, PROPS).iter().enumerate().filter_map(|(k, r)| field(r, at(&[(DEV, index), (MODES, m), (PROPS, k)]))).collect();
            if !fields.is_empty() {
                let title = if modes.len() == 1 { "Numbers".to_string() } else { format!("Numbers · mode {}", m + 1) };
                out.push(json!({ "title": title, "hint": "", "fields": fields }));
            }
        }
        // The effects, once each: a group two modes share is one group.
        let mut wanted: Vec<u64> = Vec::new();
        for r in modes.iter().flat_map(|m| set(m, MODE_EFFECTS)).chain(set(row, DEVICE_EFFECTS)) {
            if let Some(g) = self.num_of(&r, "EFFECT_GROUP_ID").filter(|g| !wanted.contains(g)) {
                wanted.push(g);
            }
        }
        // Who else uses them: editing a shared group changes those too.
        let mut users: HashMap<u64, HashSet<usize>> = HashMap::new();
        for (d, device) in self.doc("assembly")?.marshal.root.rows(self.t(DEV)?).map(|v| v.as_slice()).unwrap_or(&[]).iter().enumerate() {
            for r in set(device, MODES).iter().flat_map(|m| set(m, MODE_EFFECTS)).chain(set(device, DEVICE_EFFECTS)) {
                if let Some(g) = self.num_of(&r, "EFFECT_GROUP_ID").filter(|g| wanted.contains(g)) {
                    users.entry(g).or_default().insert(d);
                }
            }
        }
        for g in wanted {
            let Some(gi) = self.find_row(GROUPS, "EFFECT_GROUP_ID", g)? else { continue };
            let group = self.row_of(GROUPS, gi)?;
            let mut fields: Vec<J> = Vec::new();
            for (k, e) in set(&group, EFFECTS).iter().enumerate() {
                let Some(mut f) = field(e, at(&[(GROUPS, gi), (EFFECTS, k)])) else { continue };
                // The effect's class says what a change of health is.
                let class = self.resource_name(self.num_of(e, "CLASS_RES_ID")).unwrap_or_default().to_ascii_lowercase();
                if f["label"] == "Health" {
                    f["label"] = json!(if class.contains("heal") { "Healing" } else if class.contains("damage") { "Damage" } else { "Health" });
                    f["hint"] = json!("");
                }
                let how = text_of(self.num_of(e, "CALC_METHOD_VALUE_ID"));
                if f["unit"] == "" && !how.is_empty() && !how.starts_with("Add") {
                    f["unit"] = json!(how.to_lowercase());
                }
                fields.push(f);
            }
            if let Some(v) = self.tokens.token("LIFETIME_SEC").and_then(|t| Some((t, group.get(t)?))).filter(|(_, v)| !fields.is_empty() && !matches!(v, Value::Num(0))) {
                fields.push(json!({ "label": "Lasts", "hint": "How long the effect stays.", "unit": "seconds", "value": super::value_json(&self.tokens, v.0, v.1), "field": "LIFETIME_SEC", "path": at(&[(GROUPS, gi)]) }));
            }
            if fields.is_empty() {
                continue;
            }
            let when = match text_of(self.num_of(&group, "EFFECT_GROUP_TYPE_VALUE_ID")).as_str() {
                "Hit" | "Hit Special (Managed)" | "Hit Special (Instant)" | "Hit Aura (Managed)" | "Successful Hit" => "On hit".to_string(),
                "" => "Effect".to_string(),
                "Equip" | "Equip Mode" => "While equipped".to_string(),
                other => other.to_string(),
            };
            let who = match text_of(self.num_of(&group, "TARGET_TYPE_VALUE_ID")).as_str() {
                "" => String::new(),
                t => format!(" · {}", t.to_lowercase()),
            };
            let what = text_of(self.num_of(&group, "CATEGORY_VALUE_ID"));
            let what = if what.is_empty() || what == "<Local>" { String::new() } else { format!(" · {what}") };
            let shared = users.get(&g).map(|u| u.len()).unwrap_or(1).saturating_sub(1);
            let hint = match shared {
                0 => String::new(),
                1 => "Shared: 1 other thing in the game uses this effect and changes with it.".to_string(),
                n => format!("Shared: {n} other things in the game use this effect and change with it."),
            };
            out.push(json!({ "title": format!("{when}{who}{what}"), "hint": hint, "fields": fields }));
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_in_words() {
        assert_eq!(slot_words("Ability1 Card"), "Card · Ability 1");
        assert_eq!(slot_words("Talent (Altfire)"), "Talent · Alt fire");
        assert_eq!(slot_words("Ultimate"), "Ultimate");
        assert_eq!(device_group("Armor Card", "Device"), "card");
        assert_eq!(device_group("Talent (Weapon)", "Device"), "talent");
        assert_eq!(device_group("Movement Ability", "Device"), "ability");
        assert_eq!(device_group("Ability1 Card", "Spray"), "cosmetic");
        assert_eq!(device_group("", "Device"), "other");
        assert!(leftover("(TEST) Hit Device", "") && leftover("*BR2* Blast Shields", "Armor Card") && leftover("Dummy", "Test Device"));
        assert!(leftover("z--Unused--Screech", "") && leftover("zBROld Emitter", "") && leftover("Gauntlet DEPRECATED", "") && leftover("Viktor TEST", ""));
        assert!(!leftover("Testify", "") && !leftover("Blast Shower", "Ability1 Card") && !leftover("Final Test", "") && !leftover("Zhin", "") && !leftover("Zap", ""));
    }
}
