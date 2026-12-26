//! What a mod's details must be, as the launcher's cooker, the CLI and the
//! repository (mods.lowrezstudio.com) check them (a port of the Electron
//! Studio's `modmeta.ts`): the id, the version (semver without build
//! metadata), dependency entries (`id` + an optional version requirement),
//! the icon (a real PNG up to 1 MB) and the summary's length.

/// The longest summary the repository lists.
pub const MAX_SUMMARY: usize = 140;

/// The longest name the website shows; it cuts the rest.
pub const MAX_NAME: usize = 100;

/// Why the website would drop this author link: it keeps http(s) addresses without spaces, up to 500 characters.
pub fn author_link_problem(url: &str) -> Option<String> {
    let url = url.trim();
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"));
    match rest {
        _ if url.is_empty() => None,
        Some(r) if !r.is_empty() && r.len() <= 500 && !r.contains(char::is_whitespace) => None,
        _ => Some("The author link must be a web address starting with https:// (the website leaves it out otherwise)".into()),
    }
}

/// Where a mod can be installed, as its manifest says it.
pub const SIDES: [&str; 3] = ["client", "server", "both"];

/// Tags a listing keeps.
pub const MAX_TAGS: usize = 8;

/// The tags typed, comma separated: trimmed, lower-cased, empties and repeats left out.
pub fn tags(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in text.split(',').map(|t| t.trim().to_lowercase()).filter(|t| !t.is_empty()) {
        if !out.contains(&t) {
            out.push(t);
        }
    }
    out
}

/// Why the repository would refuse these tags: at most 8, each 2 to 24 of a-z, 0-9 and -.
pub fn tags_problem(text: &str) -> Option<String> {
    let tags = tags(text);
    if let Some(bad) = tags.iter().find(|t| !(2..=24).contains(&t.len()) || !t.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')) {
        Some(format!("The tag \"{bad}\" is not one the website takes: 2 to 24 letters a-z, digits and dashes"))
    } else if tags.len() > MAX_TAGS {
        Some(format!("{} tags: the website keeps {MAX_TAGS} at most", tags.len()))
    } else {
        None
    }
}

/// Why the repository would refuse this source link: an https address up to 500 characters.
pub fn repository_problem(url: &str) -> Option<String> {
    let url = url.trim();
    if url.is_empty() {
        None
    } else if !url.starts_with("https://") {
        Some("The source link must start with https://".into())
    } else if url.len() > 500 {
        Some("The source link is longer than 500 characters".into())
    } else {
        None
    }
}

/// The longest text the repository keeps about how generative AI was used.
pub const MAX_AI_DISCLOSURE: usize = 1000;

/// The text's length as the website and the CLI count it: in UTF-16 units.
pub fn ai_length(text: &str) -> usize {
    text.trim().encode_utf16().count()
}

/// Why the repository would refuse this generative AI disclosure.
pub fn ai_problem(used: Option<bool>, text: &str) -> Option<String> {
    match ai_length(text) {
        _ if used != Some(true) => None,
        0 => Some("Say how generative AI was used".into()),
        n if n > MAX_AI_DISCLOSURE => Some(format!("What it says about generative AI is longer than {MAX_AI_DISCLOSURE} characters")),
        _ => None,
    }
}

/// What `mod publish` is told about generative AI. Never answered sends nothing: an update then keeps
/// what the mod's page says, which may have been written on the website.
pub fn ai_args(used: Option<bool>, text: &str) -> Vec<String> {
    match used {
        Some(true) => vec!["--ai-disclosure".into(), text.trim().into()],
        Some(false) => vec!["--no-ai-disclosure".into()],
        None => Vec::new(),
    }
}

/// The largest icon a package may carry.
pub const MAX_ICON_BYTES: usize = 1024 * 1024;

/// 2 to 64 of lowercase letters, digits, dots, dashes and underscores, starting with a letter or digit.
pub fn id_ok(id: &str) -> bool {
    let b = id.as_bytes();
    (2..=64).contains(&b.len()) && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit()) && b.iter().all(|&c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'.' | b'_' | b'-'))
}

/// `0`, or digits without a leading zero.
fn numeric(p: &str) -> bool {
    !p.is_empty() && p.bytes().all(|c| c.is_ascii_digit()) && (p == "0" || !p.starts_with('0'))
}

/// A pre-release identifier: numeric (no leading zero), or alphanumerics and dashes with a non-digit.
fn pre_ident(p: &str) -> bool {
    !p.is_empty() && p.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-') && (numeric(p) || p.bytes().any(|c| !c.is_ascii_digit()))
}

/// A package version: 1.2.3 or 1.2.3-beta.1 (no build metadata: nothing orders it).
pub fn is_semver(v: &str) -> bool {
    let (core, pre) = match v.split_once('-') {
        Some((c, p)) => (c, Some(p)),
        None => (v, None),
    };
    let parts: Vec<&str> = core.split('.').collect();
    parts.len() == 3 && parts.iter().all(|p| numeric(p)) && pre.is_none_or(|p| p.split('.').all(pre_ident))
}

/// The semver nearest to what was typed (`v1.2` → `1.2.0`, `1.0 beta_2` →
/// `1.0.0-beta.2`), or `None` when nothing in it reads as a version.
pub fn to_semver(text: &str) -> Option<String> {
    let text = text.split('+').next().unwrap_or_default().trim_start();
    let lower = text.to_ascii_lowercase();
    let rest = if lower.starts_with("version") {
        &text[7..]
    } else if lower.starts_with('v') {
        &text[1..]
    } else {
        text
    }
    .trim_start();
    // Up to three numbers separated by . , or _ (more are dropped), then a pre-release.
    let mut nums: Vec<String> = Vec::new();
    let mut i = 0;
    let b = rest.as_bytes();
    loop {
        let start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if start == i {
            break;
        }
        nums.push(rest[start..i].to_string());
        if i < b.len() && matches!(b[i], b'.' | b',' | b'_') && b.get(i + 1).is_some_and(|c| c.is_ascii_digit()) {
            i += 1;
        } else {
            break;
        }
    }
    if nums.is_empty() {
        return None;
    }
    let strip = |n: &str| {
        let t = n.trim_start_matches('0');
        if t.is_empty() { "0".to_string() } else { t.to_string() }
    };
    let core: Vec<String> = (0..3).map(|k| nums.get(k).map(|n| strip(n)).unwrap_or_else(|| "0".into())).collect();
    let pre: Vec<String> = rest[i..].split(|c: char| !c.is_ascii_alphanumeric()).filter(|p| !p.is_empty()).map(|p| if p.bytes().all(|c| c.is_ascii_digit()) { strip(p) } else { p.to_string() }).collect();
    let v = if pre.is_empty() { core.join(".") } else { format!("{}-{}", core.join("."), pre.join(".")) };
    is_semver(&v).then_some(v)
}

/// One comparator of a requirement: `>=1.2`, `^1`, `~1.2.3`, `1.2.x`, a bare version…
fn comparator(t: &str) -> bool {
    let t = ["==", ">=", "<=", ">", "<", "=", "^", "~"].iter().find_map(|op| t.strip_prefix(op)).unwrap_or(t).trim_start();
    let (core, pre) = match t.split_once('-') {
        Some((c, p)) => (c, Some(p)),
        None => (t, None),
    };
    let parts: Vec<&str> = core.split('.').collect();
    if parts.is_empty() || parts.len() > 3 || !parts[0].bytes().all(|c| c.is_ascii_digit()) || parts[0].is_empty() {
        return false;
    }
    if !parts[1..].iter().all(|p| *p == "x" || *p == "*" || (!p.is_empty() && p.bytes().all(|c| c.is_ascii_digit()))) {
        return false;
    }
    match pre {
        // A pre-release needs the full version (1.2.3-beta, not 1.2-beta).
        Some(p) => parts.len() == 3 && parts[1..].iter().all(|x| x.bytes().all(|c| c.is_ascii_digit())) && !p.is_empty() && p.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'.' || c == b'-'),
        None => true,
    }
}

fn requirement_ok(r: &str) -> bool {
    let r = r.trim();
    if r.is_empty() || r == "*" {
        return true;
    }
    r.split("||").all(|part| {
        let tokens: Vec<&str> = part.split([' ', ',', '\t']).filter(|t| !t.is_empty()).collect();
        !tokens.is_empty() && tokens.iter().all(|t| comparator(t))
    })
}

/// Why a dependency line is not one the repository accepts: a mod id (or
/// `tempest`, the launcher) then an optional requirement such as `>=1.0.0`,
/// `^2`, `~1.2` or `>=1.0 <2.0`.
/// The mod id a dependency line names, lower-cased (`Foo >=1.0` → `foo`).
pub fn dependency_id(line: &str) -> Option<String> {
    let line = line.trim();
    let end = line.find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))).unwrap_or(line.len());
    (end > 0).then(|| line[..end].to_ascii_lowercase())
}

pub fn dependency_problem(line: &str) -> Option<String> {
    let line = line.trim();
    let end = line.find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))).unwrap_or(line.len());
    if end == 0 {
        return Some(format!("\"{line}\" does not start with a mod id"));
    }
    let id = line[..end].to_ascii_lowercase();
    if id != "tempest" && !id_ok(&id) {
        return Some(format!("\"{}\" is not a mod id", &line[..end]));
    }
    let req = line[end..].trim();
    if !req.is_empty() && (!req.starts_with(['<', '>', '=', '^', '~', '*', '0', '1', '2', '3', '4', '5', '6', '7', '8', '9']) || !requirement_ok(req)) {
        return Some(format!("\"{req}\" is not a version requirement (for example >=1.0.0, ^2 or ~1.2)"));
    }
    None
}

/// Why a line cannot be in the list of mods this one does not work with: written like a dependency, and never the launcher.
pub fn incompatible_problem(line: &str) -> Option<String> {
    if dependency_id(line).as_deref() == Some("tempest") {
        return Some("tempest is the launcher, not a mod".into());
    }
    dependency_problem(line)
}

/// Why a file cannot be a package's icon: packages carry it as `icon.png`, so it must really be one, and small.
pub fn icon_problem(data: &[u8]) -> Option<String> {
    if !data.starts_with(&[0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]) {
        return Some("The icon must be a PNG image".into());
    }
    if data.len() > MAX_ICON_BYTES {
        return Some(format!("The icon is {:.2} MB; it may be 1 MB at most", data.len() as f64 / (1024.0 * 1024.0)));
    }
    None
}

/// True when the repository refused the credentials (log in again, not a generic error).
pub fn is_auth_error(message: &str) -> bool {
    let m = message.to_ascii_lowercase();
    ["no api key", "unauthorized", "401", "403"].iter().any(|k| m.contains(k))
}

/// What `tempest mod publish --json` reports.
#[derive(Clone, Debug, Default)]
pub struct Published {
    pub state: String,
    pub mod_id: Option<String>,
    pub version: Option<String>,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}

/// The outcome printed by `mod publish --json`, or `None` when stdout holds none.
pub fn parse_publish(stdout: &str) -> Option<Published> {
    let v: serde_json::Value = serde_json::from_str(stdout.trim()).ok()?;
    let state = v["state"].as_str()?.to_string();
    let r = &v["result"];
    let list = |k: &str| r[k].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(str::to_string)).collect();
    Some(Published { state, mod_id: r["modId"].as_str().map(str::to_string), version: r["version"].as_str().map(str::to_string), errors: list("errors"), warnings: list("warnings") })
}

/// A game patch the launcher knows: its `versions.json`, which the website's pickers read too.
pub struct Patch {
    pub version: String,
    pub name: String,
}

/// Every released patch, oldest first. The list ends with a placeholder for the next
/// patch, named "Unreleased": it is left out, as on the website.
pub fn patches() -> &'static [Patch] {
    static LIST: std::sync::OnceLock<Vec<Patch>> = std::sync::OnceLock::new();
    LIST.get_or_init(|| {
        let all: serde_json::Value = serde_json::from_str(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../Tempest.Launcher/src/lib/data/versions.json"))).unwrap_or_default();
        let mut list: Vec<Patch> = all
            .as_array()
            .into_iter()
            .flatten()
            .filter(|p| p["name"] != "Unreleased")
            .filter_map(|p| Some(Patch { version: p["version"].as_str()?.to_string(), name: p["name"].as_str().unwrap_or_default().to_string() }))
            .collect();
        list.sort_by_key(|p| order(&p.version));
        list
    })
}

/// Whether `version` is one of the known released patches.
pub fn known_patch(version: &str) -> bool {
    patches().iter().any(|p| p.version == version)
}

/// A patch version's place: "major.minor[.build]" rise with release date, so a bound that is no
/// known patch ("from 1.0") still lands where expected.
pub fn order(version: &str) -> u64 {
    let mut parts = version.split('.').map(|p| p.trim().parse::<u64>().unwrap_or(0));
    parts.next().unwrap_or(0) * 1_000_000 + parts.next().unwrap_or(0) * 10_000 + parts.next().unwrap_or(0)
}

/// The game patches a mod works with, as `mod publish` takes them: picked patches, or one range
/// (no end: and later).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Compat {
    pub patches: Vec<String>,
    pub from: Option<String>,
    pub to: Option<String>,
}

impl Compat {
    /// From the saved details: patches comma separated, the range's ends.
    pub fn parse(patches: &str, from: &str, to: &str) -> Compat {
        let some = |s: &str| Some(s.trim().to_string()).filter(|s| !s.is_empty());
        Compat { patches: patches.split(',').filter_map(some).collect(), from: some(from), to: some(to) }
    }

    pub fn is_set(&self) -> bool {
        !self.patches.is_empty() || self.from.is_some() || self.to.is_some()
    }

    pub fn covers(&self, version: &str) -> bool {
        let n = order(version);
        self.patches.iter().any(|p| p == version) || ((self.from.is_some() || self.to.is_some()) && self.from.as_deref().is_none_or(|f| order(f) <= n) && self.to.as_deref().is_none_or(|t| n <= order(t)))
    }

    /// Every known patch it covers, oldest first.
    pub fn covered(&self) -> Vec<&'static Patch> {
        patches().iter().filter(|p| self.covers(&p.version)).collect()
    }

    /// "8.0 – 8.1", "8.1 and newer", "8.1, 7.7".
    pub fn describe(&self) -> String {
        let mut parts = Vec::new();
        match (&self.from, &self.to) {
            (Some(f), Some(t)) if f == t => parts.push(f.clone()),
            (Some(f), Some(t)) => parts.push(format!("{f} – {t}")),
            (Some(f), None) => parts.push(format!("{f} and newer")),
            (None, Some(t)) => parts.push(format!("up to {t}")),
            (None, None) => {}
        }
        parts.extend(self.patches.iter().cloned());
        parts.join(", ")
    }
}

/// Runs of more than three consecutive patches as "from – to", shorter runs one by one.
pub fn group_patches(list: &[&Patch]) -> Vec<String> {
    let all = patches();
    let mut runs: Vec<Vec<&str>> = Vec::new();
    let mut last: Option<usize> = None;
    for p in list {
        let Some(i) = all.iter().position(|a| a.version == p.version) else { continue };
        match runs.last_mut() {
            Some(run) if last == Some(i.wrapping_sub(1)) => run.push(&p.version),
            _ => runs.push(vec![&p.version]),
        }
        last = Some(i);
    }
    runs.into_iter().flat_map(|r| if r.len() > 3 { vec![format!("{} – {}", r[0], r[r.len() - 1])] } else { r.into_iter().map(str::to_string).collect() }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listing_rules() {
        assert_eq!(tags(" Skin, maeve,skin ,, "), vec!["skin", "maeve"]);
        assert!(tags_problem("skin, maeve").is_none());
        assert!(tags_problem("a").is_some());
        assert!(tags_problem("hud overlay").is_some());
        assert!(tags_problem("a1,b2,c3,d4,e5,f6,g7,h8,i9").is_some());
        assert!(author_link_problem("https://x.com/me").is_none());
        assert!(author_link_problem("x.com/me").is_some());
        assert!(author_link_problem("https://").is_some());
        assert!(repository_problem("").is_none());
        assert!(repository_problem("https://github.com/a/b").is_none());
        assert!(repository_problem("http://github.com/a/b").is_some());
        assert_eq!(dependency_id(" Tempest-Scripting >=1.0.0").as_deref(), Some("tempest-scripting"));
        assert_eq!(dependency_id(">=1"), None);
    }

    #[test]
    fn generative_ai() {
        assert!(ai_problem(None, "").is_none() && ai_problem(Some(false), "").is_none());
        assert!(ai_problem(Some(true), " \n").is_some());
        assert!(ai_problem(Some(true), &"é".repeat(1000)).is_none());
        assert!(ai_problem(Some(true), &"é".repeat(1001)).is_some());
        assert_eq!(ai_length(" 🎨 "), 2);
        assert!(ai_args(None, "kept in the project").is_empty());
        assert_eq!(ai_args(Some(false), "old"), ["--no-ai-disclosure"]);
        assert_eq!(ai_args(Some(true), " Icons.\nBy hand. "), ["--ai-disclosure", "Icons.\nBy hand."]);
    }

    #[test]
    fn reads_the_launchers_patches() {
        let all = patches();
        assert!(all.len() > 50);
        assert!(all.iter().all(|p| p.name != "Unreleased"));
        assert_eq!(all.last().map(|p| p.version.as_str()), Some("8.1"));
    }

    #[test]
    fn covers_ranges_and_picks() {
        let c = Compat::parse("", "8.0", "");
        assert!(c.covers("8.1") && !c.covers("7.7"));
        assert_eq!(c.describe(), "8.0 and newer");
        assert_eq!(Compat::parse("", "8.1", "8.1").describe(), "8.1");
        assert!(known_patch("8.1") && !known_patch("99.9"));
        let c = Compat::parse("0.57, 8.1", "", "");
        assert!(c.covers("0.57") && !c.covers("0.58"));
        assert_eq!(c.describe(), "0.57, 8.1");
        assert!(!Compat::default().covers("8.1"));
        let all = Compat::parse("", "0.30", "");
        assert_eq!(all.covered().len(), patches().len());
        let run: Vec<&Patch> = patches().iter().filter(|p| ["0.56", "0.57", "0.58", "0.59"].contains(&p.version.as_str())).collect();
        assert_eq!(group_patches(&run), vec!["0.56 – 0.59".to_string()]);
    }

    #[test]
    fn semver() {
        for ok in ["1.0.0", "0.1.0", "1.2.3-beta.1", "1.2.3-rc-1", "10.20.30"] {
            assert!(is_semver(ok), "{ok}");
        }
        for bad in ["1.0", "01.0.0", "1.0.0+b", "1.0.0-", "1.0.0-01", "v1.0.0", "1.0.0-beta..1"] {
            assert!(!is_semver(bad), "{bad}");
        }
    }

    #[test]
    fn nearest() {
        assert_eq!(to_semver("v1.2").as_deref(), Some("1.2.0"));
        assert_eq!(to_semver("1.0 beta_2").as_deref(), Some("1.0.0-beta.2"));
        assert_eq!(to_semver("Version 2").as_deref(), Some("2.0.0"));
        assert_eq!(to_semver("1.2.3.4").as_deref(), Some("1.2.3"));
        assert_eq!(to_semver("007").as_deref(), Some("7.0.0"));
        assert_eq!(to_semver("beta"), None);
    }

    #[test]
    fn dependencies() {
        for ok in ["tempest-scripting>=1.0.0", "tempest", "my.mod ^2", "a1 >=1.0 <2.0", "abc ~1.2", "abc 1.2.x", "abc *", "abc >=1.2.3-beta"] {
            assert_eq!(dependency_problem(ok), None, "{ok}");
        }
        for bad in ["", ">=1.0", "A", "abc foo", "abc >=1.2-beta", "abc >="] {
            assert!(dependency_problem(bad).is_some(), "{bad}");
        }
    }

    #[test]
    fn incompatible() {
        assert_eq!(incompatible_problem("old-hud<2.0.0"), None);
        assert!(incompatible_problem("tempest>=1.0").is_some() && incompatible_problem("abc foo").is_some());
    }

    #[test]
    fn ids_and_icons() {
        assert!(id_ok("my-mod") && id_ok("a1") && !id_ok("a") && !id_ok("-a") && !id_ok("My"));
        assert!(icon_problem(b"\x89PNG\r\n\x1a\nrest").is_none());
        assert!(icon_problem(b"\xff\xd8\xff").is_some());
    }

    #[test]
    fn publish_output() {
        let p = parse_publish(r#"{"state":"done","result":{"modId":"x","version":"1.0.0","errors":[],"warnings":["w"]}}"#).unwrap();
        assert_eq!((p.state.as_str(), p.mod_id.as_deref(), p.warnings.len()), ("done", Some("x"), 1));
        assert!(parse_publish("Publish failed: 401").is_none());
        assert!(is_auth_error("Unauthorized") && !is_auth_error("bad version"));
    }
}
