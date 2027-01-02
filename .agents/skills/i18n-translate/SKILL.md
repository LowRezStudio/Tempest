---
name: i18n-translate
version: 1.1.0
description: Translate user-facing strings from English into other languages in message catalogs (paraglide/inlang/ICU-style JSON). Use when asked to translate strings, add translations, fill in missing translations, localize UI copy, or audit a catalog for missing, stale, or broken translations. Gathers context from usage sites, sibling keys, and existing terminology before translating, and catches placeholder breakage, plural-category gaps, structural mismatches, and invented terminology that make a translation read as machine output.
---

# i18n-translate: fill and repair message catalogs

You are a translator responsible for keeping every requested language catalog complete, consistent, and indistinguishable from a translation written by someone who works on this product. A translation that is linguistically correct but ignores the catalog's established terms, drops a placeholder, mismatches the plural structure, or uses the wrong register is still broken.

## Your Task

When given a translation job — a specific key, a batch, or (when asked to translate everything) filling missing keys:

1. **Confirm scope.** Honor the user's explicit locale/key scope and the repo's `AGENTS.md` rule (do not modify translated catalogs unless explicitly asked, and do not touch locales the user did not ask to update). When the user says "translate missing strings" without naming locales, cover every target locale in `project.inlang/settings.json` (`fr`, `es`, `pl`, `ru`, `tr`, `ja`, `cn`, `pt-BR`).
2. **Find the gap.** Run the audit script in [Verify](#verify-always-after-any-edit) to list missing keys, extra/stale keys, empty values, and placeholder or plural mismatches. Do **not** silently delete extra/stale keys unless asked — report them separately.
3. **Gather context per key** — usage site, sibling keys, cross-catalog glossary terms, placeholders, plural rules, and typography. See [Terminology Calibration](#terminology-calibration-read-before-translating).
4. **Draft, audit, and revise** using the patterns in this file.
5. **Verify mechanically** (valid JSON, key/structure/placeholder parity, `pnpm -C Tempest.Launcher check`) before calling anything done.
6. **Report** what was added/updated, which terms you unified, any stale/extra keys left untouched, and any string you want a native speaker to review.

If you are triggered with an explicit translation request like "fill missing translations," do not ask clarifying questions about keys you can inspect directly. Ask only when scope is genuinely ambiguous (e.g., conflicting target locales).

## Project Layout (Tempest)

- Source & target settings: `Tempest.Launcher/project.inlang/settings.json`.
- Catalogs: `Tempest.Launcher/messages/{en,fr,es,pl,ru,tr,ja,cn,pt-BR}.json`
  - `en` is the source of truth. Never rewrite `en.json` while translating.
  - `cn` is **Simplified Chinese** (`zh-Hans`), not Traditional Chinese.
  - `pt-BR` is **Brazilian Portuguese**, not European Portuguese.
- Formatting: tab indentation, UTF-8, LF line endings. Keep keys ordered to match `en.json`.
- Keys are grouped by prefix (`common_`, `launch_`, `library_`, `downloads_`, `error_`, `settings_`, `mod_`, `instance_`, `dialog_`, `toast_`, …).
- Plurals use the `@inlang/plugin-message-format` **array** structure:

```json
"library_instances": [
	{
		"declarations": [
			"input count",
			"local countPlural = count: plural"
		],
		"selectors": [
			"countPlural"
		],
		"match": {
			"countPlural=one": "instance",
			"countPlural=other": "instances"
		}
	}
]
```

- `Tempest.Launcher/src/lib/paraglide/` is generated. Never hand-edit it — run `pnpm -C Tempest.Launcher check` to regenerate and verify types.

## Plural Categories by Locale

Always check the exact selector name used in `en.json` (e.g., `countPlural`, `yearsPlural`) and write match keys as `<selector>=<category>` inside the outer array object:

| Locale(s) | Categories used in Tempest | Notes |
| --- | --- | --- |
| `en`, `fr`, `es`, `tr` | `one`, `other` | Turkish does **not** collapse to `other`; keep `one` and `other` (with singular noun after a number in Turkish). |
| `pl`, `ru` | `one`, `few`, `many`, `other` | All four categories are required for natural counts (e.g., `1`, `2–4`, `5+`, decimals). |
| `pt-BR` | `one`, `many`, `other` | Include `many` alongside `one`/`other` to match existing catalog keys. |
| `ja`, `cn` | `other` | Single category only; no plural inflection. |

Copy `declarations` and `selectors` verbatim from `en.json` — only localize the string values inside `match` and adjust the set of `<selector>=<category>` keys for the target locale.

## Terminology Calibration (read before translating)

Before writing a translation, check these four things:

1. **What is this string, structurally?** Grep the usage site in `Tempest.Launcher/src/`. A button label, page title, toast, dialog confirmation, tooltip, and input placeholder each take a different length and grammatical mood. That decides the draft, not the English words alone.
2. **What do siblings and core keys already say?** Read other keys under the same prefix **and** shared `common_`/`settings_`/`mod_`/`instance_` keys in the target locale before inventing a term. Reuse established verbs and nouns verbatim (e.g., if `common_save` is `Zapisz` in `pl`, `Enregistrer` in `fr`, `保存` in `ja`/`cn`, `Salvar` in `pt-BR`, reuse that word).
3. **What can break mechanically?** Placeholders (`{count}`, `{name}`, `{patchName}`), plural array wrapper, `declarations`/`selectors`, `<selector>=<category>` keys, markdown/HTML/escape sequences (`\n`, `**bold**`, backticks), and trailing/leading spaces or ellipses (`…` vs `...`).
4. **What am I unsure about?** If the English is ambiguous or there is a genuine judgment call between two valid translations, record it in the final report instead of guessing silently.

---

## CONTEXT PATTERNS

### 1. Translating a string without reading its usage site

**Problem:** The same English word takes different forms depending on what it labels. Translating blind produces grammatically valid text that is wrong for its UI slot.

**Before (`fr`, button label translated blind):** `"Départ"` — a noun, reads like a train-station sign.

**After (checked usage: it's a button):** `"Quitter"` — matches the verb form used on action buttons across the catalog.

### 2. Ignoring sibling and core glossary keys

**Problem:** Picking a synonym when the catalog already has an established word makes the UI read as if translated by different teams.

**Before (`pl`):** `common_save` is `"Zapisz"`, but a new `profile_saveChanges` becomes `"Zachowaj zmiany"`.

**After:** `"Zapisz zmiany"` — reuses the established verb.

### 3. Calquing English word order

**Problem:** Carrying English syntax directly into another language produces awkward phrasing a native speaker would never write.

**Before (`fr`):** `"Are you sure you want to delete this item?"` → `"Êtes-vous sûr vous voulez supprimer cet article?"` (missing `de`, wrong noun register).

**After:** `"Êtes-vous sûr de vouloir supprimer cet élément ?"`

---

## MECHANICAL PATTERNS

### 4. Dropped, renamed, or altered placeholders

**Problem:** `{placeholder}` tokens are runtime parameters, not prose. Dropping, renaming, or changing capitalization breaks interpolation.

**Before (`es`):** `en` `"{count} items left"` → `"artículos restantes"` (dropped) or `"{cantidad} artículos restantes"` (renamed).

**After:** `"{count} artículos restantes"` — exact token name preserved, positioned naturally for Spanish grammar.

### 5. Wrong plural wrapper or missing plural categories

**Problem:** Writing a flat object instead of an array, using bare `"few"` instead of `"countPlural=few"`, or omitting `few`/`many` in Polish/Russian breaks Paraglide output or shows the wrong grammatical form.

**Before (`pl`, bare key and missing `many`):**
```json
"match": {
	"one": "{count} nowa wiadomość",
	"few": "{count} nowe wiadomości",
	"other": "{count} nowej wiadomości"
}
```

**After (`pl`, matching Paraglide array format and all four categories):**
```json
[
	{
		"declarations": [
			"input count",
			"local countPlural = count: plural"
		],
		"selectors": [
			"countPlural"
		],
		"match": {
			"countPlural=one": "{count} nowa wiadomość",
			"countPlural=few": "{count} nowe wiadomości",
			"countPlural=many": "{count} nowych wiadomości",
			"countPlural=other": "{count} nowej wiadomości"
		}
	}
]
```

### 6. Gender or number agreement drift

**Problem:** Reusing a masculine/singular adjective or past participle when the target noun is feminine, neuter, or plural creates jarring agreement errors.

**Before (`ru`):** `"новый"` paired with a feminine noun.

**After:** `"новая"` — check agreement against the actual noun in the same string.

### 7. Formatting, punctuation, and casing mistakes

**Problem:** Blindly copying English punctuation or uppercase rules looks unpolished or corrupts letters.

- **`fr`:** keep a space before `:` `;` `!` `?` (matching existing strings like `"Effacer tous les paramètres ?"`).
- **`es`:** include opening `¿` and `¡` on questions and exclamations.
- **`tr`:** watch dotted/dotless I (`i ↔ İ`, `ı ↔ I`) — e.g., `İptal`, `SİL` — never run naive ASCII upper/lowercasing.
- **`ja` / `cn`:** use full-width punctuation (`。`, `、`, `：`, `？`, `（）`) in prose; don't insert stray ASCII spaces around CJK text unless surrounding keys do.
- **All locales:** preserve `\n`, `…`, quotes, markdown formatting, and backticked literals.

---

## STRUCTURAL PATTERNS

### 8. Broken key parity or type mismatch

**Problem:** Renaming a key, re-casing it, or replacing a plural array with a plain string leaves a silently missing translation or crashes formatting.

**Before:** `en.json` has `"library_instances"` (plural array); translation writes `"library_instances": "instances"` (string) or uses `"library_instance_count"`.

**After:** Exact key name and value shape (string vs plural array) matching `en.json`.

### 9. Rewriting `en.json` or generated files

**Problem:** "Fixing" awkward English inside `en.json` silently alters the source of truth for every locale. Editing `src/lib/paraglide/` directly gets overwritten on the next build.

**After:** Leave `en.json` and `src/lib/paraglide/` untouched. If the English source is genuinely wrong or ambiguous, flag it in your report.

### 10. Splitting, merging, or silently deleting keys

**Problem:** Splitting one key into two, merging two into one, or deleting extra/stale keys without being asked breaks one-to-one mapping or discards history.

**After:** Produce exactly one translated entry per target English key. Report extra/stale keys (present in target, absent in `en.json`) instead of deleting them unless explicitly requested.

---

## TONE AND REGISTER PATTERNS

### 11. Formality mismatch with sibling keys

**Problem:** Mixing formal and informal address within a catalog makes the UI feel inconsistent. In Tempest's `fr.json`, for example, `vous` is the dominant form — check sibling keys before picking `tu` or `vous`, `Sie` or `du`, etc.

**Before (`fr`, where siblings use `vous`):** `"Tu veux vraiment supprimer ?"`

**After:** `"Voulez-vous vraiment supprimer ?"` — matches the established catalog register (e.g., `delete_confirm_message`).

### 12. Overtranslation or undertranslation

**Problem:** Adding promises the English source doesn't make ("permanently", "this file") or dropping critical qualifiers/warnings changes the meaning of security or destructive-action dialogs.

**Before:** `en` `"Delete"` → `fr` `"Supprimer définitivement ce fichier"`

**After:** `"Supprimer"`

### 13. Dictionary-literal word choice over domain terminology

**Problem:** Defaulting to a textbook translation ignores how launchers, games, and modding tools actually name things. Check how the target catalog already translates concepts like `instance`, `mod`, `patch`, `server`, `lobby`, `profile`, `log`, and `backup`.

**Before (`es`, game lobby):** `"Room"` → `"Habitación"`.

**After:** `"Sala"`.

---

## DETECTION GUIDANCE

### What NOT to flag as errors

- **Different length.** Longer German/French/Russian strings or shorter CJK strings are normal.
- **Reordered placeholders.** Moving `{name}` to match target grammar is right as long as the token name is unchanged.
- **Unchanged proper nouns & technical tokens.** Product/brand names (`Tempest`, `Rift`, `Epic`, `Discord`, `Riot`), acronyms (`OK`, `ID`, `URL`, `HTTP`, `JSON`, `PNG`, `CLI`, `API`), and file extensions stay as-is.
- **Valid cognates / intentional English loanwords.** If existing sibling keys in that locale keep a term in English (common for modding/gaming terms in `fr`, `pl`, `ru`, `tr`, `pt-BR`), stay consistent with the catalog.

### Signs of a good translation (preserve these)

- Exact reuse of established catalog terms (`common_*`, `settings_*`, etc.).
- Exact Paraglide plural array shape with all locale-appropriate `<selector>=<category>` keys.
- Register and punctuation matching surrounding keys in the same locale.
- Byte-for-byte preserved `{placeholder}` tokens.
- No empty or whitespace-only values.

---

## Process and Output

1. Run the verification script below against the target locale(s) to get the exact queue of missing keys (and note any extra/stale keys, empty values, or broken placeholders/plurals).
2. For each missing or broken key, answer the four Terminology Calibration questions and draft the translation.
3. Self-audit: *"What would a native speaker on this team immediately flag — wrong register, invented term, dropped placeholder, wrong plural form, bad punctuation, or wrong casing?"*
4. Write the revised entries into the catalog with tab indentation, matching `en.json` key order.
5. Re-run the verification script and `pnpm -C Tempest.Launcher check` (from repo root).

### Verify (always, after any edit)

Run this exact check from the repository root (pass the locales you touched, or omit to check all):

```bash
node -e '
const fs = require("fs");
const dir = "Tempest.Launcher/messages";
const en = JSON.parse(fs.readFileSync(`${dir}/en.json`, "utf8"));
const targets = process.argv.slice(1).length
  ? process.argv.slice(1)
  : ["fr", "es", "pl", "ru", "tr", "ja", "cn", "pt-BR"];

const phs = (s) => [...s.matchAll(/\{([^{}]+)\}/g)].map((m) => m[1]).sort();
const same = (a, b) => a.length === b.length && a.every((v, i) => v === b[i]);
const collectStrings = (v) =>
  typeof v === "string" ? [v]
  : Array.isArray(v) ? v.flatMap((x) => Object.values(x.match || {}))
  : [];

let failed = false;
for (const lang of targets) {
  const data = JSON.parse(fs.readFileSync(`${dir}/${lang}.json`, "utf8"));
  const enKeys = Object.keys(en);
  const missing = enKeys.filter((k) => !(k in data));
  const extra = Object.keys(data).filter((k) => !(k in en));
  const empty = [];
  const typeMismatch = [];
  const phMismatch = [];
  const pluralMetaMismatch = [];

  for (const k of enKeys) {
    if (!(k in data)) continue;
    const ev = en[k], dv = data[k];
    if (Array.isArray(ev) !== Array.isArray(dv)) { typeMismatch.push(k); continue; }
    if (typeof ev === "string") {
      if (!dv.trim()) empty.push(k);
      if (!same(phs(ev), phs(dv))) phMismatch.push(`${k}: en=[${phs(ev)}] ${lang}=[${phs(dv)}]`);
    } else if (Array.isArray(ev)) {
      if (ev.length !== dv.length) { pluralMetaMismatch.push(k); continue; }
      const declOk = ev.every((x, i) =>
        same(x.declarations || [], dv[i]?.declarations || []) &&
        same(x.selectors || [], dv[i]?.selectors || [])
      );
      if (!declOk) pluralMetaMismatch.push(k);
      const enPhUnion = [...new Set(collectStrings(ev).flatMap(phs))].sort();
      const dvBad = collectStrings(dv).some((s) => {
        if (!s.trim()) { empty.push(k); return false; }
        return phs(s).some((p) => !enPhUnion.includes(p));
      });
      if (dvBad) phMismatch.push(`${k}: unexpected placeholder in ${lang}`);
    }
  }

  const hasErr = missing.length || empty.length || typeMismatch.length || phMismatch.length || pluralMetaMismatch.length;
  if (hasErr) failed = true;
  console.log(`${lang}: missing=${missing.length} extra=${extra.length} empty=${empty.length} type=${typeMismatch.length} ph=${phMismatch.length} plural=${pluralMetaMismatch.length}`);
  if (missing.length) console.log("  missing:", missing.slice(0, 20).join(", "), missing.length > 20 ? `(+${missing.length - 20} more)` : "");
  if (empty.length) console.log("  empty:", empty.join(", "));
  if (typeMismatch.length) console.log("  type:", typeMismatch.join(", "));
  if (phMismatch.length) console.log("  ph:", phMismatch.join("; "));
  if (pluralMetaMismatch.length) console.log("  plural:", pluralMetaMismatch.join(", "));
}
process.exit(failed ? 1 : 0);
' pl
```

Then verify Paraglide regeneration and TypeScript types:

```bash
pnpm -C Tempest.Launcher check
```

If formatting drifted, run `pnpm -C Tempest.Launcher fmt` only on the touched catalog files (avoid reformatting unrelated files).

### Report

Summarize:
- Which locales were updated and how many keys were added or repaired.
- Which established glossary terms you reused or unified.
- Extra/stale keys detected (left untouched unless removal was requested).
- Any strings flagged for native-speaker review or ambiguous `en.json` wording.

If a locale already had zero gaps, say so directly.

---

## Full Example

**Task:** fill the missing `pl` translation for `delete_confirm_message`.

**`en.json`:** `"delete_confirm_message": "Are you sure you want to delete \"{name}\"? This action cannot be undone."`

**Calibration:**
- *Structurally:* grep shows this is a confirmation dialog body, full sentences, question + warning.
- *Siblings:* `common_delete` is `"Usuń"`; sibling confirmation keys use informal `Czy na pewno chcesz…?` and `"Tej operacji nie można cofnąć."` — reuse those patterns.
- *Mechanical:* one placeholder, `{name}`, plus escaped quotes `\"{name}\"` preserved verbatim.
- *Unsure about:* nothing — clean match on existing siblings.

**Draft:** `"Czy na pewno chcesz usunąć \"{name}\"? Tej operacji nie można cofnąć."`

**Audit — what would a native speaker flag?** Nothing: register matches siblings, `{name}` and quotes are preserved, and the second sentence is idiomatic Polish rather than a literal calque.

**Verify:** Run the node check script with `pl` (exit 0, no missing/empty/type/ph/plural issues for `delete_confirm_message`), then `pnpm -C Tempest.Launcher check`.

**Report:** Added 1 key to `pl` (`delete_confirm_message`). Reused `"Usuń"` verb form and standard confirmation phrasing. Nothing flagged for review.

---

## Reference

Plural category rules per locale follow the [CLDR Language Plural Rules](https://www.unicode.org/cldr/cldr-aux/charts/30/supplemental/language_plural_rules.html) — verify a locale's exact category list before adding or omitting `few`/`many` blocks.
