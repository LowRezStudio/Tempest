//! What makes new content complete besides its own rows: the store lists
//! the game reads its cosmetics from, icons, the champion select buttons,
//! maps, and the check that tells what an object still lacks.
//!
//! What the data model is (8.1): the client fills each cosmetics page from
//! one loot table ("Inventory Vendor - Titles", "… - Avatars"), so an item no
//! table lists exists but is never shown. An `ICON_ID` names a
//! `DATA_SET_ICONS` row, whose `TEXTURE_RES_ID` names a `DATA_SET_RESOURCES`
//! row holding the object's path: `Group.Texture`, or `..\Group\Movie.swf`
//! for avatars, loading frames and death cards. A map is a resource
//! `<file>.tgm` whose `RES_ID` is the map's id.

use std::collections::{HashMap, HashSet};

use serde_json::{json, Value as J};
use tempest_upk::io::{Error, Result};

use super::create::NextIds;
use super::workspace::Workspace;
use super::{Row, Value};

/// Maps are sent with 16-bit ids, and so are their pictures.
pub const MAX_MAP_ID: u64 = 65535;
/// `RES_TYPE_VALUE_ID` of a map.
const MAP: u64 = 10291;
/// "Champion Vendor": the champion select's buttons.
const CHAMPION_VENDOR: u64 = 475;
const CHARACTER_CLASS: u64 = 10149;
const LOADING_SCREEN: u64 = 20066;
/// The champion select movie has this many buttons.
pub(super) const SELECT_BUTTONS: usize = 60;
/// "Inventory Vendor - Collections" lists skins as collections (`skins.rs`).
const COLLECTIONS: u64 = 1076;

/// The loot table ("Inventory Vendor - …") each kind of item is shown from,
/// by `ITEM_TYPE_VALUE_ID`.
const STORES: [(u64, u64, &str); 12] = [
    (15494, 1192, "title"),
    (10754, 526, "avatar"),
    (15289, 1157, "spray"),
    (10879, 958, "emote"),
    (10895, 4259, "loading frame"),
    (LOADING_SCREEN, 10566, "loading screen"),
    (17019, 4412, "death stamp"),
    (17844, 5608, "death card"),
    (10913, 1282, "announcer pack"),
    (17101, 4513, "music pack"),
    (15035, 957, "mount"),
    (15276, 1142, "MVP pose"),
];

/// A game mode a map can be made for: its id, name, and the start of the map
/// file's name servers tell the mode from.
pub const MODES: [(&str, &str, &str); 12] = [
    ("siege", "Siege", "SG_"),
    ("onslaught", "Onslaught", "ON_"),
    ("deathmatch", "Team Deathmatch", "TDM_"),
    ("koth", "King of the Hill", "KOTH_"),
    ("payload", "Payload", "TPM_"),
    ("survival", "Survival", "TAM_"),
    ("ctf", "Capture the Flag", "CTF_"),
    ("flagball", "Flagball", "FB_"),
    ("pve", "PvE", "PvE_"),
    ("royale", "Battle Royale", "BR_"),
    ("ascended", "Ascended Assault", "AOM_"),
    ("heaven", "Heaven and Hell", "HH_"),
];

/// The mode a server reads from a map file's name, in the order Rift tests
/// (`AssemblyMapCatalogue.GameClassRules`): a word anywhere in the name can
/// win over its start.
pub fn mode_of(file: &str) -> &'static str {
    let f = file.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| f.contains(w));
    let starts = |heads: &[&str]| heads.iter().any(|h| f.starts_with(h));
    if has(&["lobby"]) {
        "lobby"
    } else if has(&["shootingrange"]) {
        "shootingrange"
    } else if starts(&["ft_"]) || has(&["tutorial"]) {
        "tutorial"
    } else if starts(&["bg_", "br_"]) || has(&["royale"]) {
        "royale"
    } else if has(&["ctf"]) {
        "ctf"
    } else if starts(&["koth_", "ck_"]) || has(&["_koth", "_ck_"]) {
        "koth"
    } else if starts(&["fb_"]) {
        "flagball"
    } else if starts(&["hh_"]) {
        "heaven"
    } else if starts(&["aom_"]) {
        "ascended"
    } else if starts(&["on_", "o_", "os_", "bmo_", "tmo_", "tom_", "iom_", "qmo_", "kmo_", "amo_"]) || has(&["_on_"]) {
        "onslaught"
    } else if starts(&["pve_"]) || has(&["_pve"]) {
        "pve"
    } else if starts(&["tdm_", "td_", "kmt_", "qmt_", "amt_", "ltm_"]) || has(&["_tdm", "_tdv"]) || f == "itm_sjv2_p" {
        "deathmatch"
    } else if starts(&["fpm_", "ipm_", "tpm_", "kpm_"]) {
        "payload"
    } else if starts(&["iam_", "tam_"]) {
        "survival"
    } else {
        "siege"
    }
}

/// The file name (without `.upk`) of map `name` in `mode`: `TDM_MyArena_P`.
/// `source`, the name of the file it is made from, stays when it says the same.
pub fn map_file(name: &str, mode: &str, source: &str) -> Result<String> {
    let (_, label, prefix) = MODES.iter().find(|(id, _, _)| *id == mode).ok_or_else(|| Error::Format(format!("unknown game mode {mode}")))?;
    let plain = |s: &str| s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if source.len() > 2 && source[source.len() - 2..].eq_ignore_ascii_case("_P") && plain(source) && mode_of(source) == mode {
        return Ok(source.to_string());
    }
    let core = words(name);
    if core.is_empty() {
        return Err(Error::Format("the map's name needs letters or digits (a to z, 0 to 9) for its file".into()));
    }
    let file = format!("{prefix}{core}_P");
    let read = mode_of(&file);
    if read != mode {
        return Err(Error::Format(format!("a server would not run {file} as {label}: its name holds a word that means {read}. Pick another name")));
    }
    Ok(file)
}

/// `my new title` → `MyNewTitle`: letters and digits only.
pub fn words(s: &str) -> String {
    let mut out = String::new();
    let mut up = true;
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(if up { c.to_ascii_uppercase() } else { c });
        }
        up = !c.is_ascii_alphanumeric() && c != '\'';
    }
    out
}

/// The object a resource name stands for: `..\Avatars\X.swf` → `Avatars.X`;
/// `None` for an empty one.
pub fn resource_object(name: &str) -> Option<String> {
    let name = name.trim();
    if name.is_empty() || name.eq_ignore_ascii_case("None") {
        return None;
    }
    let end = name.len().saturating_sub(4);
    if name.is_char_boundary(end) && name[end..].eq_ignore_ascii_case(".swf") {
        return Some(name[..end].trim_start_matches(['.', '\\', '/']).replace(['\\', '/'], "."));
    }
    Some(name.to_string())
}

/// A free id in `first..=MAX_MAP_ID` for something called `name`: picked by
/// the name, so mods whose authors never met rarely take the same one.
fn free_id(used: &HashSet<u64>, name: &str) -> Option<u64> {
    let first = used.iter().max().map(|m| m + 1).unwrap_or(1);
    let (first, count) = if first <= MAX_MAP_ID { (first, MAX_MAP_ID + 1 - first) } else { (1, MAX_MAP_ID) };
    let start = crate::wwise::fnv::fnv1_32(name.to_ascii_lowercase().as_bytes()) as u64 % count;
    (0..count).map(|i| first + (start + i) % count).find(|id| !used.contains(id))
}

impl Workspace {
    /// Run `f` as one undo step per file; every change is taken back when it fails.
    pub(super) fn one_step<T>(&mut self, label: &str, f: impl FnOnce(&mut Workspace) -> Result<T>) -> Result<T> {
        let marks: Vec<(String, usize)> = self.docs.iter().map(|(id, d)| (id.clone(), d.undo_mark())).collect();
        let result = f(self);
        for (id, mark) in marks {
            if self.doc(&id)?.undo_mark() <= mark {
                continue;
            }
            match result {
                Ok(_) => self.doc_mut(&id)?.join_since(mark, label),
                Err(_) => self.doc_mut(&id)?.take_back_since(mark)?,
            }
        }
        result
    }

    pub(super) fn top_rows(&self, table: &str) -> Result<&[Row]> {
        Ok(self.doc("assembly")?.marshal.root.rows(self.t(table)?).map(|v| v.as_slice()).unwrap_or(&[]))
    }

    /// The store lists item `item` is in: `(loot table, active)`. Lists of
    /// what everyone owns ("… Default") only with `defaults`.
    fn stores_of(&self, item: u64, defaults: bool) -> Result<Vec<(u64, bool)>> {
        let (table_t, entries_t, item_t, active_t, name_t) = (self.t("LOOT_TABLE_ID")?, self.t("DATA_SET_LOOT_TABLE_ITEMS")?, self.t("ITEM_ID")?, self.t("ACTIVE_FLAG")?, self.t("NAME_MSG_ID")?);
        let mut out = Vec::new();
        for r in self.top_rows("DATA_SET_LOOT_TABLES")? {
            let Some(table) = r.num(table_t) else { continue };
            let mut entries = r.rows(entries_t).map(|v| v.as_slice()).unwrap_or(&[]).iter().filter(|e| e.num(item_t) == Some(item)).peekable();
            if entries.peek().is_none() {
                continue;
            }
            if !STORES.iter().any(|(_, t, _)| *t == table) {
                let name = self.message_text(r.num(name_t)).unwrap_or_default();
                if !name.starts_with("Inventory Vendor") || (!defaults && name.contains("Default")) {
                    continue;
                }
            }
            out.push((table, entries.any(|e| e.str(active_t) == Some("y"))));
        }
        Ok(out)
    }

    /// The list players see items of this one's type in.
    pub(super) fn usual_store(&self, item: u64) -> Result<Option<u64>> {
        let ty = self.item_row(item)?.and_then(|r| r.num(self.tokens.token("ITEM_TYPE_VALUE_ID")?));
        Ok(STORES.iter().find(|(t, _, _)| Some(*t) == ty).map(|(_, table, _)| *table))
    }

    /// Put `item`, made from `template`, in the store lists `template` is in;
    /// when it is in none or of another type, in the usual one of its type.
    /// The paths of the new entries (none: nothing shows such an item).
    pub(super) fn list_item(&mut self, template: u64, item: u64) -> Result<Vec<J>> {
        let type_t = self.t("ITEM_TYPE_VALUE_ID")?;
        let type_of = |ws: &Workspace, id: u64| -> Result<Option<u64>> { Ok(ws.item_row(id)?.and_then(|r| r.num(type_t))) };
        let ty = type_of(self, item)?;
        let usual = self.usual_store(item)?;
        let mut tables: Vec<u64> = if type_of(self, template)? == ty { self.stores_of(template, false)?.into_iter().map(|(t, _)| t).filter(|t| *t != COLLECTIONS).collect() } else { Vec::new() };
        if tables.is_empty() {
            tables.extend(usual);
        }
        // The template's own conditions and contents are not the new item's.
        let without: &[&str] = if usual.is_some() { &["REQUIRED_ITEM_ID", "SUB_LOOT_TABLE_ID"] } else { &[] };
        let mut out = Vec::new();
        for table in tables {
            out.extend(self.add_vendor_entry_without(table, Some(template), item, without)?);
        }
        Ok(out)
    }

    /// Make sure the champion select has a button for one more champion,
    /// hiding the one of bot `hide` when given.
    pub(super) fn free_select_button(&mut self, hide: Option<u64>) -> Result<()> {
        let Some((ti, table)) = self.loot_entries(CHAMPION_VENDOR)? else { return Ok(()) };
        let (entries_t, item_t, active_t, bot_t) = (self.t("DATA_SET_LOOT_TABLE_ITEMS")?, self.t("ITEM_ID")?, self.t("ACTIVE_FLAG")?, self.t("REF_BOT_ID")?);
        let shown: Vec<(usize, u64)> = table.rows(entries_t).map(|v| v.as_slice()).unwrap_or(&[]).iter().enumerate().filter(|(_, e)| e.str(active_t) == Some("y")).filter_map(|(i, e)| Some((i, e.num(item_t)?))).collect();
        let mut taken = shown.len();
        if let Some(bot) = hide {
            let tables_t = self.t("DATA_SET_LOOT_TABLES")?;
            let tokens = self.tokens.clone();
            let mut hidden = 0;
            for (i, item) in shown {
                if self.item_row(item)?.and_then(|r| r.num(bot_t)) == Some(bot) {
                    self.doc_mut("assembly")?.set(&tokens, &[(tables_t, ti), (entries_t, i)], active_t, &json!("n"))?;
                    hidden += 1;
                }
            }
            if hidden == 0 {
                return Err(Error::Format(format!("champion {bot} is not shown in champion select, so hiding it frees no button")));
            }
            taken -= hidden;
        }
        if taken >= SELECT_BUTTONS {
            return Err(Error::Format(format!("champion select has {SELECT_BUTTONS} buttons and all are taken: pick a champion to hide")));
        }
        Ok(())
    }

    /// The icon of item or device `id`: `(ICON_ID, resource name)`.
    pub fn icon_of(&self, id: u64) -> Result<Option<(u64, String)>> {
        let icon_t = self.t("ICON_ID")?;
        for (table, key) in [("DATA_SET_ITEMS", "ITEM_ID"), ("DATA_SET_DEVICES", "DEVICE_ID")] {
            let Some(i) = self.find_row(table, key, id)? else { continue };
            let Some(icon) = self.row_of(table, i)?.num(icon_t).filter(|n| *n > 0) else { continue };
            return Ok(self.icon_resource(icon)?.map(|name| (icon, name)));
        }
        Ok(None)
    }

    /// The large picture of an item whose icon is only its thumbnail: a
    /// loading screen's (`CARD_ICON_ID`). `(ICON_ID, resource name)`.
    pub fn screen_of(&self, item: u64) -> Result<Option<(u64, String)>> {
        let (type_t, card_t, icon_t) = (self.t("ITEM_TYPE_VALUE_ID")?, self.t("CARD_ICON_ID")?, self.t("ICON_ID")?);
        let Some(row) = self.item_row(item)?.filter(|r| r.num(type_t) == Some(LOADING_SCREEN)) else { return Ok(None) };
        let Some(icon) = row.num(card_t).filter(|n| *n > 0 && row.num(icon_t) != Some(*n)) else { return Ok(None) };
        Ok(self.icon_resource(icon)?.map(|name| (icon, name)))
    }

    /// The resource name an icon shows.
    fn icon_resource(&self, icon: u64) -> Result<Option<String>> {
        let Some(i) = self.find_row("DATA_SET_ICONS", "ICON_ID", icon)? else { return Ok(None) };
        Ok(self.resource_name(self.row_of("DATA_SET_ICONS", i)?.num(self.t("TEXTURE_RES_ID")?)))
    }

    /// Whether a resource of this name exists.
    pub fn has_resource(&self, name: &str) -> Result<bool> {
        let name_t = self.t("NAME")?;
        Ok(self.top_rows("DATA_SET_RESOURCES")?.iter().any(|r| r.str(name_t).is_some_and(|n| n.eq_ignore_ascii_case(name))))
    }

    /// A stock map's picture `(ICON_ID, resource name)`: the model of a new one.
    pub fn map_picture(&self) -> Result<Option<(u64, String)>> {
        let (name_t, icon_t) = (self.t("NAME")?, self.t("ICON_ID")?);
        for r in self.top_rows("DATA_SET_ICONS")? {
            if r.str(name_t).is_some_and(|n| n.starts_with("LoadingScreen_Map_")) {
                if let Some(icon) = r.num(icon_t) {
                    if let Some(name) = self.icon_resource(icon)? {
                        return Ok(Some((icon, name)));
                    }
                }
            }
        }
        Ok(None)
    }

    /// New icon and resource rows for `resource`, modelled on icon `like`.
    fn add_icon(&mut self, like: u64, name: &str, resource: &str, icon_id: u64, res_id: u64) -> Result<()> {
        let missing = || Error::Format("the icon to take the settings from is gone".into());
        let ii = self.find_row("DATA_SET_ICONS", "ICON_ID", like)?.ok_or_else(missing)?;
        let mut icon = self.row_of("DATA_SET_ICONS", ii)?;
        let (name_t, icon_t, texture_t, res_t) = (self.t("NAME")?, self.t("ICON_ID")?, self.t("TEXTURE_RES_ID")?, self.t("RES_ID")?);
        let ri = self.find_row("DATA_SET_RESOURCES", "RES_ID", icon.num(texture_t).unwrap_or(0))?.ok_or_else(missing)?;
        let mut res = self.row_of("DATA_SET_RESOURCES", ri)?;
        res.set(name_t, Value::Str(resource.into()));
        Self::set_num(&mut res, res_t, res_id);
        icon.set(name_t, Value::Str(name.into()));
        Self::set_num(&mut icon, icon_t, icon_id);
        Self::set_num(&mut icon, texture_t, res_id);
        self.add_row("DATA_SET_RESOURCES", res)?;
        self.add_row("DATA_SET_ICONS", icon)?;
        Ok(())
    }

    /// Make `resource` the icon of the rows `made` (`{item?, device?, skin?}`)
    /// names, copies of `template`.
    pub(super) fn give_icon(&mut self, template: u64, resource: &str, made: &J, ids: &mut NextIds) -> Result<J> {
        let (old, _) = self.icon_of(template)?.ok_or_else(|| Error::Format("what this is made from has no picture to replace: pick another template".into()))?;
        let object = resource_object(resource).ok_or_else(|| Error::Format("no picture named".into()))?;
        let name = object.rsplit('.').next().unwrap_or(&object).to_string();
        let (icon_id, res_id) = (ids.icon, ids.res);
        ids.icon += 1;
        ids.res += 1;
        self.add_icon(old, &name, resource, icon_id, res_id)?;
        let icon_t = self.t("ICON_ID")?;
        let tokens = self.tokens.clone();
        for part in ["item", "device", "skin"] {
            if !made[part].is_array() {
                continue;
            }
            let path = self.path(Some(&made[part]))?;
            let row = self.doc("assembly")?.row_at(&path)?.clone();
            for (field, v) in &row.entries {
                let is_icon = *field == icon_t || (tokens.name(*field) == "CARD_ICON_ID" && matches!(v, Value::Num(n) if *n == old));
                if is_icon {
                    self.doc_mut("assembly")?.set(&tokens, &path, *field, &json!(icon_id))?;
                }
            }
        }
        Ok(json!({ "iconId": icon_id, "resId": res_id, "resource": resource }))
    }

    /// Make `resource` the large picture ([`Self::screen_of`]) of `item`, a
    /// copy of `template`.
    pub(super) fn give_screen(&mut self, template: u64, resource: &str, item: &J, ids: &mut NextIds) -> Result<()> {
        let (old, _) = self.screen_of(template)?.ok_or_else(|| Error::Format("what this is made from has no large picture".into()))?;
        let object = resource_object(resource).ok_or_else(|| Error::Format("no picture named".into()))?;
        let (icon_id, res_id) = (ids.icon, ids.res);
        ids.icon += 1;
        ids.res += 1;
        self.add_icon(old, object.rsplit('.').next().unwrap_or(&object), resource, icon_id, res_id)?;
        let (path, card_t, tokens) = (self.path(Some(item))?, self.t("CARD_ICON_ID")?, self.tokens.clone());
        self.doc_mut("assembly")?.set(&tokens, &path, card_t, &json!(icon_id))
    }

    /// `mcts.create {kind: "map", file, name, iconResource?}`: the rows of the
    /// map in `<file>.upk`. Its id is the resource's; its name is a pair of
    /// messages, the one players see next to the one servers match with the
    /// file's name.
    pub(super) fn create_map(&mut self, name: &str, p: &J) -> Result<J> {
        let file = p.get("file").and_then(|v| v.as_str()).ok_or_else(|| Error::Format("missing file".into()))?.to_string();
        let res_name = format!("{file}.tgm");
        if self.has_resource(&res_name)? {
            return Err(Error::Format(format!("there is already a map called {file}")));
        }
        let (res_t, name_t, type_t, icon_t) = (self.t("RES_ID")?, self.t("NAME")?, self.t("RES_TYPE_VALUE_ID")?, self.t("ICON_ID")?);
        let full = || Error::Format(format!("every map id up to {MAX_MAP_ID} is taken"));
        let mut used: HashSet<u64> = self.top_rows("DATA_SET_RESOURCES")?.iter().filter_map(|r| r.num(res_t)).filter(|n| *n <= MAX_MAP_ID).collect();
        let map_id = free_id(&used, &file).ok_or_else(full)?;
        // The stock ids end here; the rest is what every mod's maps share.
        let free = MAX_MAP_ID - used.iter().max().copied().unwrap_or(0);
        used.insert(map_id);
        let mut row = Row::default();
        row.set(name_t, Value::Str(res_name.as_str().into()));
        Self::set_num(&mut row, res_t, map_id);
        Self::set_num(&mut row, type_t, MAP);
        let at = self.add_row("DATA_SET_RESOURCES", row)?;

        let core = map_core(&file);
        let msg = self.next_ids()?.msg;
        for (id, category, text) in [(msg, "map_game_name", core.as_str()), (msg + 1, "map_game_friendly_name", name)] {
            self.new_message(id, category, &HashMap::from([("INT".to_string(), text.to_string())]))?;
        }

        let mut picture = J::Null;
        if let Some(resource) = p.get("iconResource").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
            let (like, _) = self.map_picture()?.ok_or_else(|| Error::Format("the game has no map picture to take the settings from".into()))?;
            let icons: HashSet<u64> = self.top_rows("DATA_SET_ICONS")?.iter().filter_map(|r| r.num(icon_t)).filter(|n| *n <= MAX_MAP_ID).collect();
            let res_id = free_id(&used, resource).ok_or_else(full)?;
            let icon_id = free_id(&icons, resource).ok_or_else(full)?;
            // Servers find a map's picture by this name and the file's.
            self.add_icon(like, &format!("LoadingScreen_Map_{core}"), resource, icon_id, res_id)?;
            picture = json!({ "iconId": icon_id, "resId": res_id, "resource": resource });
        }
        Ok(json!({
            "mapId": map_id,
            "file": file,
            "mode": mode_of(&file),
            "messages": [msg, msg + 1],
            "map": [["DATA_SET_RESOURCES", at]],
            "icon": picture,
            "warnings": [format!("Map ids are shared by every mod: only {free} are free, so another mod's map can have {map_id} too. Only one of the two would work.")],
        }))
    }

    /// `mcts.check {item | device | bot | map}`: what an object lacks to show
    /// up in the game: `{ok, name, problems: [{code: id|text|store|icon|
    /// skin|file, message}], pictures: [resource], file?}`. The caller
    /// checks that the pictures and the map file exist.
    pub fn check(&self, p: &J) -> Result<J> {
        let id = |k: &str| p.get(k).and_then(|v| v.as_u64());
        let mut found = Found::default();
        if let Some(item) = id("item").or_else(|| id("device")) {
            self.check_item(item, &mut found)?;
        } else if let Some(bot) = id("bot") {
            self.check_champion(bot, &mut found)?;
        } else if let Some(map) = id("map") {
            self.check_map(map, &mut found)?;
        } else {
            return Err(Error::Format("missing item, device, bot or map".into()));
        }
        Ok(json!({ "ok": found.problems.is_empty(), "name": found.name, "problems": found.problems, "pictures": found.pictures, "file": found.file }))
    }

    fn count(&self, table: &str, key: &str, id: u64) -> Result<usize> {
        let k = self.t(key)?;
        Ok(self.top_rows(table)?.iter().filter(|r| r.num(k) == Some(id)).count())
    }

    /// The message `field` of `row` names, checked in every language.
    fn check_text(&self, row: &Row, field: &str, found: &mut Found) -> Result<()> {
        let Some(id) = row.num(self.t(field)?).filter(|n| *n > 0) else {
            found.add("text", "It has no name.");
            return Ok(());
        };
        let (id_t, text_t) = (self.t("MSG_ID")?, self.t("MESSAGE")?);
        let mut without = Vec::new();
        for (lang, doc) in self.docs.iter().filter(|(k, _)| k != "assembly") {
            let rows = ["DATA_SET_MSG_TRANSLATIONS", "DATA_SET"].iter().find_map(|s| doc.marshal.root.rows(self.tokens.token(s)?));
            let text = rows.and_then(|rows| rows.iter().find(|r| r.num(id_t) == Some(id))).and_then(|r| r.str(text_t)).unwrap_or("");
            if text.trim().is_empty() {
                without.push(lang.as_str());
            } else if lang == "INT" {
                found.name = text.to_string();
            }
        }
        if !without.is_empty() {
            found.add("text", &format!("Its name (message {id}) has no text in {}.", without.join(", ")));
        }
        Ok(())
    }

    fn check_item(&self, item: u64, found: &mut Found) -> Result<()> {
        let (table, key) = if self.find_row("DATA_SET_ITEMS", "ITEM_ID", item)?.is_some() { ("DATA_SET_ITEMS", "ITEM_ID") } else { ("DATA_SET_DEVICES", "DEVICE_ID") };
        let i = self.find_row(table, key, item)?.ok_or_else(|| Error::Format(format!("no item {item}")))?;
        let row = self.row_of(table, i)?;
        if self.count(table, key, item)? > 1 {
            found.add("id", &format!("Two items have the id {item}."));
        }
        self.check_text(&row, "NAME_MSG_ID", found)?;
        match row.num(self.t("ICON_ID")?).filter(|n| *n > 0) {
            None => found.add("icon", "It has no icon."),
            Some(icon) => match self.icon_resource(icon)? {
                Some(name) if resource_object(&name).is_some() => found.pictures.push(name),
                _ => found.add("icon", &format!("Its icon {icon} names no picture.")),
            },
        }
        found.pictures.extend(self.screen_of(item)?.map(|(_, name)| name).filter(|n| resource_object(n).is_some()));
        let ty = row.num(self.t("ITEM_TYPE_VALUE_ID")?);
        if let Some((_, table, what)) = STORES.iter().find(|(t, _, _)| Some(*t) == ty) {
            if !self.stores_of(item, true)?.iter().any(|(_, active)| *active) {
                found.add("store", &format!("No store list shows it: players never see the {what} (loot table {table})."));
            }
        }
        Ok(())
    }

    fn check_champion(&self, bot: u64, found: &mut Found) -> Result<()> {
        let i = self.find_row("DATA_SET_BOTS", "BOT_ID", bot)?.ok_or_else(|| Error::Format(format!("no bot {bot}")))?;
        let row = self.row_of("DATA_SET_BOTS", i)?;
        if self.count("DATA_SET_BOTS", "BOT_ID", bot)? > 1 {
            found.add("id", &format!("Two champions have the id {bot}."));
        }
        self.check_text(&row, "NAME_MSG_ID", found)?;
        let (item_t, bot_t, type_t, active_t) = (self.t("ITEM_ID")?, self.t("REF_BOT_ID")?, self.t("ITEM_TYPE_VALUE_ID")?, self.t("ACTIVE_FLAG")?);
        let classes: Vec<u64> = self.top_rows("DATA_SET_ITEMS")?.iter().filter(|r| r.num(bot_t) == Some(bot) && r.num(type_t) == Some(CHARACTER_CLASS)).filter_map(|r| r.num(item_t)).collect();
        let shown: Vec<u64> = match self.loot_entries(CHAMPION_VENDOR)? {
            Some((_, t)) => t.rows(self.t("DATA_SET_LOOT_TABLE_ITEMS")?).map(|v| v.as_slice()).unwrap_or(&[]).iter().filter(|e| e.str(active_t) == Some("y")).filter_map(|e| e.num(item_t)).collect(),
            None => Vec::new(),
        };
        if classes.is_empty() {
            found.add("store", "It has no Character Class item, which champion select needs.");
        } else if !classes.iter().any(|c| shown.contains(c)) {
            found.add("store", &format!("Champion select does not show it (loot table {CHAMPION_VENDOR})."));
        } else if shown.len() > SELECT_BUTTONS {
            found.add("store", &format!("Champion select shows {} champions and has {SELECT_BUTTONS} buttons: hide one.", shown.len()));
        }
        match row.num(self.t("DEFAULT_SKIN_ITEM_ID")?).filter(|n| *n > 0) {
            None => found.add("skin", "It has no default skin: servers leave it out."),
            Some(skin) => match self.item_row(skin)? {
                None => found.add("skin", &format!("Its default skin {skin} does not exist.")),
                Some(r) if r.num(bot_t) != Some(bot) => found.add("skin", &format!("Its default skin {skin} belongs to another champion.")),
                _ => {}
            },
        }
        Ok(())
    }

    fn check_map(&self, map: u64, found: &mut Found) -> Result<()> {
        let i = self.find_row("DATA_SET_RESOURCES", "RES_ID", map)?.ok_or_else(|| Error::Format(format!("no map {map}")))?;
        let row = self.row_of("DATA_SET_RESOURCES", i)?;
        let name = row.str(self.t("NAME")?).unwrap_or("").to_string();
        let stem = name.len().checked_sub(4).filter(|n| name.is_char_boundary(*n) && name[*n..].eq_ignore_ascii_case(".tgm")).map(|n| name[..n].to_string());
        let Some(file) = stem.filter(|_| row.num(self.t("RES_TYPE_VALUE_ID").unwrap_or(0)) == Some(MAP)) else {
            return Err(Error::Format(format!("resource {map} ({name}) is not a map")));
        };
        if map > MAX_MAP_ID {
            found.add("id", &format!("Its id {map} is too high: servers only take map ids up to {MAX_MAP_ID}."));
        }
        if self.count("DATA_SET_RESOURCES", "RES_ID", map)? > 1 {
            found.add("id", &format!("Another resource has the id {map} too."));
        }
        if !file.to_ascii_lowercase().ends_with("_p") {
            found.add("file", &format!("Servers only list maps whose file ends in _P, not {file}."));
        }
        found.name = file.clone();
        found.file = Some(file);
        Ok(())
    }
}

/// `TDM_MyArena_P` → `MyArena`: the name without its mode and ending.
pub fn map_core(file: &str) -> String {
    let name = match file.len().checked_sub(2) {
        Some(n) if file.is_char_boundary(n) && file[n..].eq_ignore_ascii_case("_P") => &file[..n],
        _ => file,
    };
    let core = MODES.iter().find_map(|(_, _, p)| name.get(..p.len()).filter(|h| h.eq_ignore_ascii_case(p)).map(|_| &name[p.len()..])).unwrap_or(name);
    let core: String = core.split('_').collect();
    if core.is_empty() { name.to_string() } else { core }
}

/// What a check found.
#[derive(Default)]
struct Found {
    name: String,
    problems: Vec<J>,
    pictures: Vec<String>,
    file: Option<String>,
}

impl Found {
    fn add(&mut self, code: &str, message: &str) {
        self.problems.push(json!({ "code": code, "message": message }));
    }
}

#[cfg(test)]
mod tests {
    use super::super::{write_obscured, Marshal, Tokens};
    use super::*;

    fn row(t: &Tokens, fields: &[(&str, Value)]) -> Row {
        let mut r = Row::default();
        for (k, v) in fields {
            r.set(t.token(k).unwrap(), v.clone());
        }
        r
    }

    fn n(v: u64) -> Value {
        Value::Num(v)
    }

    fn s(v: &str) -> Value {
        Value::Str(v.into())
    }

    fn rows(v: Vec<Row>) -> Value {
        Value::Rows(Box::new(v))
    }

    /// A small game: a title in its store list, a spray in none, two
    /// champions, `shown` champion select buttons, and an icon.
    fn game(name: &str, shown: usize) -> (std::path::PathBuf, Workspace) {
        let t = Tokens::builtin();
        let root = std::env::temp_dir().join(format!("tempest-content-{name}-{}", std::process::id()));
        let cooked = root.join("CookedPCConsole");
        std::fs::create_dir_all(&cooked).unwrap();
        let item = |id: u64, ty: u64, bot: u64, msg: u64, props: Vec<Row>| {
            let mut r = row(&t, &[("ITEM_ID", n(id)), ("ITEM_TYPE_VALUE_ID", n(ty)), ("REF_BOT_ID", n(bot)), ("NAME_MSG_ID", n(msg)), ("ICON_ID", n(50))]);
            if !props.is_empty() {
                r.set(t.token("DATA_SET_ITEM_PROPS").unwrap(), rows(props));
            }
            r
        };
        let prop = |id: u64, value: f64| row(&t, &[("PROP_ID", n(id)), ("VALUE", super::super::value_from_json(&t, t.token("VALUE").unwrap(), &json!(value)).unwrap())]);
        let entry = |id: u64, item: u64, extra: &[(&str, Value)]| {
            let mut r = row(&t, &[("LOOT_TABLE_ITEM_ID", n(id)), ("ITEM_ID", n(item)), ("ACTIVE_FLAG", s("y")), ("SORT_ORDER", n(id))]);
            for (k, v) in extra {
                r.set(t.token(k).unwrap(), v.clone());
            }
            r
        };
        let table = |id: u64, msg: u64, entries: Vec<Row>| row(&t, &[("LOOT_TABLE_ID", n(id)), ("LOOT_TABLE_TYPE_VALUE_ID", n(656)), ("NAME_MSG_ID", n(msg)), ("DATA_SET_LOOT_TABLE_ITEMS", rows(entries))]);
        let currency = |id: u64, currency: u64, msg: u64| row(&t, &[("ITEM_ID", n(id)), ("ITEM_TYPE_VALUE_ID", n(10247)), ("ITEM_SUBTYPE_VALUE_ID", n(currency)), ("NAME_MSG_ID", n(msg))]);
        // Bot 10 wears skin 101, made of head 102; its class is 100. Bot 11's class is 110.
        let mut items = vec![
            item(1, 15494, 0, 1, vec![]),
            item(2, 15289, 0, 2, vec![]),
            row(&t, &[("ITEM_ID", n(3)), ("ITEM_TYPE_VALUE_ID", n(LOADING_SCREEN)), ("NAME_MSG_ID", n(2)), ("ICON_ID", n(50)), ("CARD_ICON_ID", n(51))]),
            item(100, CHARACTER_CLASS, 10, 3, vec![]),
            item(101, 10230, 10, 4, vec![prop(2117, 102.0)]),
            item(102, 15170, 10, 5, vec![]),
            item(110, CHARACTER_CLASS, 11, 6, vec![]),
            currency(202, 17348, 9),
            currency(201, 17348, 8),
            currency(203, 17798, 9),
        ];
        let mut vendor = vec![entry(1, 100, &[]), entry(2, 110, &[])];
        for k in 2..shown as u64 {
            items.push(item(1000 + k, CHARACTER_CLASS, 100 + k, 3, vec![]));
            vendor.push(entry(1 + k, 1000 + k, &[]));
        }
        let bots = vec![
            row(&t, &[("BOT_ID", n(10)), ("REFERENCE_NAME", s("Zhin")), ("NAME_MSG_ID", n(3)), ("DEFAULT_SKIN_ITEM_ID", n(101))]),
            row(&t, &[("BOT_ID", n(11)), ("REFERENCE_NAME", s("Ash")), ("NAME_MSG_ID", n(6))]),
        ];
        let resource = |id: u64, name: &str, ty: u64| row(&t, &[("RES_ID", n(id)), ("NAME", s(name)), ("RES_TYPE_VALUE_ID", n(ty))]);
        let icon = |id: u64, name: &str, res: u64| row(&t, &[("ICON_ID", n(id)), ("NAME", s(name)), ("TEXTURE_RES_ID", n(res))]);
        let assembly = row(
            &t,
            &[
                ("DATA_SET_ITEMS", rows(items)),
                ("DATA_SET_BOTS", rows(bots)),
                ("DATA_SET_DEVICES", rows(vec![row(&t, &[("DEVICE_ID", n(3)), ("NAME_MSG_ID", n(1))])])),
                ("DATA_SET_SKINS", rows(vec![row(&t, &[("SKIN_ID", n(1))])])),
                ("DATA_SET_SPECIAL_FX", rows(vec![row(&t, &[("FX_ID", n(1))])])),
                (
                    "DATA_SET_LOOT_TABLES",
                    rows(vec![
                        table(1192, 7, vec![entry(500, 1, &[("REQUIRED_ITEM_ID", n(2)), ("SUB_LOOT_TABLE_ID", n(9))])]),
                        table(1157, 7, vec![]),
                        table(CHAMPION_VENDOR, 7, vendor),
                    ]),
                ),
                ("DATA_SET_RESOURCES", rows(vec![resource(59000, "Icons.Old", 1), resource(59001, "Tex.Map_Old", 1), resource(59002, "SG_Old_P.tgm", MAP)])),
                ("DATA_SET_ICONS", rows(vec![icon(50, "Old", 59000), icon(51, "LoadingScreen_Map_Old", 59001)])),
            ],
        );
        let write = |path: std::path::PathBuf, function: u32, root: Row| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, write_obscured(&Marshal { flags: 0, function, legacy: false, root, encoding: 4 }, &t)).unwrap();
        };
        write(cooked.join("assembly.dat"), t.function("GET_DATA_ASSEMBLY"), assembly);
        for lang in ["INT", "FRA"] {
            let texts = ["Old Title", "Old Spray", "Zhin", "Zhin Default", "Zhin Head", "Ash", "Inventory Vendor - Things", "Ticket", "Battle Pass 10 XP Paid"];
            let messages = texts.iter().enumerate().map(|(i, m)| row(&t, &[("MSG_ID", n(i as u64 + 1)), ("MESSAGE", s(m))])).collect();
            write(root.join(format!("Localization/{lang}/Lang_{lang}.dat")), 0, row(&t, &[("DATA_SET", rows(messages))]));
        }
        let ws = Workspace::open(&cooked).unwrap();
        assert_eq!(ws.docs.len(), 3);
        (root, ws)
    }

    fn entries(ws: &Workspace, table: u64) -> Vec<Row> {
        ws.loot_entries(table).unwrap().unwrap().1.rows(ws.t("DATA_SET_LOOT_TABLE_ITEMS").unwrap()).cloned().unwrap_or_default()
    }

    fn bytes(ws: &Workspace) -> Vec<Vec<u8>> {
        ws.docs.iter().map(|(_, d)| write_obscured(&d.marshal, &ws.tokens)).collect()
    }

    fn codes(check: &J) -> Vec<&str> {
        check["problems"].as_array().unwrap().iter().map(|p| p["code"].as_str().unwrap()).collect()
    }

    #[test]
    fn new_items_are_listed_and_undone_at_once() {
        let (dir, mut ws) = game("items", 2);
        let before = bytes(&ws);
        let made = ws.create(&json!({ "kind": "item", "template": 1, "name": "Runner", "iconResource": "Icons.Runner" })).unwrap();
        let id = made["itemId"].as_u64().unwrap();
        // In the title list, without the conditions of the one it is made from.
        let list = entries(&ws, 1192);
        assert_eq!(list.len(), 2);
        assert_eq!(list[1].num(ws.t("ITEM_ID").unwrap()), Some(id));
        assert_eq!(list[1].str(ws.t("ACTIVE_FLAG").unwrap()), Some("y"));
        assert!(list[1].num(ws.t("REQUIRED_ITEM_ID").unwrap()).unwrap_or(0) == 0 && list[1].num(ws.t("SUB_LOOT_TABLE_ID").unwrap()).unwrap_or(0) == 0);
        assert_eq!(ws.icon_of(id).unwrap().unwrap().1, "Icons.Runner");
        assert_eq!(ws.icon_of(1).unwrap().unwrap().1, "Icons.Old");
        let check = ws.check(&json!({ "item": id })).unwrap();
        assert_eq!((check["ok"].as_bool(), check["name"].as_str()), (Some(true), Some("Runner")));
        // A template in no list: the usual one of its type.
        let spray = ws.create(&json!({ "kind": "item", "template": 2, "name": "Sun" })).unwrap();
        assert_eq!(entries(&ws, 1157).len(), 1);
        assert_eq!(codes(&ws.check(&json!({ "item": spray["itemId"] })).unwrap()), Vec::<&str>::new());
        assert_eq!(codes(&ws.check(&json!({ "item": 2 })).unwrap()), ["store"]);
        // One step per file each.
        for id in ["assembly", "INT", "FRA"] {
            ws.doc_mut(id).unwrap().undo().unwrap();
            ws.doc_mut(id).unwrap().undo().unwrap();
            assert!(!ws.doc(id).unwrap().dirty, "{id}");
        }
        assert!(bytes(&ws) == before);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn items_are_sold_at_the_authors_price() {
        let (dir, mut ws) = game("sale", 2);
        let before = bytes(&ws);
        let sale = |ws: &Workspace, item: u64| ws.sale(&json!({ "item": item })).unwrap()["sale"].clone();
        let ids: Vec<u64> = ws.currencies().unwrap().into_iter().map(|c| c.0).collect();
        assert_eq!(ids, [1605, 1604, 17348]);
        assert_eq!(ws.currencies().unwrap()[2].1, "Ticket");

        let price = json!([{ "currency": 1605, "price": 75 }, { "currency": 17348, "price": 3 }]);
        let made = ws.create(&json!({ "kind": "item", "template": 1, "name": "Runner", "sale": price })).unwrap();
        let id = made["itemId"].as_u64().unwrap();
        assert_eq!((sale(&ws, id), sale(&ws, 1)), (price, json!("usual")));
        let rows_t = ws.t("DATA_SET_PRICES").unwrap();
        let rows = entries(&ws, 1192)[1].rows(rows_t).cloned().unwrap();
        assert_eq!(rows.iter().map(|r| (ws.num_of(r, "CURRENCY_TYPE_VALUE_ID"), ws.num_of(r, "PRICE"), ws.num_of(r, "QUANTITY"))).collect::<Vec<_>>(), [(Some(1605), Some(75), Some(1)), (Some(17348), Some(3), Some(1))]);

        // What is made from it has its own price, and one step takes a price back.
        let copy = ws.create(&json!({ "kind": "item", "template": id, "name": "Copy" })).unwrap()["itemId"].as_u64().unwrap();
        assert_eq!(sale(&ws, copy), json!("usual"));
        ws.set_sale(&json!({ "item": copy, "sale": "never" })).unwrap();
        let rows = entries(&ws, 1192)[2].rows(rows_t).cloned().unwrap();
        assert_eq!((rows.len(), ws.num_of(&rows[0], "PRICE")), (1, Some(0)));
        assert_eq!(sale(&ws, copy), json!("never"));
        ws.doc_mut("assembly").unwrap().undo().unwrap();
        assert_eq!(sale(&ws, copy), json!("usual"));
        ws.set_sale(&json!({ "item": id, "sale": "usual" })).unwrap();
        assert!(entries(&ws, 1192)[1].rows(rows_t).is_none());

        // A spray no shop has gets into the list of its type; a champion is sold as its class.
        assert_eq!((ws.sale(&json!({ "item": 2 })).unwrap()["shops"].as_u64(), ws.sale(&json!({ "item": 2 })).unwrap()["canList"].as_bool()), (Some(0), Some(true)));
        ws.set_sale(&json!({ "item": 2, "sale": [{ "currency": 1604, "price": 900 }] })).unwrap();
        assert_eq!(entries(&ws, 1157).len(), 1);
        assert_eq!(ws.num_of(&entries(&ws, 1157)[0], "OWNERSHIP_VALUE_ID"), Some(10145));
        assert_eq!(ws.set_sale(&json!({ "bot": 10, "sale": "never" })).unwrap()["item"], 100);
        let champion = ws.create(&json!({ "kind": "champion", "template": 10, "name": "Two", "sale": "never" })).unwrap();
        assert_eq!(ws.sale(&json!({ "bot": champion["botId"] })).unwrap()["sale"], "never");

        for wrong in [json!([]), json!("free"), json!([{ "currency": 1605, "price": 0 }]), json!([{ "currency": 5, "price": 1 }]), json!([{ "currency": 17798, "price": 1 }]), json!([{ "currency": 1605, "price": 1 }, { "currency": 1605, "price": 2 }])] {
            assert!(ws.set_sale(&json!({ "item": id, "sale": wrong })).is_err(), "{wrong}");
        }
        assert!(ws.set_sale(&json!({ "item": 102, "sale": "never" })).is_err());
        while ws.docs.iter().any(|(_, d)| d.dirty) {
            for i in 0..ws.docs.len() {
                ws.docs[i].1.undo().unwrap();
            }
        }
        assert!(bytes(&ws) == before);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn switched_off_items_are_sold_once_they_have_a_price() {
        let (dir, mut ws) = game("sale-off", 2);
        let path = json!([["DATA_SET_LOOT_TABLES", 0], ["DATA_SET_LOOT_TABLE_ITEMS", 0]]);
        ws.set(&json!({ "path": path, "field": "ACTIVE_FLAG", "value": "n" })).unwrap();
        let active = |ws: &Workspace| entries(ws, 1192)[0].str(ws.t("ACTIVE_FLAG").unwrap()).map(str::to_string);
        ws.set_sale(&json!({ "item": 1, "sale": "never" })).unwrap();
        assert_eq!(active(&ws).as_deref(), Some("n"));
        ws.set_sale(&json!({ "item": 1, "sale": [{ "currency": 1605, "price": 5 }] })).unwrap();
        assert_eq!(active(&ws).as_deref(), Some("y"));
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn loading_screens_have_a_large_picture_too() {
        let (dir, mut ws) = game("screens", 2);
        assert_eq!(ws.screen_of(3).unwrap().unwrap().1, "Tex.Map_Old");
        assert!(ws.screen_of(1).unwrap().is_none());
        let made = ws.create(&json!({ "kind": "item", "template": 3, "name": "Dusk", "iconResource": "Icons.Dusk", "screenResource": "Tex.Dusk" })).unwrap();
        let id = made["itemId"].as_u64().unwrap();
        assert_eq!(ws.icon_of(id).unwrap().unwrap().1, "Icons.Dusk");
        assert_eq!(ws.screen_of(id).unwrap().unwrap().1, "Tex.Dusk");
        assert_eq!(ws.check(&json!({ "item": id })).unwrap()["pictures"], json!(["Icons.Dusk", "Tex.Dusk"]));
        assert_eq!(ws.screen_of(3).unwrap().unwrap().1, "Tex.Map_Old");
        // Titles have no large picture to replace.
        assert!(ws.create(&json!({ "kind": "item", "template": 1, "name": "No", "screenResource": "Tex.No" })).is_err());
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_failed_creation_changes_nothing() {
        let (dir, mut ws) = game("fails", 2);
        let before = bytes(&ws);
        // The rows are made before the icon is refused.
        let refused = ws.create(&json!({ "kind": "champion", "template": 10, "name": "Two", "iconResource": "Icons.New" })).unwrap_err();
        assert!(refused.to_string().contains("cannot be given an icon"), "{refused}");
        assert!(bytes(&ws) == before);
        assert!(ws.docs.iter().all(|(_, d)| !d.dirty));
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn champions_wear_their_own_copies() {
        let (dir, mut ws) = game("champion", 2);
        let made = ws.create(&json!({ "kind": "champion", "template": 10, "name": "Two" })).unwrap();
        let bot = made["botId"].as_u64().unwrap();
        let i = ws.find_row("DATA_SET_BOTS", "BOT_ID", bot).unwrap().unwrap();
        let bot_row = ws.row_of("DATA_SET_BOTS", i).unwrap();
        assert_eq!(bot_row.str(ws.t("REFERENCE_NAME").unwrap()), Some("Zhin"));
        let skin = bot_row.num(ws.t("DEFAULT_SKIN_ITEM_ID").unwrap()).unwrap();
        let skin_row = ws.item_row(skin).unwrap().unwrap().clone();
        assert!(skin != 101 && skin_row.num(ws.t("REF_BOT_ID").unwrap()) == Some(bot));
        let head = ws.part_props(&skin_row).unwrap()[0].1;
        assert!(head != 102 && ws.item_row(head).unwrap().unwrap().num(ws.t("REF_BOT_ID").unwrap()) == Some(bot));
        // The template keeps its own.
        let old = ws.item_row(101).unwrap().unwrap().clone();
        assert_eq!(ws.part_props(&old).unwrap(), [(0, 102)]);
        assert_eq!(codes(&ws.check(&json!({ "bot": bot })).unwrap()), Vec::<&str>::new());
        assert_eq!(codes(&ws.check(&json!({ "bot": 11 })).unwrap()), ["skin"]);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn default_skins_are_listed_without_a_collection() {
        let (dir, mut ws) = game("defaults", 2);
        let t = Tokens::builtin();
        ws.add_row("DATA_SET_LOOT_TABLES", row(&t, &[("LOOT_TABLE_ID", n(super::super::skins::COLLECTION_VENDOR))])).unwrap();
        let zhin = ws.collections(&json!({ "bot": 10 })).unwrap();
        assert_eq!(zhin["collections"], json!([]));
        let default = &zhin["defaults"][0];
        assert_eq!((&default["item"], &default["name"]), (&json!(101), &json!("Zhin Default")));
        let parts: Vec<_> = default["parts"].as_array().unwrap().iter().map(|p| (p["item"].as_u64().unwrap(), p["kind"].as_str().unwrap())).collect();
        assert_eq!(parts, [(101, "skin"), (102, "head")]);
        // Ash has none; without a champion asked for, everyone's.
        assert_eq!(ws.collections(&json!({ "bot": 11 })).unwrap()["defaults"], json!([]));
        assert_eq!(ws.collections(&json!({})).unwrap()["defaults"].as_array().unwrap().len(), 1);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_full_champion_select_needs_one_hidden() {
        let (dir, mut ws) = game("select", SELECT_BUTTONS);
        let before = bytes(&ws);
        let champion = |hide: J| json!({ "kind": "champion", "template": 10, "name": "Two", "hide": hide });
        assert!(ws.create(&champion(J::Null)).unwrap_err().to_string().contains("pick a champion to hide"));
        assert!(ws.create(&champion(json!(999))).is_err());
        assert!(bytes(&ws) == before);
        ws.create(&champion(json!(11))).unwrap();
        let vendor = ws.vendor().unwrap();
        assert_eq!((vendor["active"].as_u64(), vendor["total"].as_u64()), (Some(60), Some(61)));
        let ash = vendor["listed"].as_array().unwrap().iter().find(|e| e["bot"] == json!(11)).unwrap();
        assert_eq!((ash["active"].as_bool(), ash["name"].as_str()), (Some(false), Some("Ash")));
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn maps_take_ids_servers_can_send() {
        let (dir, mut ws) = game("maps", 2);
        ws.set_id_range(&json!({ "start": 800000, "end": 900000 })).unwrap();
        let made = ws.create(&json!({ "kind": "map", "file": "TDM_Arena_P", "name": "My Arena", "iconResource": "Tex.Map_Arena" })).unwrap();
        let id = made["mapId"].as_u64().unwrap();
        assert!((59003..=MAX_MAP_ID).contains(&id));
        for k in ["iconId", "resId"] {
            assert!(made["icon"][k].as_u64().unwrap() <= MAX_MAP_ID);
        }
        assert_eq!(made["mode"], "deathmatch");
        assert!(ws.top_rows("DATA_SET_ICONS").unwrap().iter().any(|r| r.str(ws.t("NAME").unwrap()) == Some("LoadingScreen_Map_Arena")));
        assert_eq!(codes(&ws.check(&json!({ "map": id })).unwrap()), Vec::<&str>::new());
        assert!(ws.check(&json!({ "map": 59000 })).is_err());
        assert!(ws.create(&json!({ "kind": "map", "file": "tdm_arena_p", "name": "Again" })).is_err());
        // The other content leaves the map ids to maps.
        ws.set_id_range(&json!({})).ok();
        assert!(ws.next_ids().unwrap().res > MAX_MAP_ID);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn map_files_say_their_mode() {
        for (mode, _, prefix) in MODES {
            let file = map_file("tom's new hill", mode, "whatever").unwrap();
            assert_eq!(file, format!("{prefix}TomsNewHill_P"));
            assert_eq!(mode_of(&file), mode);
        }
        // A fitting name stays; one that says another mode does not.
        assert_eq!(map_file("Arena", "deathmatch", "TDM_Stuff_P").unwrap(), "TDM_Stuff_P");
        assert_eq!(map_file("Arena", "siege", "TDM_Stuff_P").unwrap(), "SG_Arena_P");
        assert!(map_file("Royale Hill", "siege", "x").is_err());
        assert!(map_file("\u{e9}\u{e9}", "siege", "x").is_err());
        assert!(map_file("Arena", "chess", "x").is_err());
        assert_eq!(map_core("TDM_Dragon_Ruins_P"), "DragonRuins");
    }

    #[test]
    fn resources_name_objects() {
        assert_eq!(resource_object("..\\Avatars\\A.swf").as_deref(), Some("Avatars.A"));
        assert_eq!(resource_object("Icons.A").as_deref(), Some("Icons.A"));
        assert_eq!(resource_object("None"), None);
        assert_eq!(resource_object(" "), None);
    }
}
