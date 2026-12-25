//! The mod on a dedicated server: where it has to be installed, told from
//! what it ships, and **Check on a server**, which builds the mod and has
//! `tempest server check-mods` install it the way a server does (with what
//! only a client loads left out and the packages stripped).

use std::path::Path;

use gpui::{div, prelude::*, px, AnyElement, Context, SharedString};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{h_flex, v_flex, ActiveTheme, Disableable, Icon, Sizable};
use gpui_kit_assets::IconName;
use serde_json::Value as J;
use tempest_assets::server::{client_only, is_map};

use super::{cli_path, run_tool, Cooker, Line, Purpose};
use crate::backend::EDITS;
use crate::studio::{file_name, ui, Tone};

/// A game file the mod ships.
pub(super) struct Shipped {
    /// `ChaosGame/CookedPCConsole/X.upk`
    pub rel: String,
    /// The game has no such file.
    pub new: bool,
}

/// The script packages a server runs; the other ones only draw and play for a client.
const SERVER_SCRIPTS: [&str; 7] = ["core", "engine", "ipdrv", "gameframework", "platformcommon", "tggame", "battlegame"];

/// Where a mod with these files has to be installed (`both` or `client`), and why.
pub(super) fn side_of(files: &[Shipped]) -> (&'static str, String) {
    let package = |f: &Shipped| f.rel.to_ascii_lowercase().strip_suffix(".upk").map(|p| p.rsplit(['/', '\\']).next().unwrap_or(p).to_string());
    let named = |test: &dyn Fn(&Shipped, &str) -> bool| files.iter().find(|f| package(f).is_some_and(|p| test(f, &p))).map(|f| file_name(&f.rel));
    if files.iter().any(|f| ["/assembly.dat", "/behavior_trees.dat"].iter().any(|n| f.rel.to_ascii_lowercase().ends_with(n))) {
        ("both", "It changes the game data, which servers read too.".into())
    } else if let Some(name) = named(&|_, p| SERVER_SCRIPTS.contains(&p)) {
        ("both", format!("It changes {name}, game code that servers run too."))
    } else if let Some(name) = named(&|_, p| is_map(p)) {
        ("both", format!("Servers load the map {name} too."))
    } else if let Some(name) = named(&|f, p| f.new && !client_only(p)) {
        ("both", format!("It brings {name}, which the game does not have: servers need it too."))
    } else {
        ("client", "It only changes what players see and hear: a server plays the same without it.".into())
    }
}

/// How the mod does on a server.
pub(super) struct ServerCheck {
    /// `tempest server check-mods`' report, or why there is none.
    pub(super) result: Result<J, String>,
    /// The edit count it was made at: later edits make it old.
    at: usize,
}

/// What a report says, by line: whether it is bad news, and the text.
fn report_lines(r: &J) -> Vec<(Option<bool>, String)> {
    let texts = |v: &J| v.as_array().into_iter().flatten().filter_map(|x| x.as_str().map(str::to_string)).collect::<Vec<_>>();
    let mut out = Vec::new();
    if r["success"] != true {
        out.push((Some(false), format!("A server refuses it: {}", ui::explain_error(r["message"].as_str().unwrap_or("no reason given")))));
        return out;
    }
    let mods = r["mods"].as_array().cloned().unwrap_or_default();
    let all = |key: &str| mods.iter().flat_map(|m| texts(&m[key])).collect::<Vec<_>>();
    let (missing, needs, left) = (all("missing"), all("needs"), all("leftOut"));
    for m in &missing {
        out.push((Some(false), format!("{} is not in this game folder, so the changes to it are lost.", file_name(m))));
    }
    for n in &needs {
        out.push((Some(false), format!("The server needs {n} as well.")));
    }
    if missing.is_empty() {
        out.insert(0, (Some(true), "A server can install it.".into()));
    }
    for f in r["files"].as_array().into_iter().flatten() {
        let (client, server) = (f["clientBytes"].as_u64().unwrap_or(0), f["bytes"].as_u64().unwrap_or(0));
        let name = file_name(f["path"].as_str().unwrap_or(""));
        let size = crate::model::human_size;
        out.push((None, if server < client { format!("{name}: stripped, {} → {}", size(client), size(server)) } else { format!("{name}: {}", size(server)) }));
    }
    if !left.is_empty() {
        out.push((None, format!("Left out, only players load them: {}", left.iter().map(|f| file_name(f)).collect::<Vec<_>>().join(", "))));
    }
    if r["files"].as_array().is_none_or(|f| f.is_empty()) && left.is_empty() && missing.is_empty() {
        out.push((None, "It brings no packages to strip.".into()));
    }
    out
}

impl Cooker {
    /// The game files the mod ships now.
    fn shipped(&self) -> Vec<Shipped> {
        let game = self.game_root();
        let mut out: Vec<Shipped> = self.targets.iter().filter(|t| t.included).map(|t| Shipped { rel: t.rel.clone(), new: t.new }).collect();
        let mut add = |inside: String| {
            let inside = inside.replace('\\', "/");
            if let Some(rel) = inside.strip_prefix("files/") {
                let package = rel.to_ascii_lowercase().ends_with(".upk");
                out.push(Shipped { new: package && !Path::new(&game).join(rel).exists(), rel: rel.to_string() });
            }
        };
        self.extras.iter().for_each(|(_, dest)| add(dest.clone()));
        if let Some(root) = self.project.as_ref().map(|p| p.mod_files()) {
            self.shipped_files().iter().filter_map(|f| f.strip_prefix(&root).ok()).for_each(|f| add(f.to_string_lossy().to_string()));
        }
        out
    }

    /// Where the mod has to be installed: as picked, else by what it ships.
    pub(super) fn side(&self) -> (String, String) {
        let (side, why) = side_of(&self.shipped());
        if self.meta.side.is_empty() {
            (side.into(), why)
        } else {
            (self.meta.side.clone(), if self.meta.side == side { why } else { format!("You picked it. By its files it would be {}. {why}", side_name(side)) })
        }
    }

    /// Build the mod for this check only, then see what a server makes of it.
    pub(crate) fn check_on_server(&mut self, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        if let Some(p) = self.problems(cx).first() {
            self.toast(Tone::Info, format!("Before checking: {p}"), cx);
            return;
        }
        self.build_inner(Purpose::Check, true, cx);
    }

    /// Run the check on a package just built, which is deleted after it.
    pub(super) fn check_package(&mut self, package: String, at: usize, cx: &mut Context<Self>) {
        self.busy = Some("Checking on a server…".into());
        cx.notify();
        let game = self.game_root();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let run = run_tool("server", &["check-mods".into(), game, "--mods".into(), package.clone(), "--json".into()]);
                    let _ = std::fs::remove_file(&package);
                    let (_, out, err) = run?;
                    // The report is the last line; without one the tool itself failed.
                    out.lines().rev().find_map(|l| serde_json::from_str::<J>(l).ok()).filter(|r| r.is_object()).ok_or_else(|| {
                        let text = if err.trim().is_empty() { out } else { err };
                        text.trim().to_string()
                    })
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.busy = None;
                match &result {
                    Ok(r) => {
                        for (good, text) in report_lines(r) {
                            this.say(if good == Some(false) { Line::Info } else { Line::Ok }, text, cx);
                        }
                        let ok = r["success"] == true;
                        this.toast(if ok { Tone::Success } else { Tone::Warning }, if ok { "Checked: a server can install the mod" } else { "A server refuses the mod: see On a server" }, cx);
                    }
                    Err(e) => this.toast(Tone::Error, format!("The check could not run: {}", ui::explain_error(e)), cx),
                }
                this.server = Some(ServerCheck { result, at });
                cx.notify();
            });
        })
        .detach();
    }

    /// The panel of the right column: where the mod goes, the button, and what the last check found.
    pub(super) fn render_server(&self, blocked: bool, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let (side, why) = self.side();
        let row = |icon: IconName, color: gpui::Hsla, text: String| h_flex().items_start().gap_2().child(div().flex_none().pt(px(1.0)).child(Icon::new(icon).xsmall().text_color(color))).child(div().flex_1().min_w_0().text_xs().whitespace_normal().child(text));
        let found = self.server.as_ref().map(|check| {
            let mut list = v_flex().gap_1p5();
            if check.at != EDITS.load(std::sync::atomic::Ordering::SeqCst) {
                list = list.child(ui::hint("Checked before your last changes: check again.", &theme));
            }
            match &check.result {
                Ok(r) => {
                    for (good, text) in report_lines(r) {
                        list = list.child(match good {
                            Some(true) => row(IconName::CircleCheck, theme.success, text),
                            Some(false) => row(IconName::TriangleAlert, theme.warning, text),
                            None => row(IconName::Info, theme.muted_foreground, text),
                        });
                    }
                    list
                }
                Err(e) => list.child(row(IconName::TriangleAlert, theme.danger, ui::explain_error(e))),
            }
        });
        let no_tool = cli_path().is_none();
        let tip: SharedString = match &self.busy {
            Some(b) => b.clone().into(),
            None if no_tool => "The mod packer (tempest) is missing from this Studio".into(),
            None if blocked => "Finish what is listed under Before building first".into(),
            None => "Builds the mod and installs it like a dedicated server does, in a temporary folder: nothing in the game or on a server changes".into(),
        };
        ui::panel(IconName::Server, "On a server", side_name(&side), &theme)
            .child(div().text_xs().text_color(theme.muted_foreground).whitespace_normal().child(why))
            .child(
                h_flex().child(
                    div()
                        .relative()
                        .child(Button::new("cook-server").small().ghost().icon(Icon::new(IconName::Server)).label("Check on a server").tooltip(tip).disabled(blocked || no_tool || self.busy.is_some()).on_click(cx.listener(|this, _, _, cx| this.check_on_server(cx))))
                        .child(crate::driver::probe("cook-server")),
                ),
            )
            .children(found)
            .into_any_element()
    }
}

/// A side as the buttons and the panel name it.
pub(super) fn side_name(side: &str) -> &'static str {
    match side {
        "both" => "players and servers",
        "server" => "servers only",
        _ => "players only",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn side(files: &[(&str, bool)]) -> &'static str {
        side_of(&files.iter().map(|(f, new)| Shipped { rel: format!("ChaosGame/CookedPCConsole/{f}"), new: *new }).collect::<Vec<_>>()).0
    }

    #[test]
    fn the_side_follows_the_files() {
        assert_eq!(side(&[("assembly.dat", false), ("GameUI_SF.upk", false)]), "both");
        assert_eq!(side(&[("KOTH_Arena_P.upk", true)]), "both");
        assert_eq!(side(&[("SG_Brightmarsh_P.upk", false)]), "both");
        assert_eq!(side(&[("TgGame.upk", false)]), "both");
        assert_eq!(side(&[("MyChampion_ASSETS_SF.upk", true)]), "both");
        // Looks: a texture in a champion's package, a screen, client code.
        assert_eq!(side(&[("Cassie_ASSETS_SF.upk", false)]), "client");
        assert_eq!(side(&[("MyMod_UI.upk", true), ("GameUI_SF.upk", false)]), "client");
        assert_eq!(side(&[("TgClient.upk", false)]), "client");
        assert_eq!(side(&[]), "client");
        assert_eq!(side_of(&[Shipped { rel: "ChaosGame/Localization/INT/Lang_INT.dat".into(), new: false }]).0, "client");
    }

    #[test]
    fn a_report_reads_in_words() {
        let ok = json!({ "success": true, "mods": [{ "leftOut": ["ChaosGame/CookedPCConsole/GameUI_SF.upk"], "missing": [], "needs": ["tempest-scripting>=1.0.0"] }], "files": [{ "path": "ChaosGame/CookedPCConsole/KOTH_A_P.upk", "clientBytes": 2000000, "bytes": 1000000 }] });
        let lines = report_lines(&ok);
        assert_eq!(lines[0], (Some(true), "A server can install it.".into()));
        assert!(lines.iter().any(|(g, t)| *g == Some(false) && t.contains("tempest-scripting")));
        assert!(lines.iter().any(|(_, t)| t.starts_with("KOTH_A_P.upk: stripped")));
        assert!(lines.iter().any(|(_, t)| t.contains("Left out") && t.contains("GameUI_SF.upk")));
        let refused = report_lines(&json!({ "success": false, "message": "not signed" }));
        assert_eq!(refused.len(), 1);
        assert_eq!(refused[0].0, Some(false));
        let lost = report_lines(&json!({ "success": true, "mods": [{ "missing": ["ChaosGame/CookedPCConsole/Gone.upk"] }], "files": [] }));
        assert!(lost.iter().all(|(g, _)| *g != Some(true)));
    }
}
