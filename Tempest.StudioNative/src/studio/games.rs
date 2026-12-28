//! The game folders the Studio can find on its own, so a first run does not
//! start with a folder picker: the Tempest Launcher's instances (the one
//! played last first), then Steam's Paladins.

use std::path::{Path, PathBuf};

/// A game folder found on this computer.
#[derive(Clone, Debug, PartialEq)]
pub struct Game {
    /// What to call it: the Launcher instance's name, or "Paladins (Steam)".
    pub label: String,
    /// The game version when known ("8.1").
    pub version: Option<String>,
    /// The game's root folder (the one holding ChaosGame).
    pub path: String,
}

/// Every game found, the Launcher's last played first; folders without
/// cooked packages are left out.
pub fn find() -> Vec<Game> {
    let mut out = launcher_dir().and_then(|d| std::fs::read_to_string(d.join("settings.json")).ok()).map(|s| launcher_games(&s)).unwrap_or_default();
    for lib in steam_libraries() {
        let path = lib.join("steamapps").join("common").join("Paladins");
        out.push(Game { label: "Paladins (Steam)".into(), version: None, path: path.to_string_lossy().to_string() });
    }
    let mut seen = Vec::new();
    out.retain(|g| {
        let ok = Path::new(&g.path).join("ChaosGame").join("CookedPCConsole").is_dir() && !seen.contains(&g.path);
        seen.push(g.path.clone());
        ok
    });
    out
}

/// The Launcher's profile folder (`com.lowrezstudio.tempest`).
fn launcher_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    if cfg!(target_os = "macos") {
        home.map(|h| h.join("Library/Application Support/com.lowrezstudio.tempest"))
    } else if cfg!(windows) {
        std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("com.lowrezstudio.tempest"))
    } else {
        home.map(|h| h.join(".local/share/com.lowrezstudio.tempest"))
    }
}

/// The `tempest` CLI of the installed Launcher, found through what the Launcher sets up when it
/// starts: its `tempest://` links on Windows, the `tempest` command elsewhere.
pub fn launcher_cli() -> Option<PathBuf> {
    #[cfg(windows)]
    let candidates = link_command().and_then(|c| cli_beside(&c)).into_iter();
    #[cfg(not(windows))]
    let candidates = {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        let places = if cfg!(target_os = "macos") {
            let app = "Applications/Tempest Launcher.app/Contents/Resources/binaries/tempest";
            [PathBuf::from("/usr/local/bin/tempest"), Path::new("/").join(app), home.join(app)]
        } else {
            [home.join(".local/bin/tempest"), "/usr/local/bin/tempest".into(), "/opt/Tempest Launcher/resources/binaries/tempest".into()]
        };
        places.into_iter()
    };
    candidates.filter_map(|p| bundled_cli(&p)).next()
}

/// What `path` leads to, when that is the CLI inside a Launcher: other programs are called `tempest` too.
fn bundled_cli(path: &Path) -> Option<PathBuf> {
    // Resolved for the check only: Windows' `\\?\` form of a path is not for passing on.
    let real = path.canonicalize().ok().filter(|p| p.is_file())?;
    let folder = real.parent()?;
    let inside = folder.file_name()? == "binaries" && folder.parent()?.file_name()?.eq_ignore_ascii_case("resources");
    inside.then(|| if cfg!(windows) { path.to_path_buf() } else { real })
}

/// The CLI of the Launcher that `command` (`"C:\...\Tempest Launcher.exe" "%1"`) starts.
#[cfg(any(windows, test))]
fn cli_beside(command: &str) -> Option<PathBuf> {
    let exe = command.trim().strip_prefix('"')?.split('"').next()?;
    Some(Path::new(exe).parent()?.join("resources").join("binaries").join(if cfg!(windows) { "tempest.exe" } else { "tempest" }))
}

/// The command Windows runs for `tempest://` links.
#[cfg(windows)]
fn link_command() -> Option<String> {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CLASSES_ROOT, RRF_RT_REG_SZ};
    let key: Vec<u16> = "tempest\\shell\\open\\command\0".encode_utf16().collect();
    let mut text = [0u16; 2048];
    let mut bytes = std::mem::size_of_val(&text) as u32;
    // SAFETY: `key` ends in a zero, and `bytes` is the size of `text`; a longer value is an error.
    let status = unsafe { RegGetValueW(HKEY_CLASSES_ROOT, key.as_ptr(), std::ptr::null(), RRF_RT_REG_SZ, std::ptr::null_mut(), text.as_mut_ptr().cast(), &mut bytes) };
    (status == 0).then(|| String::from_utf16_lossy(&text[..bytes as usize / 2]).trim_end_matches('\0').to_string())
}

/// The instances of the Launcher's `settings.json` (`instances:<id>` keys
/// holding JSON with `label`, `version` and `path`), the last launched first.
pub fn launcher_games(settings: &str) -> Vec<Game> {
    let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(settings) else { return Vec::new() };
    let last = map.get("lastLaunchedInstanceId").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let mut games: Vec<(bool, Game)> = Vec::new();
    for (key, value) in &map {
        let Some(id) = key.strip_prefix("instances:") else { continue };
        let inst = match value {
            serde_json::Value::String(s) => serde_json::from_str(s).unwrap_or(serde_json::Value::Null),
            v => v.clone(),
        };
        let Some(path) = inst["path"].as_str().filter(|p| !p.is_empty()) else { continue };
        let label = inst["label"].as_str().filter(|l| !l.is_empty()).unwrap_or("Paladins").to_string();
        games.push((id == last, Game { label, version: inst["version"].as_str().map(str::to_string), path: path.to_string() }));
    }
    // Last played first, then the newest versions.
    games.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| version_key(&b.1.version).cmp(&version_key(&a.1.version))));
    games.into_iter().map(|(_, g)| g).collect()
}

fn version_key(v: &Option<String>) -> Vec<u32> {
    v.as_deref().unwrap_or("").split('.').map(|p| p.parse().unwrap_or(0)).collect()
}

/// Steam's library folders (`steamapps/libraryfolders.vdf`), the default one first.
fn steam_libraries() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let roots: Vec<PathBuf> = if cfg!(target_os = "macos") {
        home.into_iter().map(|h| h.join("Library/Application Support/Steam")).collect()
    } else if cfg!(windows) {
        ["ProgramFiles(x86)", "ProgramFiles"].iter().filter_map(std::env::var_os).map(|p| PathBuf::from(p).join("Steam")).collect()
    } else {
        home.into_iter().flat_map(|h| [h.join(".local/share/Steam"), h.join(".steam/steam")]).collect()
    };
    let mut out = Vec::new();
    for root in roots {
        if !root.is_dir() {
            continue;
        }
        out.push(root.clone());
        if let Ok(vdf) = std::fs::read_to_string(root.join("steamapps").join("libraryfolders.vdf")) {
            out.extend(vdf_paths(&vdf).into_iter().map(PathBuf::from));
        }
    }
    out.dedup();
    out
}

/// The `"path"` values of a `libraryfolders.vdf`.
pub fn vdf_paths(vdf: &str) -> Vec<String> {
    vdf.lines()
        .filter_map(|l| {
            let l = l.trim();
            let rest = l.strip_prefix("\"path\"")?.trim();
            Some(rest.trim_matches('"').replace("\\\\", "\\"))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_only_the_cli_of_a_launcher() {
        let root = std::env::temp_dir().join(format!("tempest-launcher-cli-{}", std::process::id()));
        let name = if cfg!(windows) { "tempest.exe" } else { "tempest" };
        let (launcher, other) = (root.join("Tempest Launcher"), root.join("bin"));
        let cli = launcher.join("resources").join("binaries").join(name);
        for file in [&cli, &other.join(name)] {
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "").unwrap();
        }
        let command = format!("\"{}\" \"%1\"", launcher.join("Tempest Launcher.exe").display());
        assert_eq!(cli_beside(&command).as_deref(), Some(cli.as_path()));
        assert_eq!(cli_beside("nothing quoted"), None);
        assert!(bundled_cli(&cli).is_some_and(|p| p.ends_with(Path::new("binaries").join(name))));
        assert_eq!(bundled_cli(&other.join(name)), None);
        assert_eq!(bundled_cli(&root.join("missing")), None);
        // The command the Launcher links on macOS and Linux.
        #[cfg(unix)]
        {
            let link = other.join("linked");
            std::os::unix::fs::symlink(&cli, &link).unwrap();
            assert_eq!(bundled_cli(&link), Some(cli.canonicalize().unwrap()));
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    #[ignore = "needs an installed Launcher"]
    fn finds_the_installed_launcher() {
        let cli = launcher_cli().expect("no Launcher found");
        let out = std::process::Command::new(&cli).args(["mod", "--help"]).output().unwrap();
        println!("{}: {}", cli.display(), String::from_utf8_lossy(&out.stdout));
        assert!(out.status.success());
    }

    #[test]
    fn reads_launcher_instances_last_played_first() {
        let settings = serde_json::json!({
            "lastLaunchedInstanceId": "b",
            "instances:a": serde_json::json!({ "label": "Bird of Prey", "version": "0.57", "path": "/g/0.57" }).to_string(),
            "instances:b": serde_json::json!({ "label": "Wekono's Wake", "version": "8.1", "path": "/g/8.1" }).to_string(),
            "instances:c": serde_json::json!({ "label": "Banners Fall", "version": "7.2", "path": "/g/7.2" }).to_string(),
            "instances:d": serde_json::json!({ "label": "No path" }).to_string(),
            "other": 1,
        })
        .to_string();
        let g = launcher_games(&settings);
        assert_eq!(g.iter().map(|g| g.label.as_str()).collect::<Vec<_>>(), ["Wekono's Wake", "Banners Fall", "Bird of Prey"]);
        assert_eq!(g[0].version.as_deref(), Some("8.1"));
        assert!(launcher_games("not json").is_empty());
    }

    #[test]
    fn reads_steam_library_paths() {
        let vdf = "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"C:\\\\Program Files (x86)\\\\Steam\"\n\t}\n\t\"1\"\n\t{\n\t\t\"path\"\t\t\"D:\\\\Games\"\n\t}\n}\n";
        assert_eq!(vdf_paths(vdf), ["C:\\Program Files (x86)\\Steam", "D:\\Games"]);
    }
}
