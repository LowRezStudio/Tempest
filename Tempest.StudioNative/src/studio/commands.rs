//! Every action of the Studio as a command: a title, a group, its keys and
//! when it can run. The key bindings, the command palette (`>`), the menus
//! and the shortcut list (F1) all read this table, so they never disagree.

use gpui::{div, px, App, Context, Div, KeyBinding, Stateful, Window};
use gpui_component::input::Input;
use gpui_component::{h_flex, v_flex, ActiveTheme, WindowExt};

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    OpenFolder,
    NewWindow,
    HideSide,
    HideSecond,
    Create,
    Save,
    SaveAll,
    SaveAs,
    Discard,
    Undo,
    Redo,
    Back,
    Forward,
    Commands,
    CommandList,
    GoToPackage,
    GoToObject,
    SearchAll,
    FindInView,
    NewTab,
    CloseTab,
    ShowHome,
    ShowChampions,
    ShowItems,
    ShowMenus,
    ShowShare,
    ToggleNav,
    ShowPackages,
    ShowAssembly,
    ShowMod,
    BuildAndInstall,
    CheckOnServer,
    ShowMap,
    MapAddActor,
    MapCollision,
    MapBakeLighting,
    MapNewMatinee,
    MapOpenMatinee,
    MapMatineeKey,
    AsmNewRow,
    AsmNewContent,
    AsmVendor,
    AsmPrice,
    AsmSkins,
    AsmExportMod,
    AsmReload,
    AsmFindReplace,
    OpenFile,
    NextTab,
    PrevTab,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    ToggleTheme,
    GameShaders,
    StopMaterialPreview,
    ShaderModel,
    SoundNames,
    ShowHidden,
    ShowAudio,
    Rewrite,
    ModFolder,
    UpgradeMod,
    ExportSources,
    PackageInfo,
    CheckUpdates,
    McpServer,
    ProjectFolder,
    DiscardAll,
    NewPackage,
    AddObject,
    AddGroup,
    Rename,
    Duplicate,
    CopyTo,
    Delete,
    ExportObject,
    ReplaceObject,
    ReplaceWith,
    ExtractRaw,
    FindReplace,
    BatchImport,
    Verify,
    NewInstance,
    OwnMaterials,
    SaveWorkspace,
    SaveWorkspacePortable,
    OpenWorkspaceFile,
    NewProject,
    OpenProject,
    CloseProject,
    ConvertProject,
    ShareProject,
    CloneProject,
    SyncProject,
    CommitProject,
    ProjectHistory,
    ProjectQuestions,
    WriteToGame,
    CopyPath,
    QuickGuide,
    Settings,
    Shortcuts,
}

pub struct Info {
    pub title: &'static str,
    pub group: &'static str,
    /// macOS keys (`⌘` becomes Ctrl elsewhere).
    pub keys: &'static str,
    /// What it does, for the palette.
    pub detail: &'static str,
}

impl Cmd {
    pub const ALL: &'static [Cmd] = &[
        Cmd::OpenFolder,
        Cmd::NewWindow,
        Cmd::HideSide,
        Cmd::HideSecond,
        Cmd::Create,
        Cmd::Save,
        Cmd::SaveAll,
        Cmd::SaveAs,
        Cmd::Discard,
        Cmd::Undo,
        Cmd::Redo,
        Cmd::Back,
        Cmd::Forward,
        Cmd::Commands,
        Cmd::CommandList,
        Cmd::GoToPackage,
        Cmd::GoToObject,
        Cmd::SearchAll,
        Cmd::FindInView,
        Cmd::NewTab,
        Cmd::CloseTab,
        Cmd::ShowHome,
        Cmd::ShowChampions,
        Cmd::ShowItems,
        Cmd::ShowMenus,
        Cmd::ShowShare,
        Cmd::ToggleNav,
        Cmd::ShowPackages,
        Cmd::ShowAssembly,
        Cmd::ShowMod,
        Cmd::BuildAndInstall,
        Cmd::CheckOnServer,
        Cmd::ShowMap,
        Cmd::MapAddActor,
        Cmd::MapCollision,
        Cmd::MapBakeLighting,
        Cmd::MapNewMatinee,
        Cmd::MapOpenMatinee,
        Cmd::MapMatineeKey,
        Cmd::AsmNewRow,
        Cmd::AsmNewContent,
        Cmd::AsmVendor,
        Cmd::AsmPrice,
        Cmd::AsmSkins,
        Cmd::AsmExportMod,
        Cmd::AsmReload,
        Cmd::AsmFindReplace,
        Cmd::OpenFile,
        Cmd::NextTab,
        Cmd::PrevTab,
        Cmd::ZoomIn,
        Cmd::ZoomOut,
        Cmd::ZoomReset,
        Cmd::ToggleTheme,
        Cmd::GameShaders,
        Cmd::ShaderModel,
        Cmd::StopMaterialPreview,
        Cmd::ShowAudio,
        Cmd::SoundNames,
        Cmd::ShowHidden,
        Cmd::Rewrite,
        Cmd::ModFolder,
        Cmd::UpgradeMod,
        Cmd::ExportSources,
        Cmd::PackageInfo,
        Cmd::CheckUpdates,
        Cmd::McpServer,
        Cmd::ProjectFolder,
        Cmd::DiscardAll,
        Cmd::NewPackage,
        Cmd::AddObject,
        Cmd::AddGroup,
        Cmd::Rename,
        Cmd::Duplicate,
        Cmd::CopyTo,
        Cmd::Delete,
        Cmd::ExportObject,
        Cmd::ReplaceObject,
        Cmd::ReplaceWith,
        Cmd::ExtractRaw,
        Cmd::FindReplace,
        Cmd::BatchImport,
        Cmd::Verify,
        Cmd::NewInstance,
        Cmd::OwnMaterials,
        Cmd::SaveWorkspace,
        Cmd::SaveWorkspacePortable,
        Cmd::OpenWorkspaceFile,
        Cmd::NewProject,
        Cmd::OpenProject,
        Cmd::CloseProject,
        Cmd::ConvertProject,
        Cmd::ShareProject,
        Cmd::CloneProject,
        Cmd::SyncProject,
        Cmd::CommitProject,
        Cmd::ProjectHistory,
        Cmd::ProjectQuestions,
        Cmd::WriteToGame,
        Cmd::CopyPath,
        Cmd::QuickGuide,
        Cmd::Settings,
        Cmd::Shortcuts,
    ];

    pub fn info(self) -> Info {
        let i = |title, group, keys, detail| Info { title, group, keys, detail };
        match self {
            Cmd::OpenFolder => i("Open game folder…", "File", "", "the Paladins folder, or its ChaosGame/CookedPCConsole folder"),
            Cmd::HideSide => i("Show or hide the side pane", "View", "⌘B", "the package list, the game data, the sound banks or the map's levels; over the view in a narrow window"),
            Cmd::HideSecond => i("Show or hide the second pane", "View", "⌘J", "the object list, event list, row inspector or actor panel"),
            Cmd::NewWindow => i("New window", "File", "⌘⇧N", "another window, for another game folder or mod"),
            Cmd::Create => i("Create…", "Edit", "⌘N", "something new, step by step: a skin, ability, card, item, champion, texture, mesh, material, sound…"),
            Cmd::Save => i("Save the mod", "File", "⌘S", "keep your changes in your mod (name it first when it is still a draft); never touches the game's files"),
            Cmd::SaveAll => i("Patch every changed game file (advanced)…", "File", "", "for quick tests: overwrite the game's own files with your changes; only Verify game files puts them back"),
            Cmd::SaveAs => i("Export a copy…", "File", "⌘⇧S", "write the changed file somewhere else; the game's files stay untouched"),
            Cmd::Discard => i("Discard this file's changes…", "Edit", "", "read it again from the game folder"),
            Cmd::Undo => i("Undo", "Edit", "⌘Z", "take back the last change"),
            Cmd::Redo => i("Redo", "Edit", "⌘⇧Z", "put back the last change Undo took back"),
            Cmd::Back => i("Back", "Go", "⌥←", ""),
            Cmd::Forward => i("Forward", "Go", "⌥→", ""),
            Cmd::Commands => i("Search or run a command…", "Go", "⌘K", "champions, game data tables, game files, UI movies, objects and commands"),
            Cmd::CommandList => i("Run a command…", "Go", "⌘⇧P", "every Studio command, filtered by name"),
            Cmd::GoToPackage => i("Go to a package or table…", "Go", "⌘P", "a package by name, or a table of the game data"),
            Cmd::GoToObject => i("Go to an object or row…", "Go", "⌘⇧O", "an object of the open package; in Game data, the rows containing a text"),
            Cmd::SearchAll => i("Search every package…", "Go", "⌘⇧F", "objects by name, in every package of the folder"),
            Cmd::FindInView => i("Find in this view", "Go", "⌘F", "the filter of what is on screen: the package's objects, the table's rows, the map's actors, the sound events"),
            Cmd::NewTab => i("New tab", "Window", "⌘T", "a copy of this tab"),
            Cmd::CloseTab => i("Close the tab", "Window", "⌘W", ""),
            Cmd::ShowHome => i("Show the start page", "View", "⌥1", "what do you want to change: champions' looks, stats, sounds, maps, menus, something new"),
            Cmd::ShowChampions => i("Show the champions", "View", "⌘1", "each champion's skins, abilities, cards, talents and game files"),
            Cmd::ShowItems => i("Show the items & cards", "View", "⌘7", "every card, talent, ability and cosmetic by name, each with its numbers and texts"),
            Cmd::ShowMenus => i("Show the menus & HUD", "View", "⌘8", "every screen of the game's interface, avatars, loading frames and death cards"),
            Cmd::ShowShare => i("Show sharing", "View", "⌘9", "work on the mod with others: what is not sent, what is new"),
            Cmd::ToggleNav => i("Fold or unfold the menu", "View", "⌘⇧M", "the menu on the left as icons only, or whole"),
            Cmd::ShowPackages => i("Show the game files", "View", "⌘2", "every package: textures, meshes, materials, sounds, UI, scripts"),
            Cmd::ShowAssembly => i("Show the data tables", "View", "⌘3", "the content tables (items, abilities, cards, skins, loot…) and the game's texts"),
            Cmd::ShowMod => i("Show what you changed", "Mod", "⌘6", "your changes and what goes into the mod; its details and publishing are next to it"),
            Cmd::BuildAndInstall => i("Build & install into this game", "Mod", "⌘⇧B", "pack your mod fast and install it into the open game folder"),
            Cmd::CheckOnServer => i("Check the mod on a server", "Mod", "", "build your mod and install it like a dedicated server does: what is stripped, left out or missing"),
            Cmd::ShowMap => i("Show the maps", "View", "⌘5", "every map by name; one in 3D with its scripts (Kismet) and cutscenes (Matinee)"),
            Cmd::MapAddActor => i("Add an actor to the map…", "Map", "⇧A", "a copy of an actor of any level, a new one of a class, or a mesh, where the view looks"),
            Cmd::MapCollision => i("Show collision in the map", "Map", "", "volumes' convex hulls and meshes' simple or complex collision, by what they block"),
            Cmd::MapBakeLighting => i("Bake lighting…", "Map", "", "static light maps for the meshes added or moved, the selection or whole levels"),
            Cmd::MapNewMatinee => i("New Matinee", "Map", "", "in the selected actor's level, moving it (or empty when nothing is selected)"),
            Cmd::MapOpenMatinee => i("Open the level's Matinees", "Map", "", "the first Matinee of the selected actor's level (the timeline lists the others)"),
            Cmd::MapMatineeKey => i("Add a Matinee key at the playhead", "Map", "K", "on the selected track; a move key takes where its actor is"),
            Cmd::AsmNewRow => i("New row", "Game data", "⌘⇧↩", "an empty row at the end of the table on screen, with a fresh id"),
            Cmd::AsmNewContent => i("New device, card, item, skin or champion…", "Game data", "", "from a template row, with new ids and messages in every language"),
            Cmd::AsmVendor => i("Champion vendor…", "Game data", "", "which champions the client lists; add an existing champion to it"),
            Cmd::AsmPrice => i("Shop price…", "Game data", "", "what players pay for the selected item or champion, in any currency, or that nobody can buy it"),
            Cmd::AsmSkins => i("Skin collections…", "Game data", "", "which skins the client lists per champion; copy a collection or list a skin"),
            Cmd::AsmExportMod => i("Export a mod folder of the game data changes (advanced)…", "Game data", "", "a mod folder with the rows you changed"),
            Cmd::AsmReload => i("Reload the game data", "Game data", "", "read assembly.dat and the language files again from the game folder"),
            Cmd::AsmFindReplace => i("Find and replace in the game's texts…", "Game data", "", "a name or word in every message of the language files, previewed first"),
            Cmd::OpenFile => i("Open package file…", "File", "⌘O", "a package from anywhere; one outside the game folder joins the list"),
            Cmd::NextTab => i("Next tab", "Window", "⌃Tab", ""),
            Cmd::PrevTab => i("Previous tab", "Window", "⌃⇧Tab", ""),
            Cmd::ZoomIn => i("Zoom in", "View", "⌘=", "larger text"),
            Cmd::ZoomOut => i("Zoom out", "View", "⌘−", "smaller text"),
            Cmd::ZoomReset => i("Reset zoom", "View", "⌘0", ""),
            Cmd::ToggleTheme => i("Toggle light / dark theme", "View", "", ""),
            Cmd::GameShaders => i("Toggle game shaders in previews", "View", "", "materials and meshes drawn by their compiled game shaders, or with their base colour"),
            Cmd::StopMaterialPreview => i("Stop previewing other materials on the mesh", "View", "", "draw every slot with its own material again"),
            Cmd::ShaderModel => i("Switch game shaders between shader model 5 and 3", "View", "", "the Direct3D 11 shaders the game runs by default, or its Direct3D 9 ones"),
            Cmd::ShowAudio => i("Show the sounds", "View", "⌘4", "every sound bank (.pck), or a champion's or item's sounds: listen, edit, export, replace voice lines, music and effects"),
            Cmd::SoundNames => i("Name sounds by what plays them, or by their ids", "View", "", "events in words with their ability, sounds by role (heard by enemies, variant 2 of 5); off: the game's names and ids"),
            Cmd::ShowHidden => i("Show or hide hidden and unreleased content", "View", "", "champions, skins, cards and items the game does not show: unreleased, test and removed ones"),
            Cmd::Rewrite => i("Rewrite this package compressed / uncompressed…", "Package", "", "a copy of the file on disk in the other storage"),
            Cmd::ModFolder => i("Prepare a mod folder from packages (advanced)…", "Package", "", "manifest.toml and chosen files, as deltas where a base is recorded"),
            Cmd::UpgradeMod => i("Upgrade a mod to deltas…", "Package", "", "a .tempest (or a .upk, .pck, .dat mod) rewritten with every game file it changes as a delta of today's format: smaller, and it combines with other mods"),
            Cmd::ExportSources => i("Export the class sources of this script package…", "Package", "", "every class decompiled into <Package>/Classes/*.uc"),
            Cmd::PackageInfo => i("Package info…", "Package", "", "versions, storage, flags; its imports and names"),
            Cmd::CheckUpdates => i("Check for updates", "Help", "", ""),
            Cmd::McpServer => i("MCP server (let agents drive the Studio)…", "Help", "", "its address and how to add it to an agent, in the Settings"),
            Cmd::ProjectFolder => i("Show the mod's folder", "Mod", "", ""),
            Cmd::DiscardAll => i("Discard all changes…", "Edit", "", "every change in this window; the files are read again from the game folder"),
            Cmd::NewPackage => i("New package…", "Package", "", "an empty package with a game package's settings"),
            Cmd::AddObject => i("Add to the package…", "Package", "", "an object from a file, a copy from another package, or a group"),
            Cmd::AddGroup => i("Add a group…", "Package", "", "a folder for objects inside the package"),
            Cmd::Rename => i("Rename", "Object", "F2", ""),
            Cmd::Duplicate => i("Duplicate", "Object", "⌘D", "a copy next to it"),
            Cmd::CopyTo => i("Copy to another package…", "Object", "", "with what it uses, references remapped"),
            Cmd::Delete => i("Delete…", "Object", "⌫", "with its sub-objects; references to it are cleared"),
            Cmd::ExportObject => i("Export to a file…", "Object", "", "PNG for textures, glTF for meshes, Ogg for sounds, else the raw payload"),
            Cmd::ReplaceObject => i("Replace from a file…", "Object", "", "a texture, mesh, sound, or a raw payload"),
            Cmd::ReplaceWith => i("Replace with an object of another package…", "Object", "", "it becomes a copy of it, keeping its name"),
            Cmd::ExtractRaw => i("Extract the raw data…", "Object", "", "the object's serialized payload as it is stored (.bin)"),
            Cmd::FindReplace => i("Find and replace in the package…", "Package", if cfg!(target_os = "macos") { "" } else { "⌘H" }, "strings, names and references"),
            Cmd::BatchImport => i("Batch import a folder…", "Package", "", "<package>.<object>.<ext> files into the packages they name"),
            Cmd::Verify => i("Check the package", "Package", "", "rewrite every object and compare (round trip)"),
            Cmd::NewInstance => i("New material instance…", "Material", "", "a MaterialInstanceConstant of the selected material, with no overrides"),
            Cmd::OwnMaterials => i("Give the mesh its own materials", "Material", "", "every slot gets a material of this mesh only, in one group"),
            Cmd::SaveWorkspace => i("Save changes to a file (.twrk)…", "File", "⌘⌥S", "every change and where you are, to open later; the game's files stay untouched"),
            Cmd::SaveWorkspacePortable => i("Save changes to a file with whole copies (.twrk)…", "File", "", "the changed files whole: opens on another computer or game copy"),
            Cmd::OpenWorkspaceFile => i("Open a changes file (.twrk)…", "File", "⌘⌥O", "puts its changes back"),
            Cmd::NewProject => i("New mod… / Name this mod…", "Mod", "", "a mod with its own folder that saves itself; your current changes go into it"),
            Cmd::OpenProject => i("Open a mod…", "Mod", "", "its changes come back; the game's files stay untouched"),
            Cmd::CloseProject => i("Close the mod…", "Mod", "", "its changes are unloaded until you open it again"),
            Cmd::ConvertProject => i("Make the mod a folder of files…", "Mod", "", "one file per change instead of one .twrk: what working with others and git need"),
            Cmd::ShareProject => i("Share the mod with others (git)…", "Mod", "", "put it in an empty repository, so others can work on it too"),
            Cmd::CloneProject => i("Open a mod from git…", "Mod", "", "get a mod somebody shared, and work on it with them"),
            Cmd::SyncProject => i("Sync the mod…", "Mod", "", "commit your changes, get the others' and send yours"),
            Cmd::CommitProject => i("Commit on this computer only…", "Mod", "", "keep a version of the mod without sending it"),
            Cmd::ProjectHistory => i("Show the mod's history", "Mod", "", "every version of the mod: what it changed, and going back to it"),
            Cmd::ProjectQuestions => i("What needs your attention", "Mod", "", "changes you and somebody else both made, and files that could not be read"),
            Cmd::WriteToGame => i("Patch this game file (advanced)…", "File", "", "for quick tests: overwrite the game's own file with the changes on screen; only Verify game files puts it back"),
            Cmd::CopyPath => i("Copy the object path", "Object", "⌘⇧C", "Package.Group.Name, as the search and other packages name it"),
            Cmd::QuickGuide => i("How modding works (quick guide)…", "Help", "", "step-by-step recipes for skins, stats, sounds, maps and safe drafts"),
            Cmd::Settings => i("Settings…", "Help", "⌘,", "theme, text size, the overwrite warning, reopening where you were"),
            Cmd::Shortcuts => i("Keyboard shortcuts", "Help", "F1", ""),
        }
    }

    /// The driver's name for it (`run save-all`).
    pub fn id(self) -> String {
        let s = format!("{self:?}");
        let mut out = String::new();
        for (k, c) in s.chars().enumerate() {
            if c.is_uppercase() && k > 0 {
                out.push('-');
            }
            out.push(c.to_ascii_lowercase());
        }
        out
    }

    pub fn enabled(self, s: &Studio) -> bool {
        let object = s.selected_export.is_some() && s.open.is_some();
        let class = s.selection_class();
        match self {
            // In the map view ⌘D and Delete act on the selected actor.
            Cmd::Duplicate | Cmd::Delete if s.view == View::Map => s.map.is_some(),
            // In the Assembly view they act on the grid's rows, Save as and Discard on its files.
            Cmd::Duplicate | Cmd::Delete | Cmd::Discard | Cmd::SaveAs if s.view == View::Assembly => s.assembly.is_some(),
            Cmd::AsmNewRow | Cmd::AsmNewContent | Cmd::AsmVendor | Cmd::AsmPrice | Cmd::AsmSkins | Cmd::AsmExportMod | Cmd::AsmReload | Cmd::AsmFindReplace => s.view == View::Assembly && s.assembly.is_some(),
            // There it filters the rows of the table on screen.
            Cmd::GoToObject if s.view == View::Assembly => s.assembly.is_some(),
            Cmd::MapAddActor | Cmd::MapCollision | Cmd::MapBakeLighting | Cmd::MapNewMatinee | Cmd::MapOpenMatinee | Cmd::MapMatineeKey => s.view == View::Map && s.map.is_some(),
            Cmd::ShowMap | Cmd::ShowHome | Cmd::ShowChampions | Cmd::ShowItems | Cmd::ShowMenus | Cmd::ShowShare | Cmd::ToggleNav | Cmd::ShowPackages | Cmd::ShowAssembly | Cmd::ShowMod | Cmd::BuildAndInstall | Cmd::CheckOnServer => s.dir.is_some(),
            Cmd::Rename | Cmd::CopyPath | Cmd::Duplicate | Cmd::CopyTo | Cmd::Delete | Cmd::ExportObject | Cmd::ReplaceObject | Cmd::ReplaceWith | Cmd::ExtractRaw => object,
            Cmd::FindReplace => s.open.is_some() || (s.view == View::Assembly && s.assembly.is_some()),
            Cmd::AddObject | Cmd::AddGroup | Cmd::Verify | Cmd::SaveAs | Cmd::GoToObject | Cmd::Rewrite | Cmd::PackageInfo => s.open.is_some(),
            Cmd::ExportSources => s.open.as_ref().is_some_and(|t| s.packages.iter().any(|p| p.path == t.path && p.script)),
            Cmd::ProjectFolder => s.project.is_some(),
            Cmd::ShowAudio | Cmd::ModFolder | Cmd::UpgradeMod => s.dir.is_some(),
            Cmd::Discard => s.open.as_ref().is_some_and(|t| s.dirty.contains(&t.path)),
            Cmd::SaveAll => !s.dirty.is_empty(),
            Cmd::NewInstance => class.as_deref().is_some_and(material::is_material),
            Cmd::OwnMaterials => class.as_deref().is_some_and(mesh::is_mesh),
            Cmd::StopMaterialPreview => s.mesh_preview.is_some(),
            Cmd::SaveWorkspace | Cmd::SaveWorkspacePortable | Cmd::NewProject => s.dir.is_some(),
            Cmd::CloseProject => s.project.is_some(),
            Cmd::ConvertProject => s.project.as_ref().is_some_and(|p| !p.is_folder()),
            Cmd::ShareProject => s.can_share(),
            Cmd::SyncProject | Cmd::CommitProject | Cmd::ProjectHistory => s.in_repository(),
            Cmd::ProjectQuestions => s.shared.needs_attention(),
            Cmd::Create | Cmd::NewPackage | Cmd::BatchImport | Cmd::GoToPackage | Cmd::SearchAll => s.dir.is_some(),
            _ => true,
        }
    }
}

/// `⌘⇧O` as this platform writes it.
pub fn key_hint(keys: &str) -> String {
    if cfg!(target_os = "macos") {
        keys.to_string()
    } else {
        keys.replace('⌘', "Ctrl+").replace('⇧', "Shift+").replace('⌥', "Alt+").replace('⌫', "Delete")
    }
}

impl Studio {
    pub(crate) fn selection_class(&self) -> Option<String> {
        let t = self.open.as_ref()?;
        Some(t.exports.get(self.selected_export?)?.class.clone())
    }

    pub fn run(&mut self, cmd: Cmd, window: &mut Window, cx: &mut Context<Self>) {
        if !cmd.enabled(self) {
            let why = match cmd {
                Cmd::NewInstance => "Select a material or material instance first",
                Cmd::OwnMaterials => "Select a static or skeletal mesh first",
                Cmd::Discard => "This package has no changes",
                Cmd::CloseProject => "No project is open",
                Cmd::ConvertProject if self.project.is_some() => "This mod is a folder of files already",
                Cmd::ShareProject if self.project.is_some() => "This mod is in a git repository already: sync it instead",
                Cmd::SyncProject | Cmd::CommitProject | Cmd::ProjectHistory if self.project.is_some() => "Share the mod with others first",
                Cmd::ProjectQuestions => "Nothing needs your attention",
                Cmd::ConvertProject | Cmd::ShareProject | Cmd::SyncProject | Cmd::CommitProject | Cmd::ProjectHistory => "No project is open",
                Cmd::SaveAll => "Nothing is edited",
                Cmd::ExportSources => "Open a script package first",
                Cmd::ProjectFolder => "No project is open",
                Cmd::AsmNewRow | Cmd::AsmNewContent | Cmd::AsmVendor | Cmd::AsmPrice | Cmd::AsmSkins | Cmd::AsmExportMod | Cmd::AsmReload | Cmd::AsmFindReplace => "Open Game data first",
                _ if self.dir.is_none() => "Open a game folder first",
                _ if self.open.is_none() => "Open a package first",
                _ => "Select an object first",
            };
            self.toast(Tone::Info, why, cx);
            return;
        }
        match cmd {
            Cmd::OpenFolder => self.switch_workspace_or_ask(None, window, cx),
            Cmd::Create => self.open_wizard(None, None, window, cx),
            Cmd::HideSide => self.toggle_pane(false, cx),
            Cmd::HideSecond => self.toggle_pane(true, cx),
            Cmd::NewWindow => {
                cx.defer(|cx| {
                    super::open_window(None, cx);
                });
            }
            Cmd::Save => self.save(&Save, window, cx),
            Cmd::SaveAll => {
                let mut all: Vec<String> = self.dirty.iter().cloned().collect();
                all.sort();
                self.save_packages(all, window, cx);
            }
            Cmd::SaveAs | Cmd::Discard | Cmd::Duplicate | Cmd::Delete | Cmd::AsmNewRow | Cmd::AsmNewContent | Cmd::AsmVendor | Cmd::AsmPrice | Cmd::AsmSkins | Cmd::AsmExportMod | Cmd::AsmReload | Cmd::AsmFindReplace | Cmd::FindReplace if self.view == View::Assembly => {
                if let Some(a) = self.assembly.clone() {
                    a.update(cx, |a, cx| match cmd {
                        Cmd::SaveAs => a.export_copies(cx),
                        Cmd::Discard => a.discard(window, cx),
                        Cmd::Duplicate => a.duplicate(window, cx),
                        Cmd::Delete => a.delete_rows(window, cx),
                        Cmd::AsmNewRow => a.new_row(window, cx),
                        Cmd::AsmNewContent => a.new_content(window, cx),
                        Cmd::AsmVendor => a.champion_vendor(window, cx),
                        Cmd::AsmPrice => a.shop_price(window, cx),
                        Cmd::AsmSkins => a.skins(window, cx),
                        Cmd::AsmExportMod => a.export_mod(window, cx),
                        // ⌘H in Game data finds and replaces in its texts.
                        Cmd::AsmFindReplace | Cmd::FindReplace => a.find_replace_texts(window, cx),
                        _ => a.reload_files(window, cx),
                    });
                }
            }
            Cmd::AsmNewRow | Cmd::AsmNewContent | Cmd::AsmVendor | Cmd::AsmPrice | Cmd::AsmSkins | Cmd::AsmExportMod | Cmd::AsmReload | Cmd::AsmFindReplace => {}
            Cmd::SaveAs => {
                if let Some(p) = self.open.as_ref().map(|t| t.path.clone()) {
                    self.save_copy(p, cx);
                }
            }
            Cmd::Discard => {
                if let Some(p) = self.open.as_ref().map(|t| t.path.clone()) {
                    self.discard(p, window, cx);
                }
            }
            Cmd::Undo => self.undo(&Undo, window, cx),
            Cmd::Redo => self.redo(&Redo, window, cx),
            Cmd::Back => self.back(&Back, window, cx),
            Cmd::Forward => self.forward(&Forward, window, cx),
            Cmd::Commands => self.open_palette("", window, cx),
            Cmd::CommandList => self.open_palette(">", window, cx),
            Cmd::GoToPackage => self.open_palette_files(window, cx),
            Cmd::GoToObject => self.open_palette("@", window, cx),
            Cmd::SearchAll => self.open_palette("#", window, cx),
            Cmd::FindInView => self.find_in_view(window, cx),
            Cmd::NewTab => self.new_tab(None, cx),
            Cmd::CloseTab => self.close_tab(self.active_tab, cx),
            Cmd::ShowHome => self.set_view(View::Home, window, cx),
            Cmd::ShowChampions => self.set_view(View::Champions, window, cx),
            Cmd::ShowItems => self.set_view(View::Items, window, cx),
            Cmd::ShowMenus => self.set_view(View::Menus, window, cx),
            Cmd::ShowShare => self.set_view(View::Share, window, cx),
            Cmd::ToggleNav => self.toggle_nav(cx),
            Cmd::ShowPackages => self.set_view(View::Packages, window, cx),
            Cmd::ShowAssembly => self.set_view(View::Assembly, window, cx),
            Cmd::ShowMod => self.set_view(View::Mod, window, cx),
            Cmd::BuildAndInstall => self.build_mod(window, cx),
            Cmd::CheckOnServer => {
                self.set_view(View::Mod, window, cx);
                let c = self.cooker_view(window, cx);
                c.update(cx, |c, cx| c.check_on_server(cx));
            }
            Cmd::ShowMap => self.set_view(View::Map, window, cx),
            Cmd::Duplicate if self.view == View::Map => {
                if let Some(m) = self.map.clone() {
                    m.update(cx, |m, cx| m.duplicate(cx));
                }
            }
            Cmd::Delete if self.view == View::Map => {
                if let Some(m) = self.map.clone() {
                    m.update(cx, |m, cx| m.delete_key_or_actor(cx));
                }
            }
            Cmd::MapAddActor | Cmd::MapCollision | Cmd::MapBakeLighting | Cmd::MapNewMatinee | Cmd::MapOpenMatinee | Cmd::MapMatineeKey => {
                if let Some(m) = self.map.clone() {
                    m.update(cx, |m, cx| m.run_command(cmd, window, cx));
                }
            }
            Cmd::OpenFile => self.pick_package_file(cx),
            Cmd::NextTab => self.cycle_tab(1, cx),
            Cmd::PrevTab => self.cycle_tab(-1, cx),
            Cmd::ZoomIn => self.zoom_by(0.1, cx),
            Cmd::ZoomOut => self.zoom_by(-0.1, cx),
            Cmd::ZoomReset => self.zoom_by(0.0, cx),
            Cmd::ToggleTheme => self.toggle_theme(window, cx),
            Cmd::GameShaders => self.toggle_game_shaders(cx),
            Cmd::ShaderModel => self.toggle_shader_model(cx),
            Cmd::SoundNames => {
                self.prefs.sound_names = !self.prefs.sound_names;
                self.prefs.save();
                self.sound_names_changed(cx);
                let on = if self.prefs.sound_names { "by what plays them" } else { "by their ids" };
                self.toast(Tone::Info, format!("Sounds are named {on}"), cx);
            }
            Cmd::ShowHidden => self.set_show_hidden(!self.prefs.show_hidden, cx),
            Cmd::StopMaterialPreview => self.stop_material_preview(None, cx),
            Cmd::ShowAudio => self.set_view(View::Audio, window, cx),
            Cmd::Rewrite => self.rewrite_dialog(window, cx),
            Cmd::ModFolder => self.mod_folder_dialog(window, cx),
            Cmd::UpgradeMod => self.upgrade_mod(cx),
            Cmd::ExportSources => self.export_sources(cx),
            Cmd::PackageInfo => {
                if let Some(p) = self.open.as_ref().map(|t| t.path.clone()) {
                    self.package_info(p, window, cx);
                }
            }
            Cmd::CheckUpdates => {
                self.set_status("Checking for updates…", cx);
                cx.defer(|cx| super::updates::check(false, cx));
            }
            Cmd::McpServer => self.show_settings(super::settings::Section::Agents, window, cx),
            Cmd::ProjectFolder => self.show_project_folder(cx),
            Cmd::DiscardAll => self.discard_all(window, cx),
            Cmd::NewPackage => self.open_wizard(Some(wizard::Kind::Package), None, window, cx),
            Cmd::AddObject => self.open_wizard(None, Some(false), window, cx),
            Cmd::AddGroup => self.open_wizard(Some(wizard::Kind::Group), None, window, cx),
            Cmd::Rename => self.start_rename(window, cx),
            Cmd::Duplicate => self.duplicate(cx),
            Cmd::CopyTo => self.open_picker(palette::Pick::CopyTo, window, cx),
            Cmd::Delete => self.delete(window, cx),
            Cmd::ExportObject => self.export_selected(window, cx),
            Cmd::ReplaceObject => self.replace_selected(window, cx),
            Cmd::ReplaceWith => self.open_picker(palette::Pick::ReplaceWith, window, cx),
            Cmd::ExtractRaw => self.extract_raw(cx),
            Cmd::FindReplace => self.find_replace_dialog(window, cx),
            Cmd::BatchImport => self.batch_import(window, cx),
            Cmd::Verify => {
                if let Some(p) = self.open.as_ref().map(|t| t.path.clone()) {
                    self.verify(p, window, cx);
                }
            }
            Cmd::NewInstance => self.new_instance(cx),
            Cmd::OwnMaterials => self.own_materials(cx),
            Cmd::SaveWorkspace => self.save_workspace(false, cx),
            Cmd::SaveWorkspacePortable => self.save_workspace(true, cx),
            Cmd::OpenWorkspaceFile => self.pick_workspace_file(cx),
            Cmd::NewProject => self.new_project_dialog(window, cx),
            Cmd::OpenProject => self.pick_project(cx),
            Cmd::CloseProject => self.close_project(window, cx),
            Cmd::ConvertProject => self.convert_dialog(window, cx),
            Cmd::ShareProject => self.share_dialog(window, cx),
            Cmd::CloneProject => self.clone_dialog(window, cx),
            Cmd::SyncProject => self.sync_dialog(true, window, cx),
            Cmd::CommitProject => self.sync_dialog(false, window, cx),
            Cmd::ProjectHistory => self.show_history(window, cx),
            Cmd::ProjectQuestions => self.visit(Place::Share(versions::ShareTab::Questions), window, cx),
            Cmd::WriteToGame => self.write_to_game(window, cx),
            Cmd::CopyPath => {
                if let (Some(t), Some(i)) = (&self.open, self.selected_export) {
                    let path = t.object_path(i);
                    self.copy_text(path, "object path", cx);
                }
            }
            Cmd::QuickGuide => self.show_quick_guide(window, cx),
            Cmd::Settings => self.show_settings(super::settings::Section::Look, window, cx),
            Cmd::Shortcuts => self.show_shortcuts(window, cx),
        }
    }

    pub(super) fn show_quick_guide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let has_dir = self.dir.is_some();
        let me = cx.entity().downgrade();
        let topics: [(IconName, &'static str, String, &'static str, &'static str, View); 5] = [
            (
                IconName::ShieldCheck,
                "Safe drafts & your mod",
                "Every edit is kept by itself: as a draft, or in your mod's own folder once you name it (its name is at the top left). Changes lists them. The game's own files are never touched unless you choose Patch the game.".to_string(),
                "guide-mod",
                "Open Changes",
                View::Mod,
            ),
            (
                IconName::Shirt,
                "Skins, models & textures",
                format!(
                    "Open Champions ({}), pick a champion, unfold a skin, click any texture, mesh or material, then click Replace… with your PNG, DDS, glTF or FBX.",
                    key_hint("⌘1")
                ),
                "guide-champions",
                "Open Champions",
                View::Champions,
            ),
            (
                IconName::SlidersHorizontal,
                "Stats, cards, talents & texts",
                format!(
                    "Open Items & cards ({}) or a champion's Abilities, pick one, and change its damage, cooldown, name or description. Everything else is under All fields and in All data tables ({}).",
                    key_hint("⌘7"),
                    key_hint("⌘3")
                ),
                "guide-assembly",
                "Open Items & cards",
                View::Items,
            ),
            (
                IconName::AudioLines,
                "Voice lines, music & effects",
                format!(
                    "Open Sounds ({}), pick a champion and an event, listen to any clip, and click Replace… with an .ogg, .wav or .wem file.",
                    key_hint("⌘4")
                ),
                "guide-audio",
                "Open Sounds",
                View::Audio,
            ),
            (
                IconName::Rocket,
                "Maps & testing in game",
                format!(
                    "Open Maps ({}) to move actors, edit Kismet scripts or Matinee cutscenes, and bake lighting. When ready, press Build & install ({}) at the bottom left and launch from Tempest Launcher.",
                    key_hint("⌘5"),
                    key_hint("⌘⇧B")
                ),
                "guide-map",
                "Open Maps",
                View::Map,
            ),
        ];
        window.open_dialog(cx, move |dialog, window, cx| {
            let max_w = window.viewport_size().width * 0.94;
            let theme = cx.theme().clone();
            let mut body = v_flex()
                .gap_2p5()
                .child(div().text_sm().text_color(theme.muted_foreground).whitespace_normal().child(format!(
                    "Press {} anytime to search champions, game data tables, packages, UI movies and commands in one place.",
                    key_hint("⌘K")
                )));
            for (icon, title, detail, btn_id, btn_label, target_view) in &topics {
                let me = me.clone();
                let v = *target_view;
                let btn_id = *btn_id;
                let btn_label = *btn_label;
                body = body.child(
                    h_flex()
                        .items_start()
                        .gap_3()
                        .p_3()
                        .rounded_lg()
                        .border_1()
                        .border_color(theme.border)
                        .bg(theme.sidebar)
                        .child(div().flex_none().size(px(28.0)).rounded_md().bg(theme.secondary).flex().items_center().justify_center().child(Icon::new(*icon).small().text_color(theme.foreground)))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_1p5()
                                .child(
                                    h_flex()
                                        .gap_2()
                                        .flex_wrap()
                                        .child(div().flex_1().min_w_0().text_sm().font_weight(gpui::FontWeight::SEMIBOLD).child(*title))
                                        .child(
                                            div()
                                                .relative()
                                                .flex_none()
                                                .child(
                                                    Button::new(btn_id)
                                                        .xsmall()
                                                        .icon(Icon::new(IconName::ArrowRight))
                                                        .label(btn_label)
                                                        .disabled(!has_dir)
                                                        .when(!has_dir, |b| b.tooltip("Open a game folder first"))
                                                        .on_click(move |_, window, cx| {
                                                            window.close_dialog(cx);
                                                            let _ = me.update(cx, |this, cx| {
                                                                this.set_view(v, window, cx);
                                                            });
                                                        }),
                                                )
                                                .child(crate::driver::probe(btn_id)),
                                        ),
                                )
                                .child(div().text_xs().text_color(theme.muted_foreground).whitespace_normal().child(detail.clone())),
                        ),
                );
            }
            dialog
                .title("How modding works")
                .w(px(620.0))
                .max_w(max_w)
                .child(div().id("quick-guide").max_h(px(560.0)).overflow_y_scroll().child(body))
                .footer(h_flex().w_full().justify_end().child(Button::new("guide-close").primary().label("Got it").on_click(|_, window, cx| window.close_dialog(cx))))
        });
    }

    pub(super) fn show_shortcuts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut groups: Vec<(&'static str, Vec<(&'static str, String)>)> = Vec::new();
        for c in Cmd::ALL {
            let info = c.info();
            if info.keys.is_empty() {
                continue;
            }
            match groups.iter_mut().find(|g| g.0 == info.group) {
                Some(g) => g.1.push((info.title, key_hint(info.keys))),
                None => groups.push((info.group, vec![(info.title, key_hint(info.keys))])),
            }
        }
        let extra: [(&'static str, &[(&'static str, &'static str)]); 5] = [
            (
                "Lists, trees & inspector",
                &[
                    ("Move through items", "↑ ↓ · Home · End"),
                    ("Collapse, expand or go to parent", "← →"),
                    ("Open in a new tab", "⌘-click · Middle-click"),
                    ("Edit property or flip boolean", "Click · Enter · Esc"),
                    ("Context menu", "Right-click"),
                ],
            ),
            (
                "Game data grid",
                &[
                    ("Move between cells", "↑ ↓ ← → · Tab · ⇧Tab"),
                    ("Extend row selection", "⇧↑ · ⇧↓ · ⌘A"),
                    ("Edit cell or confirm", "Enter · F2 · Esc"),
                    ("Copy & paste rows", "⌘C · ⌘V"),
                ],
            ),
            (
                "Mesh, material & particle previews",
                &[
                    ("Orbit", "Drag · ← → ↑ ↓"),
                    ("Pan", "Right-drag · Middle-drag · ⇧drag"),
                    ("Zoom", "Wheel · + −"),
                    ("Fit", "F · Double-click"),
                ],
            ),
            (
                "Maps & Kismet",
                &[
                    ("Move / Rotate / Scale actor", "W / E / R"),
                    ("Frame selected actor", "F"),
                    ("Add actor", "⇧A"),
                    ("Snap to grid", "G"),
                    ("Fly camera (adapts to AZERTY)", "Right-drag + WASD"),
                    ("Orbit, pan & zoom", "Drag · Middle-drag · Wheel"),
                ],
            ),
            (
                "UI Movies (SWF)",
                &[
                    ("Select & move on stage", "V"),
                    ("Free transform on stage", "Q"),
                    ("Pan stage", "Space + drag"),
                    ("Fit stage to view", "⌘0"),
                    ("Nudge movie clip on stage", "↑ ↓ ← → · ⇧×10"),
                    ("Enter / leave movie clip", "Enter · ⌫"),
                ],
            ),
        ];
        for (g, rows) in extra {
            groups.push((g, rows.iter().map(|(t, k)| (*t, key_hint(k))).collect()));
        }
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter shortcuts by action, key or view…"));
        cx.subscribe_in(&filter, window, |_, _, e: &InputEvent, window, _| {
            if matches!(e, InputEvent::Change) {
                window.refresh();
            }
        })
        .detach();
        let first = std::cell::Cell::new(true);
        window.open_dialog(cx, move |dialog, window, cx| {
            if first.replace(false) {
                filter.update(cx, |s, cx| s.focus(window, cx));
            }
            let theme = cx.theme().clone();
            let q = filter.read(cx).value().trim().to_ascii_lowercase();
            let mut body = v_flex().gap_3();
            let mut matched = 0usize;
            for (g, items) in &groups {
                let hits: Vec<&(&'static str, String)> = items
                    .iter()
                    .filter(|(t, k)| q.is_empty() || g.to_ascii_lowercase().contains(&q) || t.to_ascii_lowercase().contains(&q) || k.to_ascii_lowercase().contains(&q))
                    .collect();
                if hits.is_empty() {
                    continue;
                }
                matched += hits.len();
                let mut col = v_flex().gap_0p5().child(div().text_xs().font_weight(gpui::FontWeight::SEMIBOLD).text_color(theme.muted_foreground).child(g.to_string()));
                for (t, k) in hits {
                    col = col.child(h_flex().gap_2().py_0p5().text_sm().child(div().flex_1().min_w_0().child(*t)).child(div().flex_none().font_family(crate::studio::ui::mono()).text_xs().px_1().rounded_sm().border_1().border_color(theme.border).bg(theme.secondary).child(k.clone())));
                }
                body = body.child(col);
            }
            if matched == 0 {
                body = body.child(div().h(px(180.0)).child(ui::empty(IconName::Search, "No matching shortcuts", "Try searching by action (save, build, orbit, cell) or key.", &theme)));
            }
            dialog
                .title("Keyboard shortcuts")
                .w(px(580.0))
                .child(
                    v_flex()
                        .gap_2p5()
                        .child(Input::new(&filter).small().cleanable(true).prefix(Icon::new(IconName::Search).small().text_color(theme.muted_foreground)))
                        .child(div().id("shortcuts").max_h(px(480.0)).overflow_y_scroll().child(body)),
                )
        });
    }

    /// Dev: a step of the test driver that is not an input event.
    pub fn drive(&mut self, verb: &str, arg: &str, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        let arg = arg.trim();
        match verb {
            "folder" => self.open_workspace(arg.to_string(), cx),
            "package" => {
                let p = self.packages.iter().find(|p| p.name.eq_ignore_ascii_case(arg) || file_name(&p.path).eq_ignore_ascii_case(arg)).ok_or_else(|| format!("no package {arg}"))?;
                let path = p.path.clone();
                self.user_open_package(path, cx);
            }
            "select" => {
                let t = self.open.as_ref().ok_or("no package is open")?;
                let i = match arg.parse::<usize>() {
                    Ok(i) => i,
                    Err(_) => (0..t.exports.len()).find(|&i| t.exports[i].name.eq_ignore_ascii_case(arg)).ok_or_else(|| format!("no export {arg}"))?,
                };
                self.reveal(i, cx);
                self.user_select_export(i, cx);
            }
            "run" => {
                let c = Cmd::ALL.iter().copied().find(|c| c.id() == arg).ok_or_else(|| format!("no command {arg}"))?;
                self.run(c, window, cx);
            }
            "view" => {
                let v = View::from_name(arg).unwrap_or(View::Packages);
                self.set_view(v, window, cx);
            }
            "items" => return self.drive_items(arg, window, cx),
            "tab" => {
                self.tab = match arg {
                    "refs" => inspector::Tab::References,
                    "source" => inspector::Tab::Source,
                    "dump" => inspector::Tab::Dump,
                    _ => inspector::Tab::Properties,
                };
                self.load_tab(cx);
            }
            "palette" => self.open_palette(arg, window, cx),
            "query" => {
                let state = self.palette.as_ref().map(|p| p.state.clone()).ok_or("no palette")?;
                let q = arg.to_string();
                let me = cx.entity();
                window.defer(cx, move |window, cx| {
                    state.update(cx, |st, cx| st.set_query(q.clone(), window, cx));
                    me.update(cx, |s, cx| s.palette_query(q, cx));
                });
            }
            "pick" => {
                let row = arg.parse::<usize>().map_err(|_| "pick <row>")?;
                self.palette_confirm(row, window, cx);
            }
            "set" => {
                let (p, v) = arg.split_once('=').ok_or("set <prop>=<value>")?;
                self.set_property(p.to_string(), v.to_string(), cx);
            }
            "meshgrid" | "meshskel" => {
                let grid = verb == "meshgrid";
                let views = [self.mesh.clone(), self.anim_view()];
                for m in views.into_iter().flatten() {
                    let mut st = m.borrow_mut();
                    if grid {
                        st.view.show_grid = !st.view.show_grid;
                    } else {
                        st.view.show_skeleton = !st.view.show_skeleton;
                    }
                    st.dirty = true;
                }
            }
            "meshwire" => {
                if let Some(m) = self.mesh.clone() {
                    m.borrow_mut().toggle_wireframe();
                }
            }
            // `meshpreview <slot> <package> <export>` / `meshpreview stop`
            "meshpreview" => {
                let a: Vec<&str> = arg.split_whitespace().collect();
                match a.as_slice() {
                    ["stop"] => self.stop_material_preview(None, cx),
                    [slot, package, export] => {
                        let p = self.packages.iter().find(|p| p.name.eq_ignore_ascii_case(package)).ok_or("no such package")?;
                        let (file, package) = (p.path.clone(), p.name.clone());
                        let export = export.parse::<usize>().map_err(|_| "meshpreview <slot> <package> <export>")?;
                        let slot = slot.parse::<usize>().map_err(|_| "meshpreview <slot> <package> <export>")?;
                        self.preview_slot_material(slot, mesh::PreviewSlot { file, export, package, object: format!("export {export}") }, cx);
                    }
                    _ => return Err("meshpreview <slot> <package> <export> | meshpreview stop".into()),
                }
            }
            "meshlod" => {
                let lod = arg.parse::<usize>().map_err(|_| "meshlod <n>")?;
                let (path, i) = (self.open.as_ref().map(|t| t.path.clone()).unwrap_or_default(), self.selected_export.ok_or("nothing selected")?);
                self.load_mesh(path, i, lod, cx);
            }
            // `upgrade <mod>|<out.tempest>`: Upgrade a mod to deltas without the file dialogs.
            "upgrade" => {
                let (input, out) = arg.split_once('|').ok_or("upgrade <mod>|<out.tempest>")?;
                self.upgrade_mod_to(input.trim().into(), out.trim().into(), cx);
            }
            "project" => {
                let (verb, rest) = arg.split_once(' ').unwrap_or((arg, ""));
                match verb {
                    "new" => {
                        let (loc, name) = rest.split_once(' ').ok_or("project new <folder> <name>")?;
                        let p = project::Project { file: String::new(), name: name.to_string(), id: project::id_of(name), author: "test".into(), version: "1.0.0".into(), files: Vec::new(), cooker: serde_json::Value::Null, ranges: json!({}) };
                        self.create_project(p, std::path::PathBuf::from(loc), window, cx);
                    }
                    "open" => self.open_project(rest.to_string(), cx),
                    "close" => self.close_project_now(true, None, cx),
                    "save" => self.save_project(cx),
                    "convert" => self.convert_project(window, cx),
                    "share" => self.share_project(rest.to_string(), Some(("Test".into(), "test@example.com".into())), window, cx),
                    "clone" => {
                        let (address, dir) = rest.split_once('|').ok_or("project clone <address>|<folder>")?;
                        self.clone_project(address.trim().into(), dir.trim().into(), window, cx);
                    }
                    "identity" => self.shared.git()?.set_identity(rest, "test@example.com").map_err(|e| e.to_string())?,
                    "icon" => {
                        let mut p = self.project.clone().ok_or("no project")?;
                        if !p.cooker.is_object() {
                            p.cooker = json!({});
                        }
                        p.cooker["icon"] = json!(rest);
                        self.set_project_details(p.name, p.id, p.author, p.version, p.cooker, cx);
                        self.cooker = None;
                    }
                    "sync" => self.start_sync(Some(rest.to_string()).filter(|m| !m.is_empty()), true, serde_json::Value::Null, window, cx),
                    "commit" => self.start_sync(Some(rest.to_string()), false, serde_json::Value::Null, window, cx),
                    "answer" => self.answer_all(rest, window, cx)?,
                    "stop" => {
                        window.close_dialog(cx);
                        self.stop_merge(window, cx);
                    }
                    "focus" => self.window_activated(true, cx),
                    "state" => println!("{}", self.shared_json()),
                    _ => return Err("project new|open|close|save|convert|share|clone|identity|icon|sync|commit|answer|stop|focus|state".into()),
                }
            }
            "wizard" => {
                let (verb, rest) = arg.split_once(' ').unwrap_or((arg, ""));
                match verb {
                    "open" => {
                        let kind = wizard::Kind::from_name(rest.trim());
                        self.open_wizard(kind, None, window, cx);
                    }
                    "close" => self.wizard = None,
                    _ => {
                        let w = self.wizard.clone().ok_or("no wizard")?;
                        let (verb, rest) = (verb.to_string(), rest.to_string());
                        window.defer(cx, move |window, cx| {
                            w.update(cx, |w, cx| w.drive(&verb, &rest, window, cx));
                        });
                    }
                }
            }
            "audio" => {
                self.set_view(View::Audio, window, cx);
                return self.drive_audio(arg, cx);
            }
            "twrk-save" => self.save_workspace_to(false, Some(arg.to_string()), cx),
            "twrk-open" => self.open_workspace_file(arg.to_string(), cx),
            "sound" => return self.drive_sound(arg, cx),
            "anim" => return self.drive_anim(arg, cx),
            "particles" => return self.drive_particles(arg, cx),
            "movie" => {
                let m = self.movie_editor(window, cx).ok_or("no movie is shown")?;
                let (verb, rest) = arg.split_once(' ').unwrap_or((arg, ""));
                let (verb, rest) = (verb.to_string(), rest.to_string());
                return m.update(cx, |m, cx| m.drive(&verb, &rest, window, cx));
            }
            "material" => return self.drive_material(arg, window, cx),
            "dialog" => return dialogs::drive(arg, window, cx),
            _ => return Err(format!("unknown step {verb}")),
        }
        cx.notify();
        Ok(())
    }

    pub(super) fn bind_actions(&mut self, root: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        root.on_action(cx.listener(Self::undo))
            .on_action(cx.listener(|this, a: &super::menus::RunCmd, window, cx| {
                if let Some(c) = Cmd::ALL.get(a.index) {
                    this.run(*c, window, cx);
                }
            }))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(Self::save))
            .on_action(cx.listener(|this, _: &NewTab, _, cx| this.new_tab(None, cx)))
            .on_action(cx.listener(|this, _: &CloseTab, _, cx| this.close_tab(this.active_tab, cx)))
            .on_action(cx.listener(|this, _: &NextTab, _, cx| this.cycle_tab(1, cx)))
            .on_action(cx.listener(|this, _: &PrevTab, _, cx| this.cycle_tab(-1, cx)))
            .on_action(cx.listener(Self::back))
            .on_action(cx.listener(Self::forward))
            .on_action(cx.listener(|this, _: &Up, window, cx| this.list_step(-1, window, cx)))
            .on_action(cx.listener(|this, _: &Down, window, cx| this.list_step(1, window, cx)))
            .on_action(cx.listener(|this, _: &First, window, cx| this.list_step(isize::MIN, window, cx)))
            .on_action(cx.listener(|this, _: &Last, window, cx| this.list_step(isize::MAX, window, cx)))
            .on_action(cx.listener(|this, _: &Left, _, cx| this.on_left(cx)))
            .on_action(cx.listener(|this, _: &Right, _, cx| this.on_right(cx)))
            .on_action(cx.listener(|this, _: &Commands, window, cx| this.run(Cmd::Commands, window, cx)))
            .on_action(cx.listener(|this, _: &CommandList, window, cx| this.run(Cmd::CommandList, window, cx)))
            .on_action(cx.listener(|this, _: &GoToPackage, window, cx| this.run(Cmd::GoToPackage, window, cx)))
            .on_action(cx.listener(|this, _: &GoToObject, window, cx| this.run(Cmd::GoToObject, window, cx)))
            .on_action(cx.listener(|this, _: &SearchAll, window, cx| this.run(Cmd::SearchAll, window, cx)))
            .on_action(cx.listener(|this, _: &FindInView, window, cx| this.run(Cmd::FindInView, window, cx)))
            .on_action(cx.listener(|this, _: &Shortcuts, window, cx| this.run(Cmd::Shortcuts, window, cx)))
            .on_action(cx.listener(|this, _: &QuickGuide, window, cx| this.run(Cmd::QuickGuide, window, cx)))
            .on_action(cx.listener(|this, _: &Settings, window, cx| this.run(Cmd::Settings, window, cx)))
            .on_action(cx.listener(|this, _: &Create, window, cx| this.run(Cmd::Create, window, cx)))
            .on_action(cx.listener(|this, _: &NewWindow, window, cx| this.run(Cmd::NewWindow, window, cx)))
            .on_action(cx.listener(|this, _: &ToggleSide, _, cx| this.toggle_pane(false, cx)))
            .on_action(cx.listener(|this, _: &ToggleSecond, _, cx| this.toggle_pane(true, cx)))
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| this.zoom_by(0.1, cx)))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| this.zoom_by(-0.1, cx)))
            .on_action(cx.listener(|this, _: &ZoomReset, _, cx| this.zoom_by(0.0, cx)))
            .on_action(cx.listener(|this, _: &CopyPath, window, cx| this.run(Cmd::CopyPath, window, cx)))
            .on_action(cx.listener(|this, _: &ShowHome, window, cx| this.set_view(View::Home, window, cx)))
            .on_action(cx.listener(|this, _: &ShowChampions, window, cx| this.set_view(View::Champions, window, cx)))
            .on_action(cx.listener(|this, _: &ShowItems, window, cx| this.run(Cmd::ShowItems, window, cx)))
            .on_action(cx.listener(|this, _: &ShowMenus, window, cx| this.run(Cmd::ShowMenus, window, cx)))
            .on_action(cx.listener(|this, _: &ShowShare, window, cx| this.run(Cmd::ShowShare, window, cx)))
            .on_action(cx.listener(|this, _: &ToggleNav, window, cx| this.run(Cmd::ToggleNav, window, cx)))
            .on_action(cx.listener(|this, _: &ShowPackages, window, cx| this.set_view(View::Packages, window, cx)))
            .on_action(cx.listener(|this, _: &ShowAssembly, window, cx| this.set_view(View::Assembly, window, cx)))
            .on_action(cx.listener(|this, _: &ShowMod, window, cx| this.set_view(View::Mod, window, cx)))
            .on_action(cx.listener(|this, _: &BuildAndInstall, window, cx| this.run(Cmd::BuildAndInstall, window, cx)))
            .on_action(cx.listener(|this, _: &ShowAudio, window, cx| this.set_view(View::Audio, window, cx)))
            .on_action(cx.listener(|this, _: &ShowMap, window, cx| this.set_view(View::Map, window, cx)))
            .on_action(cx.listener(|this, _: &Rename, window, cx| this.run(Cmd::Rename, window, cx)))
            .on_action(cx.listener(|this, _: &SaveWorkspace, window, cx| this.run(Cmd::SaveWorkspace, window, cx)))
            .on_action(cx.listener(|this, _: &OpenWorkspaceFile, window, cx| this.run(Cmd::OpenWorkspaceFile, window, cx)))
            .on_action(cx.listener(|this, _: &Duplicate, window, cx| this.run(Cmd::Duplicate, window, cx)))
            .on_action(cx.listener(|this, _: &Delete, window, cx| this.run(Cmd::Delete, window, cx)))
            .on_action(cx.listener(|this, _: &NewRow, window, cx| this.run(Cmd::AsmNewRow, window, cx)))
            // Escape closes the omnibox/overlay or leaves a value being edited as it was.
            .on_action(cx.listener(|this, _: &Cancel, window, cx| {
                if this.palette.is_some() {
                    this.close_palette(window, cx);
                } else if this.editing.is_some() {
                    this.cancel_edit(cx);
                    this.focus.focus(window, cx);
                } else if this.panes.get().overlay {
                    this.close_overlay(cx);
                } else {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &OpenFile, window, cx| this.run(Cmd::OpenFile, window, cx)))
            .on_action(cx.listener(|this, _: &SaveAs, window, cx| this.run(Cmd::SaveAs, window, cx)))
            .on_action(cx.listener(|this, _: &FindReplace, window, cx| this.run(Cmd::FindReplace, window, cx)))
    }
}

pub fn bind_keys(cx: &mut App) {
    let m = if cfg!(target_os = "macos") { "cmd" } else { "ctrl" };
    let k = |keys: &str| -> &'static str { Box::leak(keys.replace("mod", m).into_boxed_str()) };
    cx.bind_keys([
        KeyBinding::new(k("mod-q"), super::menus::Quit, None),
        KeyBinding::new(k("mod-z"), Undo, Some("Studio")),
        KeyBinding::new(k("mod-shift-z"), Redo, Some("Studio")),
        KeyBinding::new(k("mod-s"), Save, Some("Studio")),
        KeyBinding::new(k("mod-k"), Commands, Some("Studio")),
        KeyBinding::new(k("mod-shift-p"), CommandList, Some("Studio")),
        KeyBinding::new(k("mod-p"), GoToPackage, Some("Studio")),
        KeyBinding::new(k("mod-shift-o"), GoToObject, Some("Studio")),
        KeyBinding::new(k("mod-shift-f"), SearchAll, Some("Studio")),
        KeyBinding::new(k("mod-f"), FindInView, Some("Studio")),
        KeyBinding::new(k("mod-o"), OpenFile, Some("Studio")),
        KeyBinding::new(k("mod-shift-s"), SaveAs, Some("Studio")),
        KeyBinding::new(k("mod-shift-b"), BuildAndInstall, Some("Studio")),

        KeyBinding::new(k("mod-t"), NewTab, Some("Studio")),
        KeyBinding::new(k("mod-w"), CloseTab, Some("Studio")),
        KeyBinding::new("alt-1", ShowHome, Some("Studio")),
        KeyBinding::new(k("mod-shift-h"), ShowHome, Some("Studio")),
        KeyBinding::new(k("mod-1"), ShowChampions, Some("Studio")),
        KeyBinding::new(k("mod-2"), ShowPackages, Some("Studio")),
        KeyBinding::new(k("mod-3"), ShowAssembly, Some("Studio")),
        KeyBinding::new(k("mod-6"), ShowMod, Some("Studio")),
        KeyBinding::new(k("mod-4"), ShowAudio, Some("Studio")),
        KeyBinding::new(k("mod-5"), ShowMap, Some("Studio")),
        KeyBinding::new(k("mod-7"), ShowItems, Some("Studio")),
        KeyBinding::new(k("mod-8"), ShowMenus, Some("Studio")),
        KeyBinding::new(k("mod-9"), ShowShare, Some("Studio")),
        KeyBinding::new(k("mod-shift-m"), ToggleNav, Some("Studio")),
        KeyBinding::new(k("mod-d"), Duplicate, Some("Exports")),
        KeyBinding::new(k("mod-alt-s"), SaveWorkspace, Some("Studio")),
        KeyBinding::new(k("mod-alt-o"), OpenWorkspaceFile, Some("Studio")),
        KeyBinding::new("f1", Shortcuts, Some("Studio")),
        KeyBinding::new(k("mod-,"), Settings, Some("Studio")),
        KeyBinding::new(k("mod-n"), Create, Some("Studio")),
        KeyBinding::new(k("mod-shift-n"), NewWindow, Some("Studio")),
        KeyBinding::new(k("mod-b"), ToggleSide, Some("Studio")),
        KeyBinding::new(k("mod-j"), ToggleSecond, Some("Studio")),
        KeyBinding::new(k("mod-="), ZoomIn, Some("Studio")),
        KeyBinding::new(k("mod-+"), ZoomIn, Some("Studio")),
        KeyBinding::new(k("mod--"), ZoomOut, Some("Studio")),
        KeyBinding::new(k("mod-0"), ZoomReset, Some("Studio")),
        KeyBinding::new(k("mod-shift-c"), CopyPath, Some("Exports")),
        KeyBinding::new("f2", Rename, Some("Exports")),
        KeyBinding::new("backspace", Delete, Some("Exports")),
        KeyBinding::new("delete", Delete, Some("Exports")),
        KeyBinding::new("ctrl-tab", NextTab, Some("Studio")),
        KeyBinding::new("ctrl-shift-tab", PrevTab, Some("Studio")),
        KeyBinding::new("alt-left", Back, Some("Studio")),
        KeyBinding::new("alt-right", Forward, Some("Studio")),
        KeyBinding::new("up", Up, Some("Packages")),
        KeyBinding::new("down", Down, Some("Packages")),
        KeyBinding::new("home", First, Some("Packages")),
        KeyBinding::new("end", Last, Some("Packages")),
        KeyBinding::new("up", Up, Some("Exports")),
        KeyBinding::new("down", Down, Some("Exports")),
        KeyBinding::new("home", First, Some("Exports")),
        KeyBinding::new("end", Last, Some("Exports")),
        KeyBinding::new("left", Left, Some("Exports")),
        KeyBinding::new("right", Right, Some("Exports")),
        KeyBinding::new(k("mod-c"), CopyRows, Some("Assembly")),
        KeyBinding::new(k("mod-v"), PasteRows, Some("Assembly")),
        KeyBinding::new(k("mod-a"), SelectAll, Some("Assembly")),
        KeyBinding::new(k("mod-d"), Duplicate, Some("Assembly")),
        KeyBinding::new(k("mod-shift-enter"), NewRow, Some("Assembly")),
        KeyBinding::new("up", Up, Some("Assembly")),
        KeyBinding::new("down", Down, Some("Assembly")),
        KeyBinding::new("shift-up", ExtendUp, Some("Assembly")),
        KeyBinding::new("shift-down", ExtendDown, Some("Assembly")),
        KeyBinding::new("left", Left, Some("Assembly")),
        KeyBinding::new("right", Right, Some("Assembly")),
        KeyBinding::new("tab", NextCell, Some("Assembly")),
        KeyBinding::new("shift-tab", PrevCell, Some("Assembly")),
        KeyBinding::new("home", First, Some("Assembly")),
        KeyBinding::new("end", Last, Some("Assembly")),
        KeyBinding::new("pageup", PageUp, Some("Assembly")),
        KeyBinding::new("pagedown", PageDown, Some("Assembly")),
        KeyBinding::new("enter", Activate, Some("Assembly")),
        KeyBinding::new("f2", Activate, Some("Assembly")),
        KeyBinding::new("escape", Cancel, Some("Assembly")),
        KeyBinding::new("delete", Delete, Some("Assembly")),
        KeyBinding::new("backspace", Delete, Some("Assembly")),
        KeyBinding::new(k("mod-enter"), CompileSource, Some("SourceEdit")),
        // Escape in a field being edited, the palette, or a compact overlay.
        KeyBinding::new("escape", Cancel, Some("Studio")),
        KeyBinding::new("escape", Cancel, Some("Studio > Input")),
        // In a cell's or a field's editor: Tab applies and moves on, Escape leaves it as it was.
        KeyBinding::new("tab", NextCell, Some("AsmEdit > Input")),
        KeyBinding::new("shift-tab", PrevCell, Some("AsmEdit > Input")),
        KeyBinding::new("escape", Cancel, Some("AsmEdit > Input")),
        KeyBinding::new(k("mod-enter"), Activate, Some("AsmEdit > Input")),
    ]);
    if cfg!(target_os = "macos") {
        cx.bind_keys([KeyBinding::new("cmd-[", Back, Some("Studio")), KeyBinding::new("cmd-]", Forward, Some("Studio"))]);
    } else {
        // ⌘H hides the app on macOS.
        cx.bind_keys([KeyBinding::new("ctrl-h", FindReplace, Some("Studio")), KeyBinding::new("ctrl-y", Redo, Some("Studio"))]);
    }
}
