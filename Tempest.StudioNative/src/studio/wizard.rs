//! **Create** (⌘N): one guided way to make anything new, step by step.
//! The first step asks what to make: a texture, mesh, sound or movie from a
//! file, a material instance, a copy of an object, a package or a group, or
//! game content (an ability, card, cosmetic, map, champion or skin). Each kind then
//! asks only what it needs (the file, the object it is modelled on, where
//! it goes and its name), shows what will happen, and makes it as unsaved,
//! undoable edits. Objects are always made like an existing one of their
//! kind (`object.add` with a template), so their settings fit the game.
//! Game content ends on a page telling what was made and, from `mcts.check`,
//! what it still lacks to show in the game.
//! Scripts: a Lua script for Tempest Scripting (a starter file in the
//! project's `mod-files/scripts/`, or a folder you pick) or an UnrealScript
//! class compiled into a script package (`script.compile {create}`).

use std::sync::Arc;

use gpui::{div, img, prelude::*, px, AnyElement, App, Context, Entity, ExternalPaths, FocusHandle, Image, ImageFormat, ObjectFit, PathPromptOptions, SharedString, Subscription, WeakEntity, Window};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::checkbox::Checkbox;
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::menu::DropdownMenu;
use gpui_component::{h_flex, v_flex, ActiveTheme, Disableable, Icon, Sizable, Selectable};
use gpui_kit_assets::IconName;
use serde_json::{json, Value as J};
use tempest_assets::mcts::content::{map_core, map_file, mode_of, MODES};

use super::sale::SaleForm;
use super::{file_name, Place, Studio, Tone};
use crate::backend::Backend;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Texture,
    StaticMesh,
    SkeletalMesh,
    Sound,
    Movie,
    MaterialInstance,
    Copy,
    Package,
    Group,
    Ability,
    Card,
    /// A card of the first step: opens the cosmetic kinds.
    Cosmetic,
    Title,
    Avatar,
    LoadingFrame,
    LoadingScreen,
    DeathCard,
    Spray,
    Emote,
    DeathStamp,
    Announcer,
    Music,
    Mount,
    Pose,
    Item,
    Map,
    Champion,
    Skin,
    LuaScript,
    UnrealClass,
}

/// What a new Lua script starts with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Starter {
    Event,
    Command,
    Key,
    Empty,
}

impl Starter {
    const ALL: [Starter; 4] = [Starter::Event, Starter::Command, Starter::Key, Starter::Empty];

    fn title(self) -> &'static str {
        match self {
            Starter::Event => "Game event",
            Starter::Command => "Console command",
            Starter::Key => "Key binding",
            Starter::Empty => "Empty",
        }
    }

    fn body(self, name: &str) -> String {
        let head = format!("-- {name}.lua: runs in the game with Tempest Scripting. Dev copies in <game>/mods/<id>/scripts/\n-- reload when saved; the API is in Tempest.Scripting/README.md.\n\n");
        head + match self {
            Starter::Event => "-- After a player joins a match: `this` is the game, `params` the call's parameters.\ntempest.on(\"PostLogin\", function(this, params)\n\tlocal pc = params.NewPlayer\n\tif pc and pc.PlayerReplicationInfo then\n\t\ttempest.log(\"joined: \" .. tostring(pc.PlayerReplicationInfo.PlayerName))\n\tend\nend)\n",
            Starter::Command => "-- Type `hello` (or `hello Kyiro`) in the game's console.\ntempest.command(\"hello\", function(pc, rest, argv)\n\ttempest.toast(\"Hello\" .. (rest ~= \"\" and (\", \" .. rest) or \"\") .. \"!\")\nend, \"hello [name]: says hello\")\n",
            Starter::Key => "-- Ctrl+F6 in the game; returning true keeps the key from the game.\ntempest.on_key(\"Ctrl+F6\", function()\n\ttempest.toast(\"Ctrl+F6 pressed\")\n\treturn true\nend)\n",
            Starter::Empty => "local cfg = tempest.config({})\n",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Choose,
    File,
    Champion,
    Model,
    Textures,
    Place,
    Details,
    Picture,
    Review,
}

impl Step {
    fn title(self) -> &'static str {
        match self {
            Step::Choose => "What to make",
            Step::File => "The file",
            Step::Champion => "The champion",
            Step::Model => "Based on",
            Step::Textures => "Textures",
            Step::Place => "Name and place",
            Step::Details => "Name and text",
            Step::Picture => "Picture",
            Step::Review => "Check and create",
        }
    }
}

impl Kind {
    const PACKAGE: &'static [Kind] = &[Kind::Texture, Kind::StaticMesh, Kind::SkeletalMesh, Kind::MaterialInstance, Kind::Sound, Kind::Movie, Kind::Copy, Kind::Package, Kind::Group];
    const CONTENT: &'static [Kind] = &[Kind::Skin, Kind::Champion, Kind::Ability, Kind::Card, Kind::Cosmetic, Kind::Map];
    const GAME: &'static [Kind] = &[Kind::Skin, Kind::Champion, Kind::Ability, Kind::Card, Kind::Map];
    /// The cosmetics made most, on the first page.
    const COMMON: &'static [Kind] = &[Kind::Title, Kind::Avatar, Kind::LoadingFrame, Kind::LoadingScreen, Kind::Spray, Kind::Cosmetic];
    const PROFILE: &'static [Kind] = &[Kind::Title, Kind::Avatar, Kind::LoadingFrame, Kind::LoadingScreen, Kind::DeathCard];
    const IN_MATCH: &'static [Kind] = &[Kind::Spray, Kind::Emote, Kind::DeathStamp, Kind::Announcer, Kind::Music, Kind::Mount, Kind::Pose];
    const OTHER_ITEMS: &'static [Kind] = &[Kind::Item];
    const COSMETICS: &'static [Kind] = &[
        Kind::Title,
        Kind::Avatar,
        Kind::LoadingFrame,
        Kind::LoadingScreen,
        Kind::DeathCard,
        Kind::Spray,
        Kind::Emote,
        Kind::DeathStamp,
        Kind::Announcer,
        Kind::Music,
        Kind::Mount,
        Kind::Pose,
        Kind::Item,
    ];
    const SCRIPTS: &'static [Kind] = &[Kind::LuaScript, Kind::UnrealClass];
    const CHOOSE_MODELS: &'static [Kind] = &[Kind::Texture, Kind::MaterialInstance, Kind::StaticMesh, Kind::SkeletalMesh];
    const CHOOSE_FILES: &'static [Kind] = &[Kind::Texture, Kind::MaterialInstance, Kind::Sound, Kind::StaticMesh, Kind::SkeletalMesh, Kind::Movie];
    const CHOOSE_CODE_PKGS: &'static [Kind] = &[Kind::Copy, Kind::Package, Kind::Group, Kind::UnrealClass, Kind::LuaScript];
    const PACKAGE_MEDIA_COPY: &'static [Kind] = &[Kind::Sound, Kind::Movie, Kind::Copy];
    const PACKAGE_CONTAINERS: &'static [Kind] = &[Kind::Package, Kind::Group];

    fn title(self) -> &'static str {
        match self {
            Kind::Texture => "Texture",
            Kind::StaticMesh => "Static mesh",
            Kind::SkeletalMesh => "Skeletal mesh",
            Kind::Sound => "Sound",
            Kind::Movie => "UI movie",
            Kind::MaterialInstance => "Material instance",
            Kind::Copy => "Copy of an object",
            Kind::Package => "Package",
            Kind::Group => "Group",
            Kind::Ability => "Ability",
            Kind::Card => "Card or talent",
            Kind::Cosmetic => "More cosmetics",
            Kind::Title => "Title",
            Kind::Avatar => "Avatar",
            Kind::LoadingFrame => "Loading frame",
            Kind::LoadingScreen => "Loading screen",
            Kind::DeathCard => "Death card",
            Kind::Spray => "Spray",
            Kind::Emote => "Emote",
            Kind::DeathStamp => "Death stamp",
            Kind::Announcer => "Announcer pack",
            Kind::Music => "Music pack",
            Kind::Mount => "Mount",
            Kind::Pose => "MVP pose",
            Kind::Item => "Other item",
            Kind::Map => "Map",
            Kind::Champion => "Champion",
            Kind::Skin => "Skin",
            Kind::LuaScript => "Lua script",
            Kind::UnrealClass => "UnrealScript class",
        }
    }

    fn blurb(self) -> &'static str {
        match self {
            Kind::Texture => "From a PNG or DDS image",
            Kind::StaticMesh => "From a glTF, FBX or OBJ model",
            Kind::SkeletalMesh => "From a rigged glTF or FBX model",
            Kind::Sound => "From an Ogg or WAV file",
            Kind::Movie => "From a GFX or SWF movie",
            Kind::MaterialInstance => "A material look with your textures",
            Kind::Copy => "Any object, with what it uses",
            Kind::Package => "An empty package for your objects",
            Kind::Group => "A folder inside a package",
            Kind::Ability => "An ability copied from a champion's",
            Kind::Card => "A loadout card or talent",
            Kind::Cosmetic => "An emote, mount, death card, announcer, music…",
            Kind::Title => "The line under a player's name",
            Kind::Avatar => "A player's profile picture",
            Kind::LoadingFrame => "The frame around a player's loading card",
            Kind::LoadingScreen => "A full picture shown while loading",
            Kind::DeathCard => "The card shown to whom you eliminate",
            Kind::Spray => "A picture sprayed in a match",
            Kind::Emote => "A champion's emote",
            Kind::DeathStamp => "The mark left where a player dies",
            Kind::Announcer => "A match announcer",
            Kind::Music => "The menus' music",
            Kind::Mount => "A mount",
            Kind::Pose => "A champion's pose as MVP",
            Kind::Item => "Any other item, like an existing one",
            Kind::Map => "A map from its .upk file, in a game mode",
            Kind::Champion => "A whole champion, from another",
            Kind::Skin => "A skin with every part",
            Kind::LuaScript => "Runs in the game with Tempest Scripting",
            Kind::UnrealClass => "A new class in a script package",
        }
    }

    fn icon(self) -> IconName {
        match self {
            Kind::Texture => IconName::Image,
            Kind::StaticMesh | Kind::SkeletalMesh => IconName::Box,
            Kind::Sound => IconName::Music,
            Kind::Movie => IconName::Film,
            Kind::MaterialInstance => IconName::Palette,
            Kind::Copy => IconName::Copy,
            Kind::Package => IconName::PackagePlus,
            Kind::Group => IconName::FolderPlus,
            Kind::Ability | Kind::Card => IconName::Sparkles,
            Kind::Cosmetic | Kind::Item => IconName::Store,
            Kind::Title | Kind::Spray | Kind::DeathStamp => IconName::Sparkles,
            Kind::Avatar | Kind::LoadingFrame | Kind::LoadingScreen | Kind::DeathCard => IconName::Image,
            Kind::Emote | Kind::Pose | Kind::Mount => IconName::Wand,
            Kind::Announcer => IconName::AudioLines,
            Kind::Music => IconName::Music,
            Kind::Map => IconName::Map,
            Kind::Champion => IconName::Wand,
            Kind::Skin => IconName::Shirt,
            Kind::LuaScript => IconName::SquareTerminal,
            Kind::UnrealClass => IconName::FileCode,
        }
    }

    fn steps(self) -> &'static [Step] {
        use Step::*;
        match self {
            Kind::Texture | Kind::StaticMesh | Kind::SkeletalMesh | Kind::Sound | Kind::Movie => &[Choose, File, Model, Place, Review],
            Kind::MaterialInstance => &[Choose, Model, Textures, Place, Review],
            Kind::Copy => &[Choose, Model, Place, Review],
            Kind::Package => &[Choose, Details, Review],
            Kind::Group => &[Choose, Place, Review],
            Kind::Ability | Kind::Card => &[Choose, Champion, Model, Details, Picture, Review],
            Kind::Skin => &[Choose, Champion, Model, Details, Review],
            Kind::Map => &[Choose, File, Details, Picture, Review],
            // Every title has the same icon.
            Kind::Title | Kind::Champion => &[Choose, Model, Details, Review],
            Kind::Cosmetic => &[Choose],
            k if k.cosmetic() => &[Choose, Model, Details, Picture, Review],
            _ => &[Choose, Details, Review],
        }
    }

    /// The driver's names: `texture`, `static-mesh`, `material-instance`…
    pub fn from_name(name: &str) -> Option<Kind> {
        Kind::PACKAGE.iter().chain(Kind::CONTENT).chain(Kind::COSMETICS).chain(Kind::SCRIPTS).copied().find(|k| format!("{k:?}").eq_ignore_ascii_case(&name.replace('-', "")))
    }

    fn content(self) -> bool {
        Kind::CONTENT.contains(&self) || self.cosmetic()
    }

    /// An item of the game's data: made by `mcts.create {kind: item}`.
    fn cosmetic(self) -> bool {
        Kind::COSMETICS.contains(&self)
    }

    /// Whether shops can sell it.
    fn sold(self) -> bool {
        self.cosmetic() || matches!(self, Kind::Skin | Kind::Champion)
    }

    /// `ITEM_TYPE_VALUE_ID` of the kind's items: what it can be made from.
    fn item_type(self) -> Option<u64> {
        Some(match self {
            Kind::Title => 15494,
            Kind::Avatar => 10754,
            Kind::LoadingFrame => 10895,
            Kind::LoadingScreen => 20066,
            Kind::DeathCard => 17844,
            Kind::Spray => 15289,
            Kind::Emote => 10879,
            Kind::DeathStamp => 17019,
            Kind::Announcer => 10913,
            Kind::Music => 17101,
            Kind::Mount => 15035,
            Kind::Pose => 15276,
            _ => return None,
        })
    }

    /// What a new one takes from its template besides the picture, and how to change it.
    fn keeps(self) -> Option<&'static str> {
        Some(match self {
            Kind::Emote => "It plays the template's animation, for the template's champion: pick an emote of the champion you want.",
            Kind::Pose => "It plays the template's pose, for the template's champion: pick a pose of the champion you want.",
            Kind::DeathStamp => "The mark in the match stays the template's (REF_DEPLOYABLE_ID in its row); your picture is the one in the menus.",
            Kind::Announcer => "The voice stays the template's (PACKAGE_REF_RES_ID in its row); your picture is the one in the menus.",
            Kind::Music => "The music stays the template's (MUSIC_RES_ID in its row); your picture is the one in the menus.",
            Kind::Mount => "The mount you ride stays the template's (REF_BOT_ID in its row); your picture is the one in the menus.",
            _ => return None,
        })
    }

    /// `a title`, `an avatar`, in lower case.
    fn a_name(self) -> String {
        let name = match self {
            Kind::Pose => "MVP pose".to_string(),
            k => k.title().to_lowercase(),
        };
        let an = name.starts_with(['a', 'e', 'i', 'o']) || self == Kind::Pose;
        format!("{} {name}", if an { "an" } else { "a" })
    }

    /// The class the model must be (the search's `isA`).
    fn class(self) -> Option<&'static str> {
        Some(match self {
            Kind::Texture => "Texture2D",
            Kind::StaticMesh => "StaticMesh",
            Kind::SkeletalMesh => "SkeletalMesh",
            Kind::Sound => "SoundNodeWave",
            Kind::Movie => "SwfMovie",
            Kind::MaterialInstance => "MaterialInterface",
            _ => return None,
        })
    }

    fn extensions(self) -> &'static [&'static str] {
        match self {
            Kind::Texture => &["png", "dds", "tga"],
            Kind::StaticMesh => &["glb", "gltf", "fbx", "obj"],
            Kind::SkeletalMesh => &["glb", "gltf", "fbx"],
            Kind::Sound => &["ogg", "wav"],
            Kind::Movie => &["gfx", "swf"],
            Kind::Map => &["upk"],
            _ => &[],
        }
    }

    /// The name's usual prefix in the game's packages.
    fn prefix(self) -> &'static str {
        match self {
            Kind::Texture => "t_",
            Kind::StaticMesh => "sm_",
            Kind::SkeletalMesh => "skl_",
            Kind::MaterialInstance => "mic_",
            _ => "",
        }
    }

    /// What the model step explains.
    fn model_hint(self) -> &'static str {
        if let Some(keeps) = self.keeps() {
            return keeps;
        }
        match self {
            Kind::Texture => "The new texture is made like this one: compression, LOD group, sRGB and mip settings. Pick one used the same way (an icon for an icon, a normal map for a normal map).",
            Kind::StaticMesh | Kind::SkeletalMesh => "The new mesh is made like this one: its materials, LOD settings and, for skeletal meshes, the skeleton your model must be rigged to.",
            Kind::Sound => "The new sound is made like this one: its group, volume and attenuation.",
            Kind::Movie => "The new movie is made like this one.",
            Kind::MaterialInstance => "The material it is based on: the instance draws like it until you change its textures. Pick the material a similar object uses.",
            Kind::Copy => "The object to copy. What it uses in its package (materials, textures) is copied along.",
            Kind::Ability | Kind::Card => "The ability, card or talent to copy: its modes, effects and classes come along. Pick the one closest to what you want.",
            Kind::Title => "Any title: the new one gets its own text and a place in the same list.",
            Kind::Avatar | Kind::LoadingFrame | Kind::LoadingScreen | Kind::DeathCard | Kind::Spray => "The new one is made like this one, with your name and picture. Its rarity and the list it shows in come along.",
            Kind::Item => "The item to copy (its skin row too).",
            Kind::Champion => "The champion to copy: the bot, an ability per slot, the class and weapon items and a default skin.",
            Kind::Skin => "The skin collection to copy: the container, every part (body, head, weapon, voice…) and its vendor entry.",
            _ => "",
        }
    }
}

/// A row a step offers: an object of a package or a row of the assembly.
#[derive(Clone, Debug)]
struct Choice {
    label: String,
    detail: String,
    /// Package objects: the package path and export index.
    path: Option<String>,
    index: Option<usize>,
    /// Assembly rows: the id.
    id: Option<u64>,
}

/// The picture a new one takes the place of (`mcts.picture`).
#[derive(Clone)]
enum Shape {
    Loading,
    /// The template has none.
    Missing,
    Known { width: u64, height: u64, image: Option<Arc<Image>> },
}

/// What game content was made, for the last page.
struct Made {
    /// The row to show.
    row: Option<(String, usize)>,
    message: String,
    /// The files written (a map's).
    files: Vec<String>,
    warnings: Vec<String>,
    /// What `mcts.check` found; `Err` when it could not run.
    check: Result<Vec<String>, String>,
}

/// A texture parameter of the parent material and the image chosen for it.
#[derive(Clone, Debug)]
struct Param {
    name: String,
    current: String,
    /// The current texture's package (a path in the game folder) and export: the model of a new one.
    model: Option<(String, usize)>,
    file: Option<String>,
}

pub struct Wizard {
    backend: Backend,
    studio: WeakEntity<Studio>,
    focus: FocusHandle,
    list_focus: FocusHandle,
    kind: Option<Kind>,
    /// Highlighted kind card on Step::Choose for keyboard navigation.
    chosen_kind: Kind,
    /// Kinds offered on the first step (all, or the package or content ones).
    offer: &'static [Kind],
    step: usize,
    file: Option<String>,
    query: Entity<InputState>,
    results: Vec<Choice>,
    note: Option<String>,
    seq: u64,
    model: Option<Choice>,
    bot: Option<Choice>,
    /// Champion pre-filled from the Champions view, preserved when stepping back.
    champion_hint: Option<String>,
    name: Entity<InputState>,
    desc: Entity<InputState>,
    /// The short description of an ability, card or item.
    short: Entity<InputState>,
    slot: Entity<InputState>,
    /// The slots an ability or card can go in: valid value id and name.
    slots: Vec<(i64, String)>,
    /// The champions that can give up their champion select button (bot,
    /// name), when all buttons are taken; `None` until known.
    hideable: Option<Vec<(u64, String)>>,
    /// The one picked to give it up.
    hide: Option<(u64, String)>,
    /// The id range new content takes its ids from, as typed.
    range_start: Entity<InputState>,
    range_end: Entity<InputState>,
    range_values: (String, String),
    /// Whether the advanced custom content ID range inputs are unfolded.
    show_id_range: bool,
    /// The next ids once the range is applied, or why it is refused.
    next_ids: Option<Result<String, String>>,
    /// A skin's parts, named after the skin (each can be renamed).
    parts: Vec<SkinPart>,
    /// The template collection: its item, champion and theme (the part names are rewritten from them).
    source: Option<(u64, String, String)>,
    packages: Vec<(String, String)>,
    package: Option<String>,
    groups: Vec<(usize, String)>,
    group: Option<usize>,
    params: Vec<Param>,
    busy: Option<String>,
    error: Option<String>,
    /// The objects of the open package, offered before any search: (path, index, name, class).
    nearby: Vec<(String, usize, String, String)>,
    /// Folder where a new `.upk` package is created (`mod-files/files` in a project, else `Documents`).
    pkg_dir: Entity<InputState>,
    pkg_dir_value: String,
    /// The first step's kinds before Cosmetic narrowed them.
    wider: Option<&'static [Kind]>,
    /// Your picture (PNG or DDS), and what the template's is like.
    picture: Option<String>,
    shape: Shape,
    /// Whether a new item goes in the list the game shows its kind from.
    listed: bool,
    /// What players pay for it.
    sale: Entity<SaleForm>,
    /// A map's game mode (`MODES`).
    mode: &'static str,
    /// Set once game content is made: the last page.
    made: Option<Made>,
    /// Script packages (name, path) and the one a new class goes in.
    scripts: Vec<(String, String)>,
    script_pkg: Option<String>,
    parent: Entity<InputState>,
    starter: Starter,
    /// The open project's `mod-files/scripts`, where a Lua script goes.
    mod_scripts: Option<std::path::PathBuf>,
    _subs: Vec<Subscription>,
}

fn default_package_dir(mod_scripts: Option<&std::path::Path>) -> String {
    if let Some(files) = mod_scripts.and_then(|s| s.parent()).map(|m| m.join("files")) {
        return files.to_string_lossy().to_string();
    }
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(|h| std::path::Path::new(&h).join("Documents"))
        .filter(|p| p.is_dir())
        .unwrap_or_else(std::env::temp_dir)
        .to_string_lossy()
        .to_string()
}

/// Where a new map's files go: the project's `maps`, or like a package.
fn default_map_dir(mod_scripts: Option<&std::path::Path>) -> String {
    match mod_scripts.and_then(|s| s.parent()?.parent()) {
        Some(project) => project.join("maps").to_string_lossy().to_string(),
        None => default_package_dir(None),
    }
}

/// A part of the skin collection being copied.
struct SkinPart {
    item: i64,
    kind: String,
    /// Its name in the template.
    template: String,
    /// The name last suggested (a part still named so follows the skin's name).
    suggested: String,
    input: Entity<InputState>,
}

/// `text` with the champion's name taken out (the rule of `rename` in `mcts/skins.rs`).
fn theme_of(text: &str, champion: &str) -> String {
    if champion.is_empty() {
        return text.to_string();
    }
    text.split(champion).collect::<Vec<_>>().join(" ").split_whitespace().collect::<Vec<_>>().join(" ")
}

fn swap_text(text: &str, from: &str, to: &str) -> Option<String> {
    if from.is_empty() || !text.contains(from) {
        return None;
    }
    Some(text.split(from).collect::<Vec<_>>().join(to).split_whitespace().collect::<Vec<_>>().join(" "))
}

/// A part's name for a skin called `name` on `new_champion`, from its name in the template collection.
fn rename_part(text: &str, name: &str, old_champion: &str, new_champion: &str, old_theme: &str) -> String {
    let new_theme = theme_of(name.trim(), new_champion);
    let mut out = text.to_string();
    let mut changed = old_theme == new_theme;
    if old_theme != new_theme {
        if let Some(a) = swap_text(&out, old_theme, &new_theme) {
            out = a;
            changed = true;
        }
    }
    if !old_champion.is_empty() && old_champion != new_champion {
        if let Some(b) = swap_text(&out, old_champion, new_champion) {
            out = b;
            changed = true;
        }
    }
    if changed {
        out
    } else {
        format!("{new_theme} {text}").trim().to_string()
    }
}

/// The open package, its selection's group and its objects, as the wizard starts from them.
pub struct Start {
    /// The user's id range for new content (the settings').
    pub id_range: Option<(i64, i64)>,
    /// Start at the details of this kind with this template: (kind, its id, its name).
    pub preset: Option<(Kind, u64, String)>,
    pub package: Option<String>,
    pub group: Option<usize>,
    pub nearby: Vec<(String, usize, String, String)>,
    pub packages: Vec<(String, String)>,
    pub dir: String,
    pub scripts: Vec<(String, String)>,
    pub mod_scripts: Option<std::path::PathBuf>,
}

impl Wizard {
    pub fn new(backend: Backend, studio: WeakEntity<Studio>, start: Start, kind: Option<Kind>, content: Option<bool>, window: &mut Window, cx: &mut Context<Self>) -> Wizard {
        let input = |ph: &str, window: &mut Window, cx: &mut Context<Self>| {
            let ph = ph.to_string();
            cx.new(|cx| InputState::new(window, cx).placeholder(ph))
        };
        let query = input("Search by name", window, cx);
        let name = input("Name", window, cx);
        let desc = input("Description shown in game (optional)", window, cx);
        let short = input("One line under the name (optional)", window, cx);
        let slot = input("Slot: a valid value id (optional: the template's)", window, cx);
        let range_start = input("start", window, cx);
        let range_end = input("end", window, cx);
        let range_values = match start.id_range {
            Some((a, b)) => {
                let (sa, sb) = (a.to_string(), b.to_string());
                range_start.update(cx, |s, cx| s.set_value(sa.clone(), window, cx));
                range_end.update(cx, |s, cx| s.set_value(sb.clone(), window, cx));
                (sa, sb)
            }
            None => (String::new(), String::new()),
        };
        let parent = input("Object", window, cx);
        let pkg_dir_value = default_package_dir(start.mod_scripts.as_deref());
        let pkg_dir = input("Folder for the package", window, cx);
        pkg_dir.update(cx, |s, cx| s.set_value(pkg_dir_value.clone(), window, cx));
        let _ = &start.dir;
        let mut subs = vec![
            cx.subscribe(&query, |this: &mut Wizard, _, e: &InputEvent, cx| {
                if matches!(e, InputEvent::Change) {
                    this.search(cx);
                }
            }),
            cx.subscribe(&pkg_dir, |this: &mut Wizard, _, e: &InputEvent, cx| {
                if matches!(e, InputEvent::Change) {
                    this.pkg_dir_value = this.pkg_dir.read(cx).value().trim().to_string();
                    this.error = None;
                    cx.notify();
                }
            }),
            // The parts of a skin are named after it as it is typed.
            cx.subscribe_in(&name, window, |this: &mut Wizard, _, e: &InputEvent, window, cx| {
                if matches!(e, InputEvent::Change) {
                    this.rename_parts(window, cx);
                }
            }),
        ];
        for field in [&range_start, &range_end] {
            subs.push(cx.subscribe(field, |this: &mut Wizard, _, e: &InputEvent, cx| {
                if matches!(e, InputEvent::Change) {
                    this.range_values = (
                        this.range_start.read(cx).value().trim().to_string(),
                        this.range_end.read(cx).value().trim().to_string(),
                    );
                }
                if matches!(e, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    this.range_values = (
                        this.range_start.read(cx).value().trim().to_string(),
                        this.range_end.read(cx).value().trim().to_string(),
                    );
                    this.apply_range(cx);
                }
            }));
        }
        let offer = match content {
            Some(true) => Kind::CONTENT,
            Some(false) => Kind::PACKAGE,
            None => &[],
        };
        let sale = cx.new(|cx| SaleForm::new(window, cx));
        subs.push(cx.observe(&sale, |_, _, cx| cx.notify()));
        let chosen_kind = if offer == Kind::PACKAGE { Kind::Texture } else { Kind::Skin };
        let mut w = Wizard {
            backend,
            studio,
            focus: cx.focus_handle(),
            list_focus: cx.focus_handle(),
            kind: None,
            chosen_kind,
            offer,
            step: 0,
            file: None,
            query,
            results: Vec::new(),
            note: None,
            seq: 0,
            model: None,
            bot: None,
            champion_hint: None,
            name,
            desc,
            short,
            slot,
            slots: Vec::new(),
            hideable: None,
            hide: None,
            range_start,
            range_end,
            range_values,
            show_id_range: false,
            next_ids: None,
            parts: Vec::new(),
            source: None,
            packages: start.packages,
            package: start.package.clone(),
            groups: Vec::new(),
            group: start.group,
            params: Vec::new(),
            busy: None,
            error: None,
            nearby: start.nearby,
            pkg_dir,
            pkg_dir_value,
            wider: None,
            picture: None,
            shape: Shape::Loading,
            listed: true,
            sale,
            mode: "siege",
            made: None,
            script_pkg: start.scripts.iter().find(|(n, _)| n.eq_ignore_ascii_case("TgGame")).or(start.scripts.first()).map(|(_, p)| p.clone()),
            scripts: start.scripts,
            parent,
            starter: Starter::Event,
            mod_scripts: start.mod_scripts,
            _subs: subs,
        };
        if let Some(p) = start.package {
            w.load_groups(p, start.group, cx);
        }
        if let Some((k, id, label)) = start.preset {
            // A template already chosen (a skin collection to copy): straight to its details.
            w.chosen_kind = k;
            w.kind = Some(k);
            w.model = Some(Choice { label, detail: String::new(), path: None, index: None, id: Some(id) });
            w.step = k.steps().iter().position(|s| *s == Step::Details).unwrap_or(1);
            w.enter(window, cx);
        } else if let Some(k) = kind {
            w.choose(k, window, cx);
        }
        w
    }

    /// Pre-select a champion (e.g. from the Champions page's "New skin…" button) and jump straight to picking the template.
    pub(super) fn set_champion(&mut self, bot_id: u64, bot_name: String, window: &mut Window, cx: &mut Context<Self>) {
        self.bot = Some(Choice { label: bot_name.clone(), detail: String::new(), path: None, index: None, id: Some(bot_id) });
        self.champion_hint = Some(bot_name);
        if self.current() == Step::Champion {
            self.step += 1;
            self.enter(window, cx);
        } else {
            cx.notify();
        }
    }

    /// Apply the id range as typed (kept in the settings), then read the next ids it gives.
    fn apply_range(&mut self, cx: &mut Context<Self>) {
        let (a, b) = self.range_values.clone();
        let range = if a.is_empty() && b.is_empty() {
            None
        } else {
            match (a.parse::<i64>(), b.parse::<i64>()) {
                (Ok(a), Ok(b)) if a >= 0 && b > a => Some((a, b)),
                _ => {
                    self.next_ids = Some(Err("start and end must be whole numbers with start < end".into()));
                    self.show_id_range = true;
                    cx.notify();
                    return;
                }
            }
        };
        let studio = self.studio.clone();
        cx.defer(move |cx| {
            let _ = studio.update(cx, |s, _| s.set_id_range(range));
        });
        let backend = self.backend.clone();
        cx.spawn(async move |this, cx| {
            let _ = backend.call("mcts.open", json!({})).await;
            let params = match range {
                Some((a, b)) => json!({ "start": a, "end": b }),
                None => json!({}),
            };
            let r = match backend.call("mcts.idRange", params).await {
                Ok(_) => backend.call("mcts.nextIds", json!({})).await,
                Err(e) => Err(e),
            };
            let _ = this.update(cx, |this, cx| {
                if r.is_err() {
                    this.show_id_range = true;
                }
                this.next_ids = Some(
                    r.map(|r| format!("next: item {}, bot {}, msg {}", r.json["item"], r.json["bot"], r.json["msg"]))
                        .map_err(|e| crate::studio::ui::explain_error(&e)),
                );
                cx.notify();
            });
        })
        .detach();
    }

    /// The slots a device can go in (the valid values named ES…, Card or Talent).
    fn load_slots(&mut self, cx: &mut Context<Self>) {
        if !self.slots.is_empty() {
            return;
        }
        let backend = self.backend.clone();
        cx.spawn(async move |this, cx| {
            let _ = backend.call("mcts.open", json!({})).await;
            let Ok(r) = backend.call("mcts.validValues", json!({})).await else { return };
            let _ = this.update(cx, |this, cx| {
                let is_slot = |t: &str| {
                    let es = t.strip_prefix("ES").is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()));
                    let l = t.to_ascii_lowercase();
                    es || l.contains("card") || l.contains("talent")
                };
                let mut slots: Vec<(i64, String)> = r.json.as_object().into_iter().flatten().filter_map(|(id, v)| Some((id.parse().ok()?, v["text"].as_str()?.to_string()))).filter(|(_, t)| is_slot(t)).collect();
                // ES2 before ES10.
                let key = |t: &str| (t.trim_end_matches(|c: char| !c.is_ascii_digit() && c != 'S' && c != 'E').to_string(), t.to_string());
                let num = |t: &str| t.strip_prefix("ES").and_then(|r| r.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse::<u32>().ok()).unwrap_or(u32::MAX);
                slots.sort_by(|a, b| num(&a.1).cmp(&num(&b.1)).then_with(|| key(&a.1).cmp(&key(&b.1))));
                this.slots = slots;
                cx.notify();
            });
        })
        .detach();
    }

    /// The currencies a price can be in.
    fn load_currencies(&mut self, cx: &mut Context<Self>) {
        if self.sale.read(cx).has_all_currencies() {
            return;
        }
        let backend = self.backend.clone();
        cx.spawn(async move |this, cx| {
            let _ = backend.call("mcts.open", json!({})).await;
            let r = backend.call("mcts.currencies", json!({})).await;
            let _ = this.update(cx, |this, cx| match r {
                Ok(r) => this.sale.update(cx, |s, cx| s.set_currencies(&r.json, cx)),
                Err(e) => {
                    this.error = Some(e);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Whether what is made goes in a shop, so that it has a price.
    fn in_shop(&self) -> bool {
        self.kind.is_some_and(|k| k.sold() && (self.listed || !k.cosmetic()))
    }

    /// Who is in champion select, when a new champion needs one of its buttons.
    fn load_hideable(&mut self, cx: &mut Context<Self>) {
        let backend = self.backend.clone();
        cx.spawn(async move |this, cx| {
            let _ = backend.call("mcts.open", json!({})).await;
            let r = backend.call("mcts.vendor", json!({})).await;
            let _ = this.update(cx, |this, cx| {
                match r {
                    Ok(r) => {
                        let v = &r.json;
                        let full = v["active"].as_u64() >= v["buttons"].as_u64();
                        let mut list: Vec<(u64, String)> = v["listed"].as_array().into_iter().flatten().filter(|e| full && e["active"] == true).filter_map(|e| Some((e["bot"].as_u64()?, e["name"].as_str()?.to_string()))).collect();
                        list.sort_by_key(|(_, n)| n.to_lowercase());
                        this.hide = this.hide.take().filter(|h| list.contains(h));
                        this.hideable = Some(list);
                    }
                    Err(e) => this.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The parts of the skin collection being copied, each with a name to give it.
    fn load_parts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.model.as_ref().and_then(|m| m.id) else { return };
        if self.source.as_ref().is_some_and(|s| s.0 == item) {
            return;
        }
        self.parts.clear();
        self.source = None;
        let backend = self.backend.clone();
        cx.spawn_in(window, async move |this, cx| {
            let _ = backend.call("mcts.open", json!({})).await;
            let Ok(r) = backend.call("mcts.collection", json!({ "item": item })).await else { return };
            let _ = this.update_in(cx, |this, window, cx| {
                if this.model.as_ref().and_then(|m| m.id) != Some(item) {
                    return;
                }
                let j = &r.json;
                this.source = Some((item, j["champion"].as_str().unwrap_or_default().to_string(), j["theme"].as_str().unwrap_or_default().to_string()));
                this.parts = j["parts"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|p| {
                        let template = p["name"].as_str().unwrap_or_default().to_string();
                        Some(SkinPart { item: p["item"].as_i64()?, kind: p["kind"].as_str().unwrap_or_default().to_string(), template, suggested: String::new(), input: cx.new(|cx| InputState::new(window, cx)) })
                    })
                    .collect();
                this.rename_parts(window, cx);
            });
        })
        .detach();
    }

    /// Name the parts after the skin: those the user has not renamed follow.
    fn rename_parts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((_, old_champion, old_theme)) = self.source.clone() else { return };
        let name = self.name.read(cx).value().to_string();
        let new_champion = self.bot.as_ref().map(|b| b.label.clone()).unwrap_or_else(|| old_champion.clone());
        for p in &mut self.parts {
            let next = rename_part(&p.template, &name, &old_champion, &new_champion, &old_theme);
            let untouched = p.suggested.is_empty() || p.input.read(cx).value().as_ref() == p.suggested.as_str();
            if untouched {
                p.input.update(cx, |s, cx| s.set_value(next.clone(), window, cx));
            }
            p.suggested = next;
        }
        cx.notify();
    }

    fn steps(&self) -> &'static [Step] {
        self.kind.map(Kind::steps).unwrap_or(&[Step::Choose])
    }

    fn current(&self) -> Step {
        self.steps().get(self.step).copied().unwrap_or(Step::Choose)
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        let _ = self.studio.update(cx, |s, cx| {
            s.wizard = None;
            cx.notify();
        });
    }

    fn choose(&mut self, kind: Kind, window: &mut Window, cx: &mut Context<Self>) {
        if kind == Kind::Cosmetic {
            self.wider = Some(self.offer);
            self.offer = Kind::COSMETICS;
            self.chosen_kind = Kind::Title;
            self.enter(window, cx);
            return;
        }
        self.chosen_kind = kind;
        self.kind = Some(kind);
        self.model = None;
        self.bot = None;
        self.file = None;
        self.picture = None;
        self.shape = Shape::Loading;
        self.listed = true;
        self.sale.update(cx, |s, cx| s.set(&json!("usual"), window, cx));
        self.params.clear();
        self.error = None;
        if kind == Kind::Map {
            self.set_folder(default_map_dir(self.mod_scripts.as_deref()), window, cx);
        }
        self.step = 1;
        self.enter(window, cx);
    }

    fn set_folder(&mut self, folder: String, window: &mut Window, cx: &mut Context<Self>) {
        self.pkg_dir_value = folder.clone();
        self.pkg_dir.update(cx, |s, cx| s.set_value(folder, window, cx));
    }

    /// The last page's "Make another": the same kind from the start, with empty fields.
    fn another(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(kind) = self.kind else { return };
        self.made = None;
        for field in [&self.name, &self.desc, &self.short, &self.slot] {
            field.update(cx, |s, cx| s.set_value("", window, cx));
        }
        self.hide = None;
        self.choose(kind, window, cx);
    }

    /// The last page's "Show it".
    fn show_made(&mut self, cx: &mut Context<Self>) {
        let Some(made) = self.made.take() else { return };
        let studio = self.studio.clone();
        cx.defer(move |cx| {
            let _ = studio.update(cx, |s, cx| s.wizard_done(Outcome::Content(made.row), cx));
        });
    }

    /// The rows of cards shown on Step::Choose, by section.
    fn choose_sections(&self) -> Vec<(&'static str, &'static [Kind])> {
        choose_sections_for(self.offer)
    }

    fn step_choose_kind(&mut self, key: &str, cx: &mut Context<Self>) {
        let sections = self.choose_sections();
        let rows: Vec<Vec<Kind>> = sections.iter().flat_map(|(_, kinds)| kinds.chunks(COLS).map(|c| c.to_vec())).collect();
        let flat: Vec<Kind> = rows.iter().flatten().copied().collect();
        if flat.is_empty() {
            return;
        }
        match key {
            "home" => self.chosen_kind = flat[0],
            "end" => self.chosen_kind = *flat.last().unwrap(),
            "left" => {
                let at = flat.iter().position(|&k| k == self.chosen_kind).unwrap_or(0);
                self.chosen_kind = flat[at.saturating_sub(1)];
            }
            "right" => {
                let at = flat.iter().position(|&k| k == self.chosen_kind).unwrap_or(0);
                self.chosen_kind = flat[(at + 1).min(flat.len() - 1)];
            }
            "up" | "down" => {
                let (r, c) = rows
                    .iter()
                    .enumerate()
                    .find_map(|(r, row)| row.iter().position(|&k| k == self.chosen_kind).map(|c| (r, c)))
                    .unwrap_or((0, 0));
                let next_r = if key == "up" { r.saturating_sub(1) } else { (r + 1).min(rows.len() - 1) };
                let row = &rows[next_r];
                self.chosen_kind = row[c.min(row.len() - 1)];
            }
            _ => return,
        }
        cx.notify();
    }

    fn step_choice(&mut self, dir: isize, cx: &mut Context<Self>) {
        if self.results.is_empty() {
            return;
        }
        let step = self.current();
        if !matches!(step, Step::Champion | Step::Model) {
            return;
        }
        let cur = if step == Step::Champion { self.bot.as_ref() } else { self.model.as_ref() };
        let at = cur.and_then(|m| self.results.iter().position(|c| c.label == m.label && c.path == m.path && c.index == m.index && c.id == m.id));
        let last = self.results.len() - 1;
        let next = match (dir, at) {
            (isize::MIN, _) => 0,
            (isize::MAX, _) => last,
            (d, Some(i)) => (i as isize + d).clamp(0, last as isize) as usize,
            (_, None) => 0,
        };
        let picked = self.results[next].clone();
        if step == Step::Champion {
            self.bot = Some(picked);
            self.model = None;
        } else {
            if self.model.as_ref().map(|m| (&m.path, m.index, m.id)) != Some((&picked.path, picked.index, picked.id)) {
                self.params.clear();
            }
            self.model = Some(picked);
        }
        cx.notify();
    }

    /// What a step does when it is shown: clear the search, fill in names.
    fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.error = None;
        match self.current() {
            Step::Choose => {
                self.focus.focus(window, cx);
            }
            Step::Champion => {
                let initial = self.champion_hint.clone().unwrap_or_default();
                self.query.update(cx, |s, cx| s.set_value(initial.clone(), window, cx));
                self.query.update(cx, |s, cx| s.focus(window, cx));
                self.search_query(initial, cx);
            }
            Step::Model => {
                self.query.update(cx, |s, cx| s.set_value("", window, cx));
                self.query.update(cx, |s, cx| s.focus(window, cx));
                self.search_query(String::new(), cx);
            }
            Step::Place | Step::Details => {
                if self.kind == Some(Kind::UnrealClass) {
                    self.query.update(cx, |s, cx| s.set_value("", window, cx));
                }
                if self.name.read(cx).value().trim().is_empty() {
                    let suggested = self.suggest_name();
                    self.name.update(cx, |s, cx| s.set_value(suggested, window, cx));
                }
                self.name.update(cx, |s, cx| s.focus(window, cx));
                // Game content: the ids it will take, the slots it can go in, a skin's parts.
                if let Some(kind) = self.kind.filter(|k| k.content()) {
                    self.apply_range(cx);
                    if matches!(kind, Kind::Ability | Kind::Card) {
                        self.load_slots(cx);
                    }
                    if kind == Kind::Skin {
                        self.load_parts(window, cx);
                    }
                    if kind == Kind::Champion {
                        self.load_hideable(cx);
                    }
                    if kind.sold() {
                        self.load_currencies(cx);
                    }
                }
            }
            Step::Textures => self.load_params(cx),
            Step::Picture => self.load_shape(cx),
            _ => {}
        }
        cx.notify();
    }

    /// What the picture to replace is like.
    fn load_shape(&mut self, cx: &mut Context<Self>) {
        self.seq += 1;
        let seq = self.seq;
        self.shape = Shape::Loading;
        let params = match self.model.as_ref().and_then(|m| m.id) {
            Some(id) => json!({ "template": id }),
            None => json!({ "map": true }),
        };
        let backend = self.backend.clone();
        cx.spawn(async move |this, cx| {
            let _ = backend.call("mcts.open", json!({})).await;
            let r = backend.call("mcts.picture", params).await;
            let mut error = None;
            let shape = match r {
                Ok(r) => match (r.json["width"].as_u64(), r.json["height"].as_u64()) {
                    (Some(width), Some(height)) => {
                        let shown = backend.call("texture.preview", json!({ "path": r.json["path"], "index": r.json["index"], "maxSize": 512 })).await.ok();
                        let image = shown.and_then(|p| p.bin(&p.json["png"]).map(|b| Arc::new(Image::from_bytes(ImageFormat::Png, b.to_vec()))));
                        Shape::Known { width, height, image }
                    }
                    _ => Shape::Missing,
                },
                Err(e) => {
                    error = Some(e);
                    Shape::Missing
                }
            };
            let _ = this.update(cx, |this, cx| {
                if this.seq == seq {
                    this.shape = shape;
                    this.error = error;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn suggest_name(&self) -> String {
        let Some(kind) = self.kind else { return String::new() };
        let clean = |s: &str| s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect::<String>();
        match kind {
            Kind::Texture | Kind::StaticMesh | Kind::SkeletalMesh | Kind::Sound | Kind::Movie => {
                let stem = self.file.as_deref().and_then(|f| std::path::Path::new(f).file_stem().map(|s| s.to_string_lossy().to_string())).unwrap_or_default();
                let stem = clean(&stem);
                let p = kind.prefix();
                if p.is_empty() || stem.to_ascii_lowercase().starts_with(p) { stem } else { format!("{p}{stem}") }
            }
            Kind::MaterialInstance => {
                let base = self.model.as_ref().map(|m| m.label.rsplit('.').next().unwrap_or("").to_string()).unwrap_or_default();
                let base = base.trim_start_matches("mat_").trim_start_matches("mic_").trim_start_matches("mi_").to_string();
                format!("mic_{}_custom", clean(&base))
            }
            Kind::Copy => self.model.as_ref().map(|m| format!("{}_copy", m.label.rsplit('.').next().unwrap_or(""))).unwrap_or_default(),
            Kind::Skin => self.bot.as_ref().map(|b| format!("Custom {}", b.label)).unwrap_or_else(|| "Custom skin".into()),
            Kind::Map => self.file.as_deref().map(|f| map_core(&stem(f))).unwrap_or_default(),
            Kind::Package => "MyMod_Assets".into(),
            Kind::LuaScript => "main".into(),
            Kind::UnrealClass => "MyModClass".into(),
            _ => String::new(),
        }
    }

    // ----- searching -----------------------------------------------------------------

    fn search(&mut self, cx: &mut Context<Self>) {
        let q = self.query.read(cx).value().trim().to_string();
        self.search_query(q, cx);
    }

    fn search_query(&mut self, q: String, cx: &mut Context<Self>) {
        let Some(kind) = self.kind else { return };
        self.seq += 1;
        let seq = self.seq;
        self.note = None;
        let step = self.current();
        if !matches!(step, Step::Model | Step::Champion) {
            // The Place step filters its package list with the same field.
            cx.notify();
            return;
        }
        // Game content: the assembly's rows by name.
        if kind.content() || step == Step::Champion {
            let (what, bot) = match (step, kind) {
                (Step::Champion, _) | (_, Kind::Champion) => ("bot", None),
                (_, Kind::Skin) => ("collection", self.bot.as_ref().and_then(|b| b.id)),
                (_, k) if k.cosmetic() => ("item", None),
                _ => ("device", self.bot.as_ref().and_then(|b| b.id)),
            };
            let backend = self.backend.clone();
            self.note = Some("Reading the game's content…".into());
            cx.spawn(async move |this, cx| {
                let _ = backend.call("mcts.open", json!({})).await;
                let r = backend.call("mcts.choices", json!({ "kind": what, "bot": bot, "itemType": kind.item_type(), "query": q, "limit": 300 })).await;
                let _ = this.update(cx, |this, cx| {
                    if this.seq != seq {
                        return;
                    }
                    match r {
                        Ok(r) => {
                            this.results = r.json.as_array().into_iter().flatten().map(|c| Choice { label: c["name"].as_str().filter(|n| !n.is_empty()).map(str::to_string).unwrap_or_else(|| format!("#{}", c["id"])), detail: choice_detail(what, c), path: None, index: None, id: c["id"].as_u64() }).collect();
                            this.note = this.results.is_empty().then(|| "Nothing matches".to_string());
                        }
                        Err(e) => this.note = Some(super::ui::explain_error(&e)),
                    }
                    cx.notify();
                });
            })
            .detach();
            return;
        }
        let is_a = kind.class();
        if q.chars().count() < 2 {
            // Before a search: objects of the right kind in the open package.
            self.results = self
                .nearby
                .iter()
                .filter(|(_, _, _, c)| is_a.is_none_or(|k| class_fits(c, k)))
                .take(100)
                .map(|(p, i, n, c)| Choice { label: n.clone(), detail: format!("{c} · {}", file_name(p)), path: Some(p.clone()), index: Some(*i), id: None })
                .collect();
            self.note = Some(if self.results.is_empty() { "Type two letters or more to search every package".into() } else { "From the open package; type to search every package".into() });
            cx.notify();
            return;
        }
        let call = self.backend.call("workspace.search", json!({ "query": q, "limit": 150, "isA": is_a }));
        self.note = Some("Searching…".into());
        cx.spawn(async move |this, cx| {
            let r = call.await;
            let _ = this.update(cx, |this, cx| {
                if this.seq != seq {
                    return;
                }
                match r {
                    Ok(r) => {
                        this.results = r.json["results"].as_array().into_iter().flatten().map(|h| Choice { label: h["object"].as_str().unwrap_or("").to_string(), detail: format!("{} · {}", h["class"].as_str().unwrap_or(""), h["package"].as_str().unwrap_or("")), path: h["path"].as_str().map(str::to_string), index: h["index"].as_u64().map(|i| i as usize), id: None }).collect();
                        this.note = if this.results.is_empty() { Some("Nothing matches".into()) } else if r.json["truncated"].as_bool() == Some(true) { Some("The first matches: type more to narrow it down".into()) } else { None };
                    }
                    Err(e) => this.note = Some(super::ui::explain_error(&e)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn load_groups(&mut self, package: String, keep: Option<usize>, cx: &mut Context<Self>) {
        let call = self.backend.call("package.open", json!({ "path": package }));
        cx.spawn(async move |this, cx| {
            let Ok(r) = call.await else { return };
            let t = crate::model::Tables::from_json(&package, &r.json);
            let _ = this.update(cx, |this, cx| {
                if this.package.as_deref() != Some(package.as_str()) {
                    return;
                }
                let mut groups: Vec<(usize, String)> = (0..t.exports.len()).filter(|&i| t.exports[i].class.eq_ignore_ascii_case("package")).map(|i| (i, t.object_path(i).split_once('.').map(|(_, r)| r.to_string()).unwrap_or_default())).collect();
                groups.sort_by_key(|g| g.1.to_ascii_lowercase());
                this.group = keep.filter(|k| groups.iter().any(|g| g.0 == *k));
                this.groups = groups;
                cx.notify();
            });
        })
        .detach();
    }

    /// The parent material's texture parameters.
    fn load_params(&mut self, cx: &mut Context<Self>) {
        let Some((path, index)) = self.model.as_ref().and_then(|m| Some((m.path.clone()?, m.index?))) else { return };
        if !self.params.is_empty() {
            return;
        }
        let call = self.backend.call("material.preview", json!({ "path": path, "index": index }));
        let packages = self.packages.clone();
        self.note = Some("Reading the material…".into());
        cx.spawn(async move |this, cx| {
            let r = call.await;
            let _ = this.update(cx, |this, cx| {
                this.note = None;
                match r {
                    Ok(r) => {
                        this.params = r.json["textures"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(|t| {
                                let name = t["parameter"].as_str()?.to_string();
                                let package = t["package"].as_str().unwrap_or("");
                                let model = packages.iter().find(|(n, _)| n.eq_ignore_ascii_case(package)).map(|(_, p)| p.clone()).zip(t["export"].as_u64().map(|e| e as usize));
                                Some(Param { name, current: t["name"].as_str().unwrap_or("").to_string(), model, file: None })
                            })
                            .collect();
                        if this.params.is_empty() {
                            this.note = Some("This material has no texture parameters: the instance can change its scalars and colours later.".into());
                        }
                    }
                    Err(e) => this.note = Some(super::ui::explain_error(&e)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ----- moving between steps ------------------------------------------------------

    /// Why Next cannot go on yet.
    fn blocker(&self, cx: &App) -> Option<String> {
        let kind = self.kind?;
        let name = self.name.read(cx).value().trim().to_string();
        match self.current() {
            Step::Choose => None,
            Step::File => match &self.file {
                None => Some("Choose a file".into()),
                Some(f) => {
                    let ext = f.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
                    (!kind.extensions().contains(&ext.as_str())).then(|| format!("{} is made from a {} file", capital(&kind.a_name()), kind.extensions().join(", ")))
                }
            },
            Step::Champion => self.bot.is_none().then(|| "Pick the champion".into()),
            Step::Model => self.model.is_none().then(|| "Pick one in the list".into()),
            Step::Textures => None,
            Step::Place => {
                if name.is_empty() {
                    Some("Give it a name".into())
                } else if name.contains(['.', ' ']) {
                    Some("Object names have no dots or spaces".into())
                } else if kind != Kind::Package && self.package.is_none() {
                    Some("Pick the package it goes in".into())
                } else {
                    None
                }
            }
            Step::Details => {
                let ident = |s: &str| s.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
                let parent = self.parent.read(cx).value().trim().to_string();
                if name.is_empty() {
                    Some("Give it a name".into())
                } else if kind == Kind::LuaScript && !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
                    Some("A script name is letters, digits, _ and - (it becomes <name>.lua)".into())
                } else if kind == Kind::UnrealClass && !ident(&name) {
                    Some("A class name starts with a letter and has only letters, digits and _".into())
                } else if kind == Kind::UnrealClass && !parent.is_empty() && !parent.split('.').all(ident) {
                    Some("The parent is a class name (or Package.Class)".into())
                } else if kind == Kind::UnrealClass && self.script_pkg.is_none() {
                    Some("Pick the script package it goes in".into())
                } else if kind == Kind::Package && (name.contains(['.', ' ', '/', '\\']) || self.packages.iter().any(|(n, _)| n.eq_ignore_ascii_case(&name))) {
                    Some("A package name has no dots, spaces or slashes, and no other package has it".into())
                } else if kind == Kind::Package && self.pkg_dir_value.trim().is_empty() {
                    Some("Choose a folder for the package".into())
                } else if kind == Kind::Map && self.pkg_dir_value.trim().is_empty() {
                    Some("Choose a folder for the map".into())
                } else if kind == Kind::Map {
                    self.map_name(&name).err()
                } else if kind == Kind::Champion && self.hideable.is_none() {
                    Some("Reading champion select…".into())
                } else if kind == Kind::Champion && self.hide.is_none() && self.hideable.as_ref().is_some_and(|l| !l.is_empty()) {
                    Some("Pick the champion to hide".into())
                } else if self.in_shop() {
                    self.sale.read(cx).sale(cx).err()
                } else {
                    None
                }
            }
            Step::Picture => {
                let Some(file) = &self.picture else { return None };
                let ext = file.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
                if matches!(self.shape, Shape::Missing) {
                    Some("There is no picture to replace: take yours off, or go back and pick another template".into())
                } else if !PICTURES.contains(&ext.as_str()) {
                    Some("The picture is a PNG or DDS file".into())
                } else {
                    (!std::path::Path::new(file).is_file()).then(|| format!("{} is not there", file_name(file)))
                }
            }
            Step::Review => None,
        }
    }

    /// The map's file name (without `.upk`) in its mode.
    fn map_name(&self, name: &str) -> Result<String, String> {
        let source = self.file.as_deref().map(stem).unwrap_or_default();
        map_file(name, self.mode, &source).map_err(|e| {
            let e = e.to_string();
            e.strip_prefix("bad format: ").map(str::to_string).unwrap_or(e)
        })
    }

    fn next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.made.is_some() {
            self.show_made(cx);
            return;
        }
        if self.busy.is_some() {
            return;
        }
        if self.current() == Step::Choose {
            self.choose(self.chosen_kind, window, cx);
            return;
        }
        if let Some(why) = self.blocker(cx) {
            self.error = Some(why);
            cx.notify();
            return;
        }
        if self.current() == Step::Review {
            self.create(cx);
            return;
        }
        self.step += 1;
        self.enter(window, cx);
    }

    fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.step == 0 {
            if let Some(offer) = self.wider.take() {
                self.offer = offer;
                self.chosen_kind = Kind::Cosmetic;
                self.enter(window, cx);
            }
            return;
        }
        self.step -= 1;
        if self.step == 0 {
            if let Some(k) = self.kind.take() {
                self.chosen_kind = k;
            }
        }
        self.enter(window, cx);
    }

    fn pick_file(&mut self, cx: &mut Context<Self>) {
        let kind = self.kind;
        let files = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some(kind.map(|k| format!("{} file", k.title())).unwrap_or_default().into()) });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(mut p))) = files.await else { return };
            if let Some(f) = p.pop() {
                let _ = this.update(cx, |this, cx| this.set_file(f.to_string_lossy().to_string(), cx));
            }
        })
        .detach();
    }

    fn pick_picture(&mut self, cx: &mut Context<Self>) {
        let files = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Picture (PNG or DDS)".into()) });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(mut p))) = files.await else { return };
            if let Some(f) = p.pop() {
                let _ = this.update(cx, |this, cx| this.set_picture(Some(f.to_string_lossy().to_string()), cx));
            }
        })
        .detach();
    }

    fn set_picture(&mut self, file: Option<String>, cx: &mut Context<Self>) {
        self.picture = file;
        self.error = None;
        cx.notify();
    }

    fn set_file(&mut self, file: String, cx: &mut Context<Self>) {
        if self.kind == Some(Kind::Map) {
            // A name like the game's says its mode.
            let mode = mode_of(&stem(&file));
            self.mode = MODES.iter().find(|m| m.0 == mode).map_or("siege", |m| m.0);
        }
        self.file = Some(file);
        self.error = None;
        cx.notify();
    }

    // ----- making it ---------------------------------------------------------------------

    fn create(&mut self, cx: &mut Context<Self>) {
        let Some(kind) = self.kind else { return };
        let name = self.name.read(cx).value().trim().to_string();
        let outer = self.group.map(J::from).unwrap_or_else(|| J::from("top"));
        let package = self.package.clone().unwrap_or_default();
        let model = self.model.clone();
        let backend = self.backend.clone();
        self.busy = Some(format!("Making the {}…", kind.title().to_lowercase()));
        self.error = None;
        cx.notify();
        let params: Vec<Param> = self.params.iter().filter(|p| p.file.is_some()).cloned().collect();
        let desc = self.desc.read(cx).value().trim().to_string();
        let slot = self.slot.read(cx).value().trim().parse::<u64>().ok();
        let short = self.short.read(cx).value().trim().to_string();
        // The names typed for a skin's parts, by the template part's item.
        let part_names: serde_json::Map<String, serde_json::Value> = self.parts.iter().map(|p| (p.item.to_string(), json!(p.input.read(cx).value().trim()))).collect();
        let bot = self.bot.as_ref().and_then(|b| b.id);
        let hide = self.hide.as_ref().map(|h| h.0);
        let file = self.file.clone();
        let (picture, listed, mode) = (self.picture.clone(), self.listed, self.mode);
        let sale = self.in_shop().then(|| self.sale.read(cx).sale(cx)).and_then(Result::ok);
        let pkg_dir = self.pkg_dir_value.trim().to_string();
        let (script_pkg, starter, mod_scripts) = (self.script_pkg.clone(), self.starter, self.mod_scripts.clone());
        let parent = Some(self.parent.read(cx).value().trim().to_string()).filter(|p| !p.is_empty()).unwrap_or_else(|| "Object".into());
        // A Lua script outside a project: where it goes is asked first.
        let folder = (kind == Kind::LuaScript && mod_scripts.is_none()).then(|| cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Folder for the script".into()) }));
        cx.spawn(async move |this, cx| {
            // (package path, export index, message) of a package object, or the assembly row made.
            let result: Result<Finished, String> = async {
                let at = |m: &Option<Choice>| m.as_ref().and_then(|m| Some(json!({ "path": m.path.clone()?, "index": m.index? })));
                match kind {
                    Kind::Texture | Kind::StaticMesh | Kind::SkeletalMesh | Kind::Sound | Kind::Movie => {
                        let r = backend.call("object.add", json!({ "path": package, "file": file, "template": at(&model), "name": name, "outer": outer })).await?;
                        Ok(Finished::Shown(Outcome::Object(package.clone(), r.json["index"].as_u64().map(|i| i as usize), format!("Made {}: {}", r.json["path"].as_str().unwrap_or(""), r.json["message"].as_str().unwrap_or("")))))
                    }
                    Kind::MaterialInstance => {
                        let r = backend.call("material.newInstance", json!({ "path": package, "parent": at(&model), "name": name, "outer": outer, "unique": true })).await?;
                        let mi = r.json["index"].as_u64().unwrap_or(0) as usize;
                        let made = r.json["path"].as_str().unwrap_or("").to_string();
                        let mut done = Vec::new();
                        for p in &params {
                            let Some((mp, me)) = &p.model else { continue };
                            let tex = format!("{name}_{}", p.name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect::<String>());
                            let t = backend.call("object.add", json!({ "path": package, "file": p.file, "template": { "path": mp, "index": me }, "name": tex, "outer": outer })).await.map_err(|e| format!("{}: {e}", p.name))?;
                            let ti = t.json["index"].as_u64().unwrap_or(0);
                            backend.call("material.setTexture", json!({ "path": package, "index": mi, "name": p.name, "texture": { "path": package, "index": ti } })).await.map_err(|e| format!("{}: {e}", p.name))?;
                            done.push(p.name.clone());
                        }
                        let extra = if done.is_empty() { String::new() } else { format!(" with your {}", done.join(", ")) };
                        Ok(Finished::Shown(Outcome::Object(package.clone(), Some(mi), format!("Made {made}{extra}. Point a mesh slot at it to use it"))))
                    }
                    Kind::Copy => {
                        let m = model.clone().ok_or("no object")?;
                        let r = backend.call("object.copy", json!({ "src": m.path, "index": m.index, "dst": package, "outer": outer, "deep": true })).await?;
                        let index = r.json["index"].as_u64();
                        let mut made = r.json["path"].as_str().unwrap_or("").to_string();
                        // The copy keeps the original's name unless another was given.
                        if let Some(i) = index.filter(|_| !made.rsplit('.').next().unwrap_or("").eq_ignore_ascii_case(&name)) {
                            if let Ok(rn) = backend.call("object.rename", json!({ "path": package, "index": i, "name": name })).await {
                                made = rn.json["path"].as_str().map(str::to_string).unwrap_or(made);
                            }
                        }
                        let mut msg = format!("Copied as {made}");
                        if let Some(w) = r.json["warnings"].as_array().and_then(|w| w.first()).and_then(|w| w.as_str()) {
                            msg.push_str(&format!(" ({w})"));
                        }
                        Ok(Finished::Shown(Outcome::Object(package.clone(), r.json["index"].as_u64().map(|i| i as usize), msg)))
                    }
                    Kind::Group => {
                        let o = if outer.is_string() { J::Null } else { outer.clone() };
                        let r = backend.call("object.addGroup", json!({ "path": package, "name": name, "outer": o })).await?;
                        Ok(Finished::Shown(Outcome::Object(package.clone(), r.json["index"].as_u64().map(|i| i as usize), format!("Made the group {}", r.json["path"].as_str().unwrap_or("")))))
                    }
                    Kind::Package => {
                        let path = std::path::Path::new(&pkg_dir).join(format!("{name}.upk")).to_string_lossy().to_string();
                        backend.call("package.create", json!({ "path": path })).await?;
                        Ok(Finished::Shown(Outcome::Package(path)))
                    }
                    Kind::LuaScript => {
                        let dir = match (mod_scripts, folder) {
                            (Some(d), _) => d,
                            (None, Some(f)) => match f.await {
                                Ok(Ok(Some(mut p))) => p.pop().ok_or("no folder chosen")?,
                                _ => return Err("no folder chosen".into()),
                            },
                            (None, None) => return Err("no folder".into()),
                        };
                        let file = dir.join(format!("{name}.lua"));
                        if file.exists() {
                            return Err(format!("{} already exists", file.display()));
                        }
                        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                        std::fs::write(&file, starter.body(&name)).map_err(|e| e.to_string())?;
                        Ok(Finished::Shown(Outcome::File(file.to_string_lossy().to_string())))
                    }
                    Kind::UnrealClass => {
                        let pkg = script_pkg.ok_or("no script package")?;
                        let source = format!("class {name} extends {parent};\n\n// Made with Tempest Studio: compiled into {}. Edit it in its Source tab, then Compile.\n\ndefaultproperties\n{{\n}}\n", file_name(&pkg));
                        let r = backend.call("script.compile", json!({ "path": pkg, "class": name, "source": source, "create": true })).await?;
                        let added = r.json["added"].as_u64().map(|i| i as usize);
                        Ok(Finished::Shown(Outcome::Script(pkg.clone(), added, format!("Made the class {name} in {}", file_name(&pkg)))))
                    }
                    _ => {
                        let what = match kind {
                            Kind::Ability => "device",
                            Kind::Card => "card",
                            Kind::Champion => "champion",
                            Kind::Skin => "skin",
                            Kind::Map => "map",
                            _ => "item",
                        };
                        let mut params = json!({ "kind": what, "name": name });
                        if kind == Kind::Map {
                            params["file"] = json!(file);
                            params["mode"] = json!(mode);
                            params["dir"] = json!(pkg_dir);
                        } else {
                            params["template"] = json!(model.as_ref().and_then(|m| m.id).ok_or("no template")?);
                            params["description"] = json!(desc);
                            params["bot"] = json!(bot);
                            params["slot"] = json!(slot);
                        }
                        if !short.is_empty() {
                            params["shortDescription"] = json!(short);
                        }
                        if kind.steps().contains(&Step::Picture) {
                            params["picture"] = json!(picture);
                        }
                        if kind.cosmetic() {
                            params["listed"] = json!(listed);
                        }
                        if let Some(sale) = sale {
                            params["sale"] = sale;
                        }
                        if kind == Kind::Champion {
                            params["hide"] = json!(hide);
                        }
                        if kind == Kind::Skin && !part_names.is_empty() {
                            params["names"] = serde_json::Value::Object(part_names);
                        }
                        let _ = backend.call("mcts.open", json!({})).await;
                        let r = backend.call("mcts.create", params).await?;
                        let j = &r.json;
                        let row = [&j["map"], &j["bot"], &j["device"], &j["item"], &j["subPath"]].into_iter().find(|p| p.is_array()).and_then(|p| p.as_array().and_then(|a| a.first()).and_then(|f| Some((f[0].as_str()?.to_string(), f[1].as_u64()? as usize))));
                        let ids = [("map", &j["mapId"]), ("champion", &j["botId"]), ("ability", &j["deviceId"]), ("item", &j["itemId"])];
                        let list = |v: &J| -> Vec<String> { v.as_array().into_iter().flatten().filter_map(|w| w.as_str().map(str::to_string)).collect() };
                        let named = ids.iter().filter_map(|(k, v)| v.as_i64().map(|v| format!("{k} {v}"))).collect::<Vec<_>>().join(", ");
                        // What it still lacks; a list left out on purpose is no news.
                        let check = match ids.iter().zip(["map", "bot", "device", "item"]).find_map(|((_, v), k)| Some((k, v.as_u64()?))) {
                            Some((k, id)) => {
                                let unlisted = kind.cosmetic() && !listed;
                                backend.call("mcts.check", json!({ k: id })).await.map(|r| r.json["problems"].as_array().into_iter().flatten().filter(|p| !(unlisted && p["code"] == "store")).filter_map(|p| p["message"].as_str().map(str::to_string)).collect())
                            }
                            None => Ok(Vec::new()),
                        };
                        let packages = list(&j["packages"]);
                        Ok(Finished::Content(packages, Made { row, message: format!("{} {name} is made ({named}).", capital(&kind.title().to_lowercase()).replace("Mvp", "MVP")), files: list(&j["files"]), warnings: list(&j["warnings"]), check }))
                    }
                }
            }
            .await;
            let _ = this.update(cx, |this, cx| {
                this.busy = None;
                match result {
                    Ok(Finished::Shown(outcome)) => {
                        let _ = this.studio.update(cx, |s, cx| s.wizard_done(outcome, cx));
                    }
                    Ok(Finished::Content(packages, made)) => {
                        let files = made.files.clone();
                        let _ = this.studio.update(cx, |s, cx| s.content_made(packages, files, cx));
                        this.made = Some(made);
                        cx.notify();
                    }
                    Err(e) => {
                        this.error = Some(e);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    /// Dev: `wizard <step>` of the test driver: `next`, `back`, `file <path>`, `query <text>`, `pick <row>`, `name <text>`, `hide <bot>`, `picture <path>` (nothing: none), `listed on|off`, `sale usual|never|<currency>=<price> …`, `mode <id>`, `folder <path>`; `next` on the last step makes it, `another` starts over from the last page.
    pub fn drive(&mut self, verb: &str, rest: &str, window: &mut Window, cx: &mut Context<Self>) {
        match verb {
            "next" => self.next(window, cx),
            "back" => self.back(window, cx),
            "file" => self.set_file(rest.trim().to_string(), cx),
            "query" => {
                let q = rest.trim().to_string();
                self.query.update(cx, |s, cx| s.set_value(q.clone(), window, cx));
                self.search_query(q, cx);
            }
            "pick" => {
                if let Some(c) = rest.trim().parse::<usize>().ok().and_then(|k| self.results.get(k).cloned()) {
                    if self.current() == Step::Champion {
                        self.bot = Some(c);
                    } else {
                        self.model = Some(c);
                        self.params.clear();
                    }
                }
            }
            "picture" => self.set_picture(Some(rest.trim().to_string()).filter(|f| !f.is_empty()), cx),
            "listed" => self.listed = rest.trim() != "off",
            "sale" => self.sale.update(cx, |s, cx| s.drive(rest, window, cx)),
            "mode" => self.mode = MODES.iter().find(|m| m.0 == rest.trim()).map_or(self.mode, |m| m.0),
            "folder" => self.set_folder(rest.trim().to_string(), window, cx),
            "another" => self.another(window, cx),
            "hide" => self.hide = rest.trim().parse::<u64>().ok().and_then(|bot| self.hideable.iter().flatten().find(|h| h.0 == bot).cloned()),
            "name" => {
                let n = rest.trim().to_string();
                self.name.update(cx, |s, cx| s.set_value(n, window, cx));
                self.rename_parts(window, cx);
            }
            "range" => {
                let (a, b) = rest.trim().split_once(' ').unwrap_or((rest.trim(), ""));
                let (a, b) = (a.to_string(), b.to_string());
                self.range_values = (a.clone(), b.clone());
                self.show_id_range = true;
                self.range_start.update(cx, |s, cx| s.set_value(a, window, cx));
                self.range_end.update(cx, |s, cx| s.set_value(b, window, cx));
                self.apply_range(cx);
            }
            "dump" => println!("{}", json!({ "step": format!("{:?}", self.current()), "kind": self.kind.map(|k| format!("{k:?}")), "chosen": format!("{:?}", self.chosen_kind), "name": self.name.read(cx).value().to_string(), "results": self.results.iter().take(3).map(|c| format!("{} | {}", c.label, c.detail)).collect::<Vec<_>>(), "found": self.results.len(), "picture": self.picture, "shape": match &self.shape { Shape::Loading => json!("loading"), Shape::Missing => J::Null, Shape::Known { width, height, image } => json!([width, height, image.is_some()]) }, "listed": self.listed, "sale": self.sale.read(cx).sale(cx).unwrap_or_else(|e| json!({ "error": e })), "mode": self.mode, "folder": self.pkg_dir_value, "made": self.made.as_ref().map(|m| json!({ "row": m.row, "message": m.message, "files": m.files, "warnings": m.warnings, "check": m.check })), "parts": self.parts.iter().map(|p| json!([p.kind, p.template, p.input.read(cx).value().to_string()])).collect::<Vec<_>>(), "slots": self.slots.len(), "hideable": self.hideable.as_ref().map(|l| l.len()), "hide": self.hide.as_ref().map(|h| h.1.clone()), "blocker": self.blocker(cx), "nextIds": self.next_ids.as_ref().map(|n| n.clone().unwrap_or_else(|e| format!("error: {e}"))), "error": self.error })),
            _ => {}
        }
        cx.notify();
    }

    // ----- drawing ---------------------------------------------------------------------

    fn render_choose(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let chosen_kind = self.chosen_kind;
        let sections = self.choose_sections();
        let card = |k: Kind, cx: &mut Context<Self>| {
            let selected = chosen_kind == k;
            h_flex()
                .id(SharedString::from(format!("wiz-{k:?}")))
                .focusable()
                .tab_index(0)
                .relative()
                .min_w_0()
                // Uniform minimum height so rows align while growing cleanly with text zoom.
                .min_h(px(54.0))
                .items_start()
                .gap_3()
                .px_3()
                .py_1p5()
                .rounded_lg()
                .border_1()
                .border_color(if selected { theme.ring } else { theme.border })
                .bg(if selected { theme.secondary } else { theme.secondary.opacity(0.4) })
                .focus_visible(|s| s.border_color(theme.ring))
                .cursor_pointer()
                .hover(|s| s.border_color(theme.ring).bg(theme.secondary))
                .on_key_down(cx.listener(move |this, e: &gpui::KeyDownEvent, window, cx| {
                    if (e.keystroke.key == "enter" || e.keystroke.key == "space") && !e.keystroke.modifiers.modified() {
                        window.prevent_default();
                        cx.stop_propagation();
                        this.choose(k, window, cx);
                    }
                }))
                .on_click(cx.listener(move |this, _, window, cx| this.choose(k, window, cx)))
                .child(div().flex_none().mt_0p5().p_2().rounded_md().bg(theme.primary.opacity(0.15)).text_color(theme.primary).child(Icon::new(k.icon())))
                .child(v_flex().flex_1().min_w_0().child(div().text_sm().font_weight(gpui::FontWeight::SEMIBOLD).overflow_hidden().text_ellipsis().whitespace_nowrap().child(k.title())).child(div().text_xs().line_clamp(2).text_color(theme.muted_foreground).child(k.blurb())))
                .child(crate::driver::probe(format!("wiz-{k:?}")))
        };
        let mut body = v_flex().gap_3();
        for (si, (title, kinds)) in sections.into_iter().enumerate() {
            let mut grid = div().grid().grid_cols(COLS as u16).gap_1p5();
            for &k in kinds {
                grid = grid.child(card(k, cx));
            }
            body = body.child(v_flex().id(("wiz-sec", si)).gap_1p5().child(crate::studio::ui::section(title, &theme).pt_0().pb_0()).child(grid));
        }
        body.into_any_element()
    }

    fn render_list(&mut self, cx: &mut Context<Self>, chosen: Option<&Choice>, on_pick: fn(&mut Wizard, Choice, &mut Window, &mut Context<Wizard>)) -> AnyElement {
        let theme = cx.theme().clone();
        let list_focus = self.list_focus.clone();
        let mut list = v_flex().gap_0p5();
        for (k, c) in self.results.iter().enumerate() {
            let sel = chosen.is_some_and(|m| m.label == c.label && m.path == c.path && m.index == c.index && m.id == c.id);
            let (pick, key_pick) = (c.clone(), c.clone());
            let (lf, lf_key) = (list_focus.clone(), list_focus.clone());
            list = list.child(
                h_flex()
                    .id(("wiz-row", k))
                    .focusable()
                    .relative()
                    .px_2()
                    .py_1()
                    .gap_2()
                    .rounded_md()
                    .border_1()
                    .border_color(if sel { theme.ring } else { gpui::transparent_black() })
                    .focus_visible(|s| s.border_color(theme.ring))
                    .cursor_pointer()
                    .when(sel, |d| d.bg(theme.list_active))
                    .hover(|s| s.bg(theme.list_hover))
                    .on_key_down(cx.listener(move |this, e: &gpui::KeyDownEvent, window, cx| {
                        if (e.keystroke.key == "enter" || e.keystroke.key == "space") && !e.keystroke.modifiers.modified() {
                            window.prevent_default();
                            cx.stop_propagation();
                            lf_key.focus(window, cx);
                            on_pick(this, key_pick.clone(), window, cx);
                            if e.keystroke.key == "enter" {
                                this.next(window, cx);
                            }
                        }
                    }))
                    .on_click(cx.listener(move |this, e: &gpui::ClickEvent, window, cx| {
                        lf.focus(window, cx);
                        on_pick(this, pick.clone(), window, cx);
                        // A double click picks and goes on.
                        if e.click_count() > 1 {
                            this.next(window, cx);
                        }
                    }))
                    .child(div().flex_1().min_w_0().text_sm().overflow_hidden().text_ellipsis().whitespace_nowrap().child(c.label.clone()))
                    .child(div().max_w(px(300.0)).text_xs().text_color(theme.muted_foreground).overflow_hidden().text_ellipsis().whitespace_nowrap().child(c.detail.clone()))
                    .child(crate::driver::probe(format!("wiz-row-{k}"))),
            );
        }
        v_flex()
            .gap_2()
            .child(Input::new(&self.query).small().cleanable(true))
            .when_some(self.note.clone(), |d, n| d.child(div().text_xs().text_color(theme.muted_foreground).child(n)))
            .child(
                div()
                    .id("wiz-list")
                    .track_focus(&list_focus)
                    .tab_index(0)
                    .h(px(300.0))
                    .rounded_md()
                    .border_1()
                    .border_color(gpui::transparent_black())
                    .focus_visible(|s| s.border_color(theme.ring))
                    .overflow_y_scroll()
                    .on_key_down(cx.listener(|this, e: &gpui::KeyDownEvent, window, cx| match e.keystroke.key.as_str() {
                        "up" if !e.keystroke.modifiers.modified() => {
                            window.prevent_default();
                            cx.stop_propagation();
                            this.step_choice(-1, cx);
                        }
                        "down" if !e.keystroke.modifiers.modified() => {
                            window.prevent_default();
                            cx.stop_propagation();
                            this.step_choice(1, cx);
                        }
                        "home" if !e.keystroke.modifiers.modified() => {
                            window.prevent_default();
                            cx.stop_propagation();
                            this.step_choice(isize::MIN, cx);
                        }
                        "end" if !e.keystroke.modifiers.modified() => {
                            window.prevent_default();
                            cx.stop_propagation();
                            this.step_choice(isize::MAX, cx);
                        }
                        "space" if !e.keystroke.modifiers.modified() => {
                            window.prevent_default();
                            cx.stop_propagation();
                            this.step_choice(0, cx);
                        }
                        "enter" if !e.keystroke.modifiers.modified() => {
                            window.prevent_default();
                            cx.stop_propagation();
                            this.step_choice(0, cx);
                            this.next(window, cx);
                        }
                        _ => {}
                    }))
                    .child(list),
            )
            .into_any_element()
    }

    fn render_file(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let kind = self.kind.unwrap_or(Kind::Texture);
        let exts = kind.extensions().iter().map(|e| format!(".{e}")).collect::<Vec<_>>().join(", ");
        v_flex()
            .id("wiz-drop")
            .gap_3()
            .p_6()
            .items_center()
            .justify_center()
            .h(px(240.0))
            .rounded_lg()
            .border_2()
            .border_dashed()
            .border_color(theme.border)
            .drag_over::<ExternalPaths>(|s, _, _, cx| s.border_color(cx.theme().primary).bg(cx.theme().primary.opacity(0.08)))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                if let Some(p) = paths.paths().first() {
                    this.set_file(p.to_string_lossy().to_string(), cx);
                }
            }))
            .child(Icon::new(IconName::Upload).large().text_color(theme.muted_foreground))
            .child(match &self.file {
                Some(f) => v_flex().items_center().child(div().text_sm().font_weight(gpui::FontWeight::SEMIBOLD).child(file_name(f))).child(div().text_xs().text_color(theme.muted_foreground).child(f.clone())).into_any_element(),
                None => div().text_sm().child(format!("Drop a {exts} file here")).into_any_element(),
            })
            .child(div().relative().child(Button::new("wiz-file").label(if self.file.is_some() { "Choose another…" } else { "Choose a file…" }).on_click(cx.listener(|this, _, _, cx| this.pick_file(cx)))).child(crate::driver::probe("wiz-file")))
            .into_any_element()
    }

    /// Your picture next to the one it takes the place of.
    fn render_picture(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let map = self.kind == Some(Kind::Map);
        let frame = |title: &'static str, body: AnyElement| {
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(label(title, &theme))
                .child(div().h(px(220.0)).flex().items_center().justify_center().rounded_md().border_1().border_color(theme.border).bg(theme.secondary.opacity(0.4)).overflow_hidden().child(body))
        };
        let say = |text: String| div().p_3().text_xs().text_color(theme.muted_foreground).child(text).into_any_element();
        let old = match &self.shape {
            Shape::Loading => say("Reading the game's pictures…".into()),
            Shape::Missing => say("The template has no picture to replace. Go on without one, or go back and pick another.".into()),
            Shape::Known { image: Some(image), .. } => img(image.clone()).size_full().object_fit(ObjectFit::Contain).into_any_element(),
            Shape::Known { .. } => say("No preview".into()),
        };
        let shows = |f: &String| f.to_ascii_lowercase().ends_with(".png") && std::path::Path::new(f).is_file();
        let new = match &self.picture {
            Some(f) if shows(f) => img(std::path::PathBuf::from(f)).size_full().object_fit(ObjectFit::Contain).into_any_element(),
            Some(f) => say(file_name(f)),
            None => v_flex().items_center().gap_2().child(Icon::new(IconName::Upload).large().text_color(theme.muted_foreground)).child(div().text_sm().child("Drop a PNG or DDS file here")).into_any_element(),
        };
        let size = match &self.shape {
            Shape::Known { width, height, .. } => {
                let mut text = format!("The game shows it at {width}×{height}. A PNG of any size is scaled to it; a DDS must have that size.");
                if let Some((w, h)) = self.picture.as_deref().and_then(png_size) {
                    if stretched((w, h), (*width as u32, *height as u32)) {
                        text = format!("Yours is {w}×{h}: it will be stretched to {width}×{height}. Use a picture of that shape to avoid it.");
                    }
                }
                Some(text)
            }
            _ => None,
        };
        let without = if map { "Without one the map has no picture in the menus and while loading." } else { "Without one it shows the template's picture." };
        v_flex()
            .id("wiz-picture")
            .gap_3()
            .drag_over::<ExternalPaths>(|s, _, _, cx| s.bg(cx.theme().primary.opacity(0.08)))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                if let Some(p) = paths.paths().first() {
                    this.set_picture(Some(p.to_string_lossy().to_string()), cx);
                }
            }))
            .child(h_flex().items_start().gap_3().child(frame(if map { "A map's picture, for example" } else { "The template's" }, old)).child(frame("Yours", new)))
            .when_some(size, |d, t| d.child(div().text_xs().text_color(theme.muted_foreground).child(t)))
            .child(
                h_flex()
                    .gap_2()
                    .child(div().relative().child(Button::new("wiz-picture-file").label(if self.picture.is_some() { "Choose another…" } else { "Choose a picture…" }).on_click(cx.listener(|this, _, _, cx| this.pick_picture(cx)))).child(crate::driver::probe("wiz-picture-file")))
                    .when(self.picture.is_some(), |d| d.child(Button::new("wiz-picture-none").ghost().label("Take it off").on_click(cx.listener(|this, _, _, cx| this.set_picture(None, cx))))),
            )
            .child(div().text_xs().text_color(theme.muted_foreground).child(format!("Optional. {without}")))
            .into_any_element()
    }

    /// The last page: what was made, and what it still lacks.
    fn render_made(&self, made: &Made, cx: &App) -> AnyElement {
        let theme = cx.theme().clone();
        let line = |icon: IconName, color: gpui::Hsla, text: String| h_flex().items_start().gap_2().child(div().flex_none().pt(px(2.0)).child(Icon::new(icon).small().text_color(color))).child(div().flex_1().min_w_0().text_sm().whitespace_normal().child(text));
        let mut list = v_flex().gap_2().child(line(IconName::CircleCheck, theme.success, made.message.clone()));
        for f in &made.files {
            list = list.child(line(IconName::File, theme.muted_foreground, f.clone()));
        }
        match &made.check {
            Ok(problems) if problems.is_empty() => list = list.child(line(IconName::CircleCheck, theme.success, "Checked: it has everything the game needs to show it.".into())),
            Ok(problems) => {
                for p in problems {
                    list = list.child(line(IconName::TriangleAlert, theme.warning, p.clone()));
                }
            }
            Err(e) => list = list.child(line(IconName::TriangleAlert, theme.warning, format!("It could not be checked: {}", super::ui::explain_error(e)))),
        }
        for w in &made.warnings {
            list = list.child(line(IconName::Info, theme.muted_foreground, w.clone()));
        }
        let next = if self.kind == Some(Kind::Map) {
            "Build & install ships the map's files and its rows. On a server the map can be picked once the mod is installed there."
        } else {
            "It is part of your mod now: Undo takes it back, Build & install ships it."
        };
        v_flex().gap_3().child(list).child(div().text_xs().text_color(theme.muted_foreground).child(next)).into_any_element()
    }

    /// The folder field with its Browse button.
    fn folder_field(&self, prompt: &'static str, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex().gap_2().child(div().flex_1().min_w_0().child(Input::new(&self.pkg_dir).small())).child(Button::new("wiz-pkg-dir").small().label("Browse…").on_click(cx.listener(move |_this, _, window, cx| {
            let dirs = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some(prompt.into()) });
            let handle = window.window_handle();
            cx.spawn(async move |this, cx| {
                let Ok(Ok(Some(mut p))) = dirs.await else { return };
                let Some(dir) = p.pop() else { return };
                let _ = cx.update_window(handle, |_, window, cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.set_folder(dir.to_string_lossy().to_string(), window, cx);
                        this.error = None;
                        cx.notify();
                    });
                });
            })
            .detach();
        })))
    }

    /// A map's name, mode and folder.
    fn render_map(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let name = self.name.read(cx).value().trim().to_string();
        let becomes = match self.map_name(&name) {
            Ok(file) => format!("Its file becomes {file}.upk: servers read the mode from the file's name."),
            Err(_) => "Servers read the mode from the file's name, which is made from this one.".into(),
        };
        let mut modes = h_flex().gap_1().flex_wrap();
        for &(id, title, _) in &MODES {
            modes = modes.child(Button::new(SharedString::from(format!("wiz-mode-{id}"))).small().ghost().label(title).selected(self.mode == id).on_click(cx.listener(move |this, _, _, cx| {
                this.mode = id;
                this.error = None;
                cx.notify();
            })));
        }
        v_flex()
            .gap_3()
            .child(v_flex().gap_1().child(label("Name in game", &theme)).child(Input::new(&self.name)).child(div().text_xs().text_color(theme.muted_foreground).child(becomes)))
            .child(v_flex().gap_1().child(label("Game mode", &theme)).child(modes).child(div().text_xs().text_color(theme.muted_foreground).child("The map needs the mode's objects (spawns, capture point, payload path): start from a map of the same mode.")))
            .child(v_flex().gap_1().child(label("Folder", &theme)).child(self.folder_field("Folder for the map", cx)).child(crate::studio::ui::hint("Your map's file is written here, with the levels next to it that it loads. Edit it from here on: Build & install ships it from this folder.", &theme)))
            .into_any_element()
    }

    fn render_textures(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let mut list = v_flex().gap_2();
        for (k, p) in self.params.iter().enumerate() {
            let no_model = p.model.is_none();
            list = list.child(
                h_flex()
                    .gap_3()
                    .p_2()
                    .rounded_md()
                    .border_1()
                    .border_color(theme.border)
                    .child(v_flex().flex_1().min_w_0().child(div().text_sm().font_weight(gpui::FontWeight::SEMIBOLD).child(p.name.clone())).child(div().text_xs().text_color(theme.muted_foreground).overflow_hidden().text_ellipsis().whitespace_nowrap().child(match &p.file {
                        Some(f) => format!("your image: {}", file_name(f)),
                        None => format!("keeps {}", p.current),
                    })))
                    .child(
                        Button::new(("wiz-tex", k))
                            .xsmall()
                            .label(if p.file.is_some() { "Change…" } else { "Use my image…" })
                            .disabled(no_model)
                            .when(no_model, |b| b.tooltip("Pick a model first"))
                            .on_click(cx.listener(move |_this, _, _, cx| {
                                let files = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Image (PNG or DDS)".into()) });
                                cx.spawn(async move |this, cx| {
                                    let Ok(Ok(Some(mut f))) = files.await else { return };
                                    if let Some(f) = f.pop() {
                                        let _ = this.update(cx, |this, cx| {
                                            if let Some(p) = this.params.get_mut(k) {
                                                p.file = Some(f.to_string_lossy().to_string());
                                            }
                                            cx.notify();
                                        });
                                    }
                                })
                                .detach();
                            })),
                    )
                    .when(p.file.is_some(), |d| {
                        d.child(Button::new(("wiz-tex-keep", k)).xsmall().ghost().label("Keep the original").on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(p) = this.params.get_mut(k) {
                                p.file = None;
                            }
                            cx.notify();
                        })))
                    }),
            );
        }
        v_flex()
            .gap_2()
            .child(div().text_xs().text_color(theme.muted_foreground).child("Each image becomes a texture next to the instance, made like the one it replaces (same compression and settings). Leave any as they are."))
            .when_some(self.note.clone(), |d, n| d.child(div().text_xs().text_color(theme.muted_foreground).child(n)))
            .child(div().id("wiz-tex-list").max_h(px(320.0)).overflow_y_scroll().child(list))
            .into_any_element()
    }

    fn render_place(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let kind = self.kind.unwrap_or(Kind::Texture);
        let mut pkgs = v_flex().gap_0p5();
        let current = self.package.clone();
        // The open and recently used packages first: a short list, the rest through the search box.
        let filter = self.query.read(cx).value().to_ascii_lowercase();
        let mut shown = 0;
        for (n, p) in &self.packages {
            if !filter.is_empty() && !n.to_ascii_lowercase().contains(&filter) && current.as_deref() != Some(p.as_str()) {
                continue;
            }
            if shown >= 60 {
                break;
            }
            shown += 1;
            let sel = current.as_deref() == Some(p.as_str());
            let (path, key_path) = (p.clone(), p.clone());
            pkgs = pkgs.child(
                div()
                    .id(SharedString::from(format!("wiz-pkg-{n}")))
                    .focusable()
                    .tab_index(0)
                    .px_2()
                    .py_0p5()
                    .rounded_sm()
                    .border_1()
                    .border_color(if sel { theme.ring } else { gpui::transparent_black() })
                    .focus_visible(|s| s.border_color(theme.ring))
                    .text_sm()
                    .cursor_pointer()
                    .when(sel, |d| d.bg(theme.list_active))
                    .hover(|s| s.bg(theme.list_hover))
                    .on_key_down(cx.listener(move |this, e: &gpui::KeyDownEvent, window, cx| {
                        if (e.keystroke.key == "enter" || e.keystroke.key == "space") && !e.keystroke.modifiers.modified() {
                            window.prevent_default();
                            cx.stop_propagation();
                            this.package = Some(key_path.clone());
                            this.groups.clear();
                            this.group = None;
                            this.load_groups(key_path.clone(), None, cx);
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.package = Some(path.clone());
                        this.groups.clear();
                        this.group = None;
                        this.load_groups(path.clone(), None, cx);
                        cx.notify();
                    }))
                    .child(n.clone()),
            );
        }
        let mut groups = h_flex().flex_wrap().gap_1();
        let top = {
            let b = Button::new("wiz-group-top").xsmall().label("top level").on_click(cx.listener(|this, _, _, cx| {
                this.group = None;
                cx.notify();
            }));
            b.ghost().selected(self.group.is_none())
        };
        groups = groups.child(top);
        for (i, g) in self.groups.iter().take(40) {
            let i = *i;
            let b = Button::new(("wiz-group", i)).xsmall().label(g.clone()).on_click(cx.listener(move |this, _, _, cx| {
                this.group = Some(i);
                cx.notify();
            }));
            groups = groups.child(b.ghost().selected(self.group == Some(i)));
        }
        let name_hint = match kind.prefix() {
            "" => "no dots or spaces".to_string(),
            p => format!("no dots or spaces; the game's own start with {p}"),
        };
        v_flex()
            .gap_3()
            .child(v_flex().gap_1().child(label("Name", &theme)).child(Input::new(&self.name)).child(div().text_xs().text_color(theme.muted_foreground).child(name_hint)))
            .child(
                v_flex()
                    .gap_1()
                    .child(label("Package", &theme))
                    .child(Input::new(&self.query).small().cleanable(true))
                    .child(div().id("wiz-pkgs").h(px(150.0)).overflow_y_scroll().rounded_md().border_1().border_color(theme.border).p_1().child(pkgs))
                    .child(div().text_xs().text_color(theme.muted_foreground).child("Your own package (Create ▸ Package) keeps your work apart from the game's; a game package works too when the object must be in it.")),
            )
            .child(v_flex().gap_1().child(label("Group", &theme)).child(div().id("wiz-groups").max_h(px(90.0)).overflow_y_scroll().child(groups)))
            .into_any_element()
    }

    fn render_details(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let kind = self.kind.unwrap_or(Kind::Item);
        if kind == Kind::Map {
            return self.render_map(cx);
        }
        if kind == Kind::LuaScript {
            let mut starters = h_flex().gap_1().flex_wrap();
            for s in Starter::ALL {
                let b = Button::new(SharedString::from(format!("wiz-starter-{s:?}"))).small().label(s.title()).on_click(cx.listener(move |this, _, _, cx| {
                    this.starter = s;
                    cx.notify();
                }));
                starters = starters.child(b.ghost().selected(self.starter == s));
            }
            let name = self.name.read(cx).value().trim().to_string();
            let where_ = match &self.mod_scripts {
                Some(d) => format!("In the project: {}", d.join(format!("{name}.lua")).display()),
                None => "No project is open: Create asks for a folder. In a project it goes in mod-files/scripts/ and ships with the mod.".into(),
            };
            return v_flex()
                .gap_3()
                .child(v_flex().gap_1().child(label("File name", &theme)).child(Input::new(&self.name)).child(div().text_xs().text_color(theme.muted_foreground).child("becomes <name>.lua; scripts of a mod run in name order")))
                .child(v_flex().gap_1().child(label("Starts with", &theme)).child(starters))
                .child(div().p_2().rounded_md().bg(theme.secondary).text_xs().font_family(crate::studio::ui::mono()).child(self.starter.body(if name.is_empty() { "main" } else { &name })))
                .child(div().text_xs().text_color(theme.muted_foreground).child(where_))
                .into_any_element();
        }
        if kind == Kind::UnrealClass {
            let filter = self.query.read(cx).value().to_ascii_lowercase();
            let mut pkgs = v_flex().gap_0p5();
            for (n, p) in self.scripts.iter().filter(|(n, _)| filter.is_empty() || n.to_ascii_lowercase().contains(&filter)) {
                let sel = self.script_pkg.as_deref() == Some(p.as_str());
                let (path, key_path) = (p.clone(), p.clone());
                pkgs = pkgs.child(
                    div()
                        .id(SharedString::from(format!("wiz-spkg-{n}")))
                        .focusable()
                        .tab_index(0)
                        .px_2()
                        .py_0p5()
                        .rounded_sm()
                        .border_1()
                        .border_color(if sel { theme.ring } else { gpui::transparent_black() })
                        .focus_visible(|s| s.border_color(theme.ring))
                        .text_sm()
                        .cursor_pointer()
                        .when(sel, |d| d.bg(theme.list_active))
                        .hover(|s| s.bg(theme.list_hover))
                        .on_key_down(cx.listener(move |this, e: &gpui::KeyDownEvent, window, cx| {
                            if (e.keystroke.key == "enter" || e.keystroke.key == "space") && !e.keystroke.modifiers.modified() {
                                window.prevent_default();
                                cx.stop_propagation();
                                this.script_pkg = Some(key_path.clone());
                                cx.notify();
                            }
                        }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.script_pkg = Some(path.clone());
                            cx.notify();
                        }))
                        .child(n.clone()),
                );
            }
            return v_flex()
                .gap_3()
                .child(v_flex().gap_1().child(label("Class name", &theme)).child(Input::new(&self.name)))
                .child(v_flex().gap_1().child(label("Extends", &theme)).child(Input::new(&self.parent).small()).child(div().text_xs().text_color(theme.muted_foreground).child("The class it builds on: Object, Actor, TgDevice… (empty: Object)")))
                .child(v_flex().gap_1().child(label("Script package", &theme)).child(Input::new(&self.query).small().cleanable(true)).child(div().id("wiz-spkgs").h(px(150.0)).overflow_y_scroll().rounded_md().border_1().border_color(theme.border).p_1().child(pkgs)))
                .child(div().text_xs().text_color(theme.muted_foreground).child("The package is rebuilt from its sources with the new class added (the package must have no other pending changes). Its Source tab opens next."))
                .into_any_element();
        }
        if kind == Kind::Package {
            return v_flex()
                .gap_3()
                .child(
                    v_flex()
                        .gap_1()
                        .child(label("Package name", &theme))
                        .child(Input::new(&self.name))
                        .child(crate::studio::ui::hint("Becomes <name>.upk, with a game package's settings. Add textures, meshes and materials to it with Create.", &theme)),
                )
                .child(
                    v_flex()
                        .gap_1()
                        .child(label("Folder", &theme))
                        .child(self.folder_field("Folder for the new package", cx))
                        .child(crate::studio::ui::hint("Kept in your mod and shipped whole when you build; existing game files are never modified.", &theme)),
                )
                .into_any_element();
        }
        let (ra, rb) = &self.range_values;
        let range_summary = if !ra.is_empty() && !rb.is_empty() {
            format!("Content IDs: assigned automatically ({ra}–{rb})")
        } else {
            "Content IDs: the next free ones. Set a range of your own if players will use your mod with other mods.".to_string()
        };
        let id_section: AnyElement = if self.show_id_range {
            v_flex()
                .gap_1()
                .p_2()
                .rounded_md()
                .bg(theme.secondary)
                .child(
                    h_flex()
                        .gap_2()
                        .text_xs()
                        .child(div().font_weight(gpui::FontWeight::SEMIBOLD).text_color(theme.muted_foreground).child("Advanced: custom content ID range"))
                        .child(div().flex_1())
                        .child(Button::new("wiz-id-hide").xsmall().ghost().label("Hide").on_click(cx.listener(|this, _, _, cx| {
                            this.show_id_range = false;
                            cx.notify();
                        }))),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .text_xs()
                        .child(div().w(px(110.0)).child(Input::new(&self.range_start).xsmall()))
                        .child(div().text_color(theme.muted_foreground).child("…"))
                        .child(div().w(px(110.0)).child(Input::new(&self.range_end).xsmall()))
                        .child(div().flex_1())
                        .when_some(self.next_ids.as_ref().and_then(|n| n.as_ref().ok()), |d, n| d.child(div().font_family(theme.mono_font_family.clone()).text_color(theme.muted_foreground).child(n.clone()))),
                )
                .when_some(self.next_ids.as_ref().and_then(|n| n.as_ref().err()), |d, e| d.child(div().text_xs().text_color(theme.danger).child(e.clone())))
                .child(div().text_xs().text_color(theme.muted_foreground).child("Ids of new rows and messages come from this range. Give every mod its own (say 100000 wide) so mods never allocate the same id; empty: past the largest id in use."))
                .into_any_element()
        } else {
            h_flex()
                .gap_2()
                .pt_1()
                .text_xs()
                .child(div().flex_1().min_w_0().text_color(theme.muted_foreground).child(range_summary))
                .child(
                    Button::new("wiz-id-change")
                        .xsmall()
                        .ghost()
                        .label("Change…")
                        .tooltip("Advanced: custom content ID range")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.show_id_range = true;
                            cx.notify();
                        })),
                )
                .into_any_element()
        };
        v_flex()
            .gap_3()
            .child(v_flex().gap_1().child(label("Name in game", &theme)).child(Input::new(&self.name)).child(div().text_xs().text_color(theme.muted_foreground).child(if kind == Kind::Skin { "The skin's name; its parts are named after it (\"<name> Head\", \"<name> Weapon\"…)" } else { "A new message in every language" })))
            .when(kind == Kind::Skin && !self.parts.is_empty(), |d| {
                let mut list = v_flex().gap_1().child(label("Parts (copied from the template; their names follow yours, edit any)", &theme));
                for p in &self.parts {
                    let tip = format!("Template: {} ({})", p.template, p.item);
                    list = list.child(
                        h_flex()
                            .gap_2()
                            .child(div().id(gpui::SharedString::from(format!("part-{}", p.item))).w(px(84.0)).flex_none().px_1().rounded_sm().bg(theme.secondary).text_xs().tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(tip.clone()).build(window, cx)).child(p.kind.clone()))
                            .child(div().flex_1().min_w_0().child(Input::new(&p.input).xsmall())),
                    );
                }
                d.child(list)
            })
            .when((matches!(kind, Kind::Ability | Kind::Card) || kind.cosmetic()) && kind != Kind::Title, |d| d.child(v_flex().gap_1().child(label("Short description", &theme)).child(Input::new(&self.short).small())))
            .when(!matches!(kind, Kind::Skin | Kind::Title), |d| d.child(v_flex().gap_1().child(label("Description", &theme)).child(Input::new(&self.desc))))
            .when(kind.cosmetic(), |d| {
                d.child(
                    v_flex()
                        .gap_1()
                        .child(Checkbox::new("wiz-listed").label("Show it to players").checked(self.listed).on_click(cx.listener(|this, on: &bool, _, cx| {
                            this.listed = *on;
                            cx.notify();
                        })))
                        .child(div().text_xs().text_color(theme.muted_foreground).child("Puts it in the list the game fills this page from. Without it the item exists, but no player sees it in the menus.")),
                )
            })
            .when(self.in_shop(), |d| d.child(v_flex().gap_1().child(label("In the shop", &theme)).child(self.sale.clone())))
            .when(matches!(kind, Kind::Ability | Kind::Card), |d| {
                // The slot is a valid value: picked by name, or typed as its id.
                let chosen = self.slot.read(cx).value().trim().parse::<i64>().ok().and_then(|id| self.slots.iter().find(|s| s.0 == id)).map(|s| s.1.clone());
                let (slots, me) = (self.slots.clone(), cx.entity().downgrade());
                let slots_empty = slots.is_empty();
                let pick = Button::new("wiz-slot")
                    .small()
                    .label("Pick…")
                    .disabled(slots_empty)
                    .when(slots_empty, |b| b.tooltip("No equip slots available for this champion"))
                    .dropdown_menu(move |menu, _, _| {
                        let mut menu = menu.scrollable(true).max_h(px(360.0));
                        for (id, text) in &slots {
                            let (me, id) = (me.clone(), *id);
                            menu = menu.item(gpui_component::menu::PopupMenuItem::new(format!("{text}  ({id})")).on_click(move |_, window, cx| {
                                let _ = me.update(cx, |this, cx| {
                                    this.slot.update(cx, |s, cx| s.set_value(id.to_string(), window, cx));
                                    cx.notify();
                                });
                            }));
                        }
                        menu
                    });
                d.child(v_flex().gap_1().child(label("Slot", &theme)).child(h_flex().gap_2().child(div().flex_1().min_w_0().child(Input::new(&self.slot).small())).child(pick)).child(div().text_xs().text_color(theme.muted_foreground).child(chosen.unwrap_or_else(|| "Empty: the template's slot".into()))))
            })
            .when(kind == Kind::Champion && self.hideable.as_ref().is_some_and(|l| !l.is_empty()), |d| {
                let (list, me) = (self.hideable.clone().unwrap_or_default(), cx.entity().downgrade());
                let pick = Button::new("wiz-hide").small().label(self.hide.as_ref().map(|h| h.1.clone()).unwrap_or_else(|| "Pick…".into())).dropdown_menu(move |menu, _, _| {
                    let mut menu = menu.scrollable(true).max_h(px(360.0));
                    for h in &list {
                        let (me, h) = (me.clone(), h.clone());
                        menu = menu.item(gpui_component::menu::PopupMenuItem::new(h.1.clone()).on_click(move |_, _, cx| {
                            let _ = me.update(cx, |this, cx| {
                                this.hide = Some(h.clone());
                                cx.notify();
                            });
                        }));
                    }
                    menu
                });
                d.child(v_flex().gap_1().child(label("Champion to hide", &theme)).child(h_flex().child(pick)).child(div().text_xs().text_color(theme.muted_foreground).child("Champion select has 60 buttons and all are taken: the new champion gets this one's. Nothing else of the hidden champion changes.")))
            })
            .child(id_section)
            .into_any_element()
    }

    fn render_review(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let kind = self.kind.unwrap_or(Kind::Texture);
        let name = self.name.read(cx).value().trim().to_string();
        let pkg = self.package.as_deref().map(file_name).unwrap_or_default();
        let group = self.group.and_then(|g| self.groups.iter().find(|x| x.0 == g)).map(|g| g.1.clone());
        let place = match &group {
            Some(g) => format!("{pkg}, group {g}"),
            None => format!("{pkg}, top level"),
        };
        let model = self.model.as_ref().map(|m| format!("{} ({})", m.label, m.detail)).unwrap_or_default();
        let mut lines: Vec<(&str, String)> = Vec::new();
        match kind {
            Kind::Texture | Kind::StaticMesh | Kind::SkeletalMesh | Kind::Sound | Kind::Movie => {
                lines.push(("From", self.file.as_deref().map(file_name).unwrap_or_default()));
                lines.push(("Made like", model));
                lines.push(("Name", name));
                lines.push(("In", place));
            }
            Kind::MaterialInstance => {
                lines.push(("Based on", model));
                let mine: Vec<String> = self.params.iter().filter_map(|p| p.file.as_ref().map(|f| format!("{} ← {}", p.name, file_name(f)))).collect();
                lines.push(("Your textures", if mine.is_empty() { "none yet (it draws like its parent)".into() } else { mine.join(", ") }));
                lines.push(("Name", name));
                lines.push(("In", place));
            }
            Kind::Copy => {
                lines.push(("Copy of", model));
                lines.push(("Name", name));
                lines.push(("In", place));
            }
            Kind::Group => {
                lines.push(("Group", name));
                lines.push(("In", place));
            }
            Kind::Package => {
                lines.push(("Package", format!("{name}.upk")));
                lines.push(("Folder", self.pkg_dir_value.clone()));
            }
            Kind::LuaScript => {
                lines.push(("File", format!("{name}.lua")));
                lines.push(("Starts with", self.starter.title().to_string()));
                lines.push(("In", self.mod_scripts.as_ref().map(|d| d.display().to_string()).unwrap_or_else(|| "a folder you pick next".into())));
            }
            Kind::UnrealClass => {
                let parent = self.parent.read(cx).value().trim().to_string();
                lines.push(("Class", format!("{name} extends {}", if parent.is_empty() { "Object" } else { &parent })));
                lines.push(("In", self.script_pkg.as_deref().map(file_name).unwrap_or_default()));
            }
            Kind::Map => {
                lines.push(("From", self.file.clone().unwrap_or_default()));
                lines.push(("Name", name.clone()));
                lines.push(("Mode", MODES.iter().find(|m| m.0 == self.mode).map(|m| m.1.to_string()).unwrap_or_default()));
                lines.push(("File", self.map_name(&name).map(|f| format!("{f}.upk")).unwrap_or_default()));
                lines.push(("In", self.pkg_dir_value.clone()));
                lines.push(("Picture", self.picture.as_deref().map(file_name).unwrap_or_else(|| "none".into())));
            }
            _ => {
                if let Some(b) = &self.bot {
                    lines.push(("Champion", b.label.clone()));
                }
                lines.push(("Copied from", model));
                lines.push(("Name", name));
                if let Some((_, hidden)) = self.hide.as_ref().filter(|_| kind == Kind::Champion) {
                    lines.push(("Hides", hidden.clone()));
                }
                let d = self.desc.read(cx).value().trim().to_string();
                if !d.is_empty() {
                    lines.push(("Description", d));
                }
                if kind.steps().contains(&Step::Picture) {
                    lines.push(("Picture", self.picture.as_deref().map(file_name).unwrap_or_else(|| "the template's".into())));
                }
                if kind.cosmetic() {
                    lines.push(("Shown", if self.listed { "in the game's menus" } else { "nowhere: left out of the game's lists" }.into()));
                }
                if self.in_shop() {
                    lines.push(("Sold", self.sale.read(cx).words(cx)));
                }
                if let Some(keeps) = kind.keeps() {
                    lines.push(("Note", keeps.into()));
                }
            }
        }
        let mut list = v_flex().gap_2();
        for (k, v) in lines {
            list = list.child(h_flex().gap_3().items_start().child(div().w(px(110.0)).flex_none().text_xs().text_color(theme.muted_foreground).child(k)).child(div().flex_1().min_w_0().text_sm().child(v)));
        }
        v_flex()
            .gap_3()
            .child(list)
            .child(div().text_xs().text_color(theme.muted_foreground).child(if kind == Kind::LuaScript {
                "A file on disk; open it in your code editor."
            } else if kind == Kind::Map {
                "Your .upk stays as it is: the map is a copy of it. Undo takes the rows back, the copied files stay in the folder."
            } else if kind.content() {
                "It is a change to the game's data: Undo takes it back, and Build & install ships it as a delta (adds only your new rows without replacing the whole game data file)."
            } else {
                "It is a change like any other: Undo takes it back, and Build & install puts it into your mod."
            }))
            .into_any_element()
    }
}

fn label(text: &'static str, theme: &gpui_component::Theme) -> impl IntoElement {
    div().text_xs().font_weight(gpui::FontWeight::SEMIBOLD).text_color(theme.muted_foreground).child(text)
}

/// Whether an object of `class` can model a `kind` (search results already are; this filters the open package's).
fn class_fits(class: &str, kind: &str) -> bool {
    let c = class.to_ascii_lowercase();
    match kind {
        "MaterialInterface" => c == "material" || c.starts_with("materialinstance"),
        "Texture2D" => c == "texture2d",
        k => c == k.to_ascii_lowercase(),
    }
}

/// The pictures `mcts.create` reads.
const PICTURES: [&str; 2] = ["png", "dds"];

/// The cards of a row on the first step.
const COLS: usize = 3;

/// A file's name without its extension.
fn stem(file: &str) -> String {
    std::path::Path::new(file).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
}

fn capital(text: &str) -> String {
    let mut c = text.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// The size of a PNG file, from its header.
fn png_size(file: &str) -> Option<(u32, u32)> {
    use std::io::Read;
    let mut head = [0u8; 24];
    std::fs::File::open(file).ok()?.read_exact(&mut head).ok()?;
    let at = |i: usize| u32::from_be_bytes([head[i], head[i + 1], head[i + 2], head[i + 3]]);
    (head.starts_with(b"\x89PNG") && at(16) > 0 && at(20) > 0).then(|| (at(16), at(20)))
}

/// Whether a picture changes its shape when it is scaled from one size to the other.
fn stretched(from: (u32, u32), to: (u32, u32)) -> bool {
    let shape = |(w, h): (u32, u32)| w as f32 / h.max(1) as f32;
    (shape(from) / shape(to) - 1.0).abs() > 0.02
}

/// How creating went: an outcome to go to, or game content (with the packages it changed) for the last page.
enum Finished {
    Shown(Outcome),
    Content(Vec<String>, Made),
}

/// What a wizard made.
pub enum Outcome {
    /// An object: its package, export and the message.
    Object(String, Option<usize>, String),
    Package(String),
    /// Game content: the row to show (table, index).
    Content(Option<(String, usize)>),
    /// A new class: its package, export and the message (its Source tab opens).
    Script(String, Option<usize>, String),
    /// A file written to disk.
    File(String),
}

impl Render for Wizard {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let step = self.current();
        let steps = self.steps();
        let kind = self.kind;
        let title = match kind {
            Some(k) => format!("New {}", k.title().to_lowercase()),
            None => "Create".to_string(),
        };
        let title = match (&self.made, kind) {
            (Some(_), Some(k)) => format!("{} made", k.title()),
            (None, None) if self.wider.is_some() => "New cosmetic".to_string(),
            _ => title,
        };
        let body = match step {
            _ if self.made.is_some() => div().children(self.made.as_ref().map(|made| self.render_made(made, cx))).into_any_element(),
            Step::Choose => self.render_choose(cx),
            Step::File => self.render_file(cx),
            Step::Champion => {
                let chosen = self.bot.clone();
                self.render_list(cx, chosen.as_ref(), |this, c, _, cx| {
                    this.bot = Some(c);
                    this.model = None;
                    cx.notify();
                })
            }
            Step::Model => {
                let chosen = self.model.clone();
                self.render_list(cx, chosen.as_ref(), |this, c, _, cx| {
                    if this.model.as_ref().map(|m| (&m.path, m.index, m.id)) != Some((&c.path, c.index, c.id)) {
                        this.params.clear();
                    }
                    this.model = Some(c);
                    cx.notify();
                })
            }
            Step::Textures => self.render_textures(cx),
            Step::Place => self.render_place(cx),
            Step::Details => self.render_details(cx),
            Step::Picture => self.render_picture(cx),
            Step::Review => self.render_review(cx),
        };
        let hint: Option<String> = match (step, kind) {
            _ if self.made.is_some() => None,
            (Step::File, Some(Kind::Map)) => Some("A cooked map package (.upk): a game map you copied and edited, or one of your own. Levels it loads that lie next to it come along.".to_string()),
            (Step::Choose, _) => Some("Pick what to make with a click, or use the arrow keys and press Enter.".to_string()),
            (Step::Model, Some(Kind::Skin)) if self.bot.is_some() => {
                let who = self.bot.as_ref().map(|b| b.label.as_str()).unwrap_or("this champion");
                Some(format!("For {who}. {}", Kind::Skin.model_hint()))
            }
            (Step::Model, Some(k)) => Some(k.model_hint().to_string()),
            (Step::Champion, Some(Kind::Skin)) => Some("Whose skin is it? Their collections are offered next.".to_string()),
            (Step::Champion, _) => Some("Whose ability, card or item is it? Their abilities, cards and talents are offered next.".to_string()),
            _ => None,
        };
        // The rail: every step of this kind, the current one marked.
        let mut rail = v_flex().w(px(170.0)).flex_none().gap_1().py_1();
        for (k, s) in steps.iter().enumerate() {
            let state = if k < self.step || self.made.is_some() { 0 } else if k == self.step { 1 } else { 2 };
            rail = rail.child(
                h_flex()
                    .gap_2()
                    .text_sm()
                    .text_color(if state == 2 { theme.muted_foreground } else { theme.foreground })
                    .child(
                        div()
                            .size(px(20.0))
                            .flex_none()
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_xs()
                            .when(state == 1, |d| d.bg(theme.primary).text_color(theme.primary_foreground))
                            .when(state == 0, |d| d.bg(theme.success.opacity(0.14)).text_color(theme.success))
                            .when(state == 2, |d| d.border_1().border_color(theme.border))
                            .child(if state == 0 {
                                Icon::new(IconName::Check).xsmall().into_any_element()
                            } else {
                                (k + 1).to_string().into_any_element()
                            }),
                    )
                    .child(s.title()),
            );
        }
        let last = step == Step::Review;
        let busy = self.busy.clone();
        let blocker = self.blocker(cx);
        let blocked = blocker.is_some();
        let why_disabled = if busy.is_some() { Some("Creating…".to_string()) } else { blocker.clone() };
        // What went wrong, else what is still needed to go on.
        let (note, bad) = match (&self.error, &blocker) {
            (Some(e), _) => (super::ui::explain_error(e), true),
            (None, Some(b)) if step != Step::Choose => (b.clone(), false),
            (None, _) if step == Step::Choose => (format!("Selected: {}", self.chosen_kind.title()), false),
            _ => (String::new(), false),
        };
        let made = self.made.is_some();
        let footer = h_flex()
            .gap_2()
            .child(div().flex_1().min_w_0().text_xs().text_color(if bad { theme.danger } else { theme.muted_foreground }).child(note))
            .child(
                div()
                    .relative()
                    .on_key_down(cx.listener(|this, e: &gpui::KeyDownEvent, window, cx| {
                        if (e.keystroke.key == "enter" || e.keystroke.key == "space") && !e.keystroke.modifiers.modified() {
                            window.prevent_default();
                            cx.stop_propagation();
                            this.close(cx);
                        }
                    }))
                    .child(Button::new("wiz-cancel").ghost().label(if made { "Close" } else { "Cancel" }).on_click(cx.listener(|this, _, _, cx| this.close(cx))))
                    .child(crate::driver::probe("wiz-cancel")),
            )
            .when((self.step > 0 || self.wider.is_some()) && !made, |d| {
                d.child(
                    div()
                        .on_key_down(cx.listener(|this, e: &gpui::KeyDownEvent, window, cx| {
                            if (e.keystroke.key == "enter" || e.keystroke.key == "space") && !e.keystroke.modifiers.modified() && this.busy.is_none() {
                                window.prevent_default();
                                cx.stop_propagation();
                                this.back(window, cx);
                            }
                        }))
                        .child(
                            Button::new("wiz-back")
                                .label("Back")
                                .disabled(busy.is_some())
                                .when(busy.is_some(), |b| b.tooltip("Creating…"))
                                .on_click(cx.listener(|this, _, window, cx| this.back(window, cx))),
                        ),
                )
            })
            .when(made, |d| d.child(div().relative().child(Button::new("wiz-another").label("Make another").on_click(cx.listener(|this, _, window, cx| this.another(window, cx)))).child(crate::driver::probe("wiz-another"))))
            .child(
                div()
                    .relative()
                    .child(
                        Button::new("wiz-next")
                            .primary()
                            .label(busy.clone().unwrap_or_else(|| if made { "Show it".into() } else if last { "Create".into() } else { "Next".into() }))
                            .disabled(busy.is_some() || blocked)
                            .when_some(why_disabled, |b, why| b.tooltip(why))
                            .on_click(cx.listener(|this, _, window, cx| this.next(window, cx))),
                    )
                    .child(crate::driver::probe("wiz-next")),
            );
        div()
            .id("wizard-backdrop")
            .absolute()
            .inset_0()
            // Nothing behind takes clicks or scrolling while it is open.
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme.overlay)
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    if this.current() == Step::Choose && this.busy.is_none() {
                        this.close(cx);
                    }
                }),
            )
            .child(
                v_flex()
                    .id("wizard")
                    .track_focus(&self.focus)
                    .w(px(880.0))
                    .max_w(gpui::relative(0.94))
                    .h(px(720.0))
                    .max_h(gpui::relative(0.90))
                    .bg(theme.popover)
                    .rounded_lg()
                    .border_1()
                    .border_color(theme.border)
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_key_down(cx.listener(|this, e: &gpui::KeyDownEvent, window, cx| match e.keystroke.key.as_str() {
                        "escape" => this.close(cx),
                        "enter" => this.next(window, cx),
                        "space" if this.current() == Step::Choose && !e.keystroke.modifiers.modified() => {
                            window.prevent_default();
                            cx.stop_propagation();
                            this.choose(this.chosen_kind, window, cx);
                        }
                        k @ ("left" | "right" | "up" | "down" | "home" | "end") if this.current() == Step::Choose => {
                            window.prevent_default();
                            cx.stop_propagation();
                            this.focus.focus(window, cx);
                            this.step_choose_kind(k, cx);
                        }
                        "up" if matches!(this.current(), Step::Champion | Step::Model) => {
                            cx.stop_propagation();
                            this.step_choice(-1, cx);
                        }
                        "down" if matches!(this.current(), Step::Champion | Step::Model) => {
                            cx.stop_propagation();
                            this.step_choice(1, cx);
                        }
                        _ => {}
                    }))
                    .child(h_flex().px_5().pt_4().pb_2().gap_2().child(Icon::new(kind.map(Kind::icon).unwrap_or(IconName::Plus)).text_color(theme.primary)).child(div().text_lg().font_weight(gpui::FontWeight::SEMIBOLD).child(title)))
                    .child(
                        h_flex()
                            .items_start()
                            .flex_1()
                            .min_h_0()
                            .px_5()
                            .gap_5()
                            .when(kind.is_some(), |d| d.child(rail))
                            .child(
                                v_flex()
                                    .id("wiz-body")
                                    .flex_1()
                                    .min_w_0()
                                    .h_full()
                                    .overflow_y_scroll()
                                    .gap_3()
                                    .pb_2()
                                    .when_some(hint, |d, h| d.child(div().text_sm().text_color(theme.muted_foreground).child(h)))
                                    .child(body),
                            ),
                    )
                    .child(div().px_5().py_3().border_t_1().border_color(theme.border).child(footer)),
            )
    }
}

impl Studio {
    /// Open Create, at the first step or at `kind`; `content` narrows the first step.
    pub(crate) fn open_wizard(&mut self, kind: Option<Kind>, content: Option<bool>, window: &mut Window, cx: &mut Context<Self>) {
        self.open_wizard_with(kind, content, None, window, cx);
    }

    /// Open Create for a specific champion (e.g. "New skin…" on a champion's page), pre-selecting the champion.
    pub(super) fn open_wizard_for_champion(&mut self, kind: Kind, bot_id: u64, bot_name: String, window: &mut Window, cx: &mut Context<Self>) {
        self.open_wizard(Some(kind), None, window, cx);
        if let Some(w) = self.wizard.clone() {
            w.update(cx, |w, cx| w.set_champion(bot_id, bot_name, window, cx));
        }
    }

    /// The id range new assembly content takes its ids from (kept in the settings).
    pub(crate) fn set_id_range(&mut self, range: Option<(i64, i64)>) {
        if self.prefs.id_range != range {
            self.prefs.id_range = range;
            self.prefs.save();
        }
    }

    /// Open Create; `preset` starts at the details of a kind with its template chosen.
    pub(crate) fn open_wizard_with(&mut self, kind: Option<Kind>, content: Option<bool>, preset: Option<(Kind, u64, String)>, window: &mut Window, cx: &mut Context<Self>) {
        if self.dir.is_none() {
            self.toast(Tone::Info, "Open the game folder first", cx);
            return;
        }
        self.claim_ids(cx);
        let nearby = self.open.as_ref().map(|t| (0..t.exports.len()).filter(|&i| !t.exports[i].class.eq_ignore_ascii_case("package")).map(|i| (t.path.clone(), i, t.exports[i].name.clone(), t.exports[i].class.clone())).collect()).unwrap_or_default();
        let group = self.open.as_ref().zip(self.selected_export).and_then(|(t, i)| if t.exports[i].class.eq_ignore_ascii_case("package") { Some(i) } else { t.parent[i] });
        let mut packages: Vec<(String, String)> = self.packages.iter().filter(|p| !p.script).map(|p| (p.name.clone(), p.path.clone())).collect();
        // The open, pinned and recent packages lead.
        let lead: Vec<String> = self.open.iter().map(|t| t.path.clone()).chain(self.pinned()).chain(self.recent_packages()).collect();
        packages.sort_by_key(|(_, p)| lead.iter().position(|l| l == p).unwrap_or(usize::MAX));
        let scripts = self.packages.iter().filter(|p| p.script).map(|p| (p.name.clone(), p.path.clone())).collect();
        let mod_scripts = self.project.as_ref().map(|p| p.mod_files().join("scripts"));
        let start = Start { id_range: self.prefs.id_range, preset, package: self.open.as_ref().filter(|t| !self.packages.iter().any(|p| p.path == t.path && p.script)).map(|t| t.path.clone()), group, nearby, packages, dir: self.dir.clone().unwrap_or_default(), scripts, mod_scripts };
        let me = cx.entity().downgrade();
        let backend = self.backend.clone();
        let w = cx.new(|cx| Wizard::new(backend, me, start, kind, content, window, cx));
        let focus = w.read(cx).focus.clone();
        focus.focus(window, cx);
        self.wizard = Some(w);
        cx.notify();
    }

    /// Game content was made: `packages` hold new pictures, `files` are new
    /// files of the mod (a map's). The wizard stays open with the result.
    fn content_made(&mut self, packages: Vec<String>, files: Vec<String>, cx: &mut Context<Self>) {
        for path in packages {
            if self.open.as_ref().is_some_and(|t| t.path == path) {
                self.refresh_package(path.clone(), self.selected_export, cx);
            }
            self.dirty.insert(path);
        }
        if let Some(a) = &self.assembly {
            a.update(cx, |a, cx| a.reopen(cx));
        }
        self.applied_docs = true;
        if !files.is_empty() {
            for path in &files {
                if !self.packages.iter().any(|p| &p.path == path) {
                    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
                    self.packages.push(crate::model::PackageEntry { name: stem(path), path: path.clone(), size, script: false, map: true, folder: None });
                }
            }
            self.packages.sort_by_key(|p| p.name.to_ascii_lowercase());
            self.refilter_packages(cx);
            if let Some(p) = &mut self.project {
                p.note_files(files);
            }
        }
        cx.notify();
    }

    /// The wizard made something: show it.
    pub(crate) fn wizard_done(&mut self, outcome: Outcome, cx: &mut Context<Self>) {
        self.wizard = None;
        match outcome {
            Outcome::Object(path, index, msg) => {
                self.dirty.insert(path.clone());
                self.toast(Tone::Success, msg.clone(), cx);
                let place = Place::package(path.clone(), index);
                if self.open.as_ref().is_some_and(|t| t.path == path) {
                    self.refresh_package(path, index, cx);
                    self.record(place);
                } else {
                    self.record(place.clone());
                    self.go_later(place, cx);
                }
            }
            Outcome::Package(path) => {
                let call = self.backend.call("workspace.packages", json!({}));
                cx.spawn(async move |this, cx| {
                    let Ok(list) = call.await else { return };
                    let _ = this.update(cx, |this, cx| {
                        let mut pkgs = crate::model::packages(&list.json);
                        if !pkgs.iter().any(|p| p.path == path) {
                            let name = std::path::Path::new(&path)
                                .file_stem()
                                .map(|s| s.to_string_lossy().to_string())
                                .unwrap_or_else(|| file_name(&path));
                            pkgs.push(crate::model::PackageEntry {
                                name,
                                path: path.clone(),
                                size: 0,
                                script: false,
                                map: false,
                                folder: None,
                            });
                            pkgs.sort_by_key(|p| p.name.to_ascii_lowercase());
                        }
                        this.packages = pkgs;
                        this.refilter_packages(cx);
                        this.dirty.insert(path.clone());
                        this.toast(Tone::Success, format!("{} created: add objects to it with Create", file_name(&path)), cx);
                        this.user_open_package(path, cx);
                    });
                })
                .detach();
            }
            Outcome::Script(path, index, msg) => {
                self.dirty.insert(path.clone());
                self.toast(Tone::Success, msg.clone(), cx);
                self.tab = super::inspector::Tab::Source;
                let place = Place::package(path.clone(), index);
                if self.open.as_ref().is_some_and(|t| t.path == path) {
                    self.refresh_package(path, index, cx);
                    self.record(place);
                } else {
                    self.record(place.clone());
                    self.go_later(place, cx);
                }
            }
            Outcome::File(file) => {
                self.toast(Tone::Success, format!("Wrote {file}"), cx);
                self.reveal_file(&file, cx);
            }
            Outcome::Content(row) => {
                let place = Place::Assembly { file: "assembly".into(), path: Vec::new(), table: row.as_ref().map(|r| r.0.clone()), row: row.map(|r| r.1) };
                self.record(place.clone());
                self.go_later(place, cx);
            }
        }
        cx.notify();
    }
}

const CHOOSE_SECTIONS: &[(&str, &[Kind])] = &[
    ("Champions, abilities & maps", Kind::GAME),
    ("Titles, avatars & other cosmetics", Kind::COMMON),
    ("Textures, models, sounds & UI", Kind::CHOOSE_FILES),
    ("Copies, packages & code", Kind::CHOOSE_CODE_PKGS),
];

fn choose_sections_for(offer: &'static [Kind]) -> Vec<(&'static str, &'static [Kind])> {
    if offer.is_empty() {
        CHOOSE_SECTIONS.to_vec()
    } else if offer == Kind::CONTENT {
        vec![("Champions, abilities & maps", Kind::GAME), ("Titles, avatars & other cosmetics", Kind::COMMON)]
    } else if offer == Kind::COSMETICS {
        vec![("Profile & loading", Kind::PROFILE), ("In a match & menus", Kind::IN_MATCH), ("Anything else", Kind::OTHER_ITEMS)]
    } else if offer == Kind::PACKAGE {
        vec![
            ("3D models & textures", Kind::CHOOSE_MODELS),
            ("Audio, UI & copies", Kind::PACKAGE_MEDIA_COPY),
            ("Packages & groups", Kind::PACKAGE_CONTAINERS),
        ]
    } else {
        vec![("What to make", offer)]
    }
}

/// The second line of a picked row: a champion's internal name when it differs
/// from the shown one; for other rows their kind and id.
fn choice_detail(what: &str, c: &serde_json::Value) -> String {
    let detail = c["detail"].as_str().unwrap_or("");
    if what == "bot" {
        let reference = detail.strip_prefix("champion · ").or_else(|| detail.strip_prefix("bot · ")).unwrap_or(detail);
        return if reference.eq_ignore_ascii_case(c["name"].as_str().unwrap_or("")) { String::new() } else { reference.to_string() };
    }
    format!("{detail} · id {}", c["id"])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every kind is offered once, and the driver knows it by name.
    #[test]
    fn every_kind_is_offered_once() {
        let flat = |offer| choose_sections_for(offer).iter().flat_map(|(_, kinds)| kinds.to_vec()).collect::<Vec<_>>();
        let all = flat(&[]);
        for k in Kind::PACKAGE.iter().chain(Kind::CONTENT).chain(Kind::SCRIPTS) {
            assert_eq!(all.iter().filter(|x| *x == k).count(), 1, "{k:?}");
        }
        // The common cosmetics are on the first page besides their own.
        assert_eq!(all.len(), Kind::PACKAGE.len() + Kind::GAME.len() + Kind::COMMON.len() + Kind::SCRIPTS.len());
        assert_eq!(flat(Kind::CONTENT).len(), Kind::GAME.len() + Kind::COMMON.len());
        for offer in [Kind::PACKAGE, Kind::COSMETICS, Kind::SCRIPTS] {
            let mut shown = flat(offer);
            assert_eq!(shown.len(), offer.len());
            shown.retain(|k| !offer.contains(k));
            assert!(shown.is_empty());
        }
        assert_eq!(Kind::from_name("loading-screen"), Some(Kind::LoadingScreen));
        assert_eq!(Kind::from_name("map"), Some(Kind::Map));
    }

    /// Each cosmetic is made from its own type, and only what has a picture asks for one.
    #[test]
    fn cosmetics_have_types_and_steps() {
        let mut types: Vec<u64> = Kind::COSMETICS.iter().filter_map(|k| k.item_type()).collect();
        types.sort();
        types.dedup();
        assert_eq!(types.len(), 12);
        for &k in Kind::COSMETICS {
            assert!(k.content());
            assert_eq!(k.steps().contains(&Step::Picture), k != Kind::Title, "{k:?}");
            assert_eq!(k.steps().last(), Some(&Step::Review));
        }
        assert!(!Kind::Skin.steps().contains(&Step::Picture) && !Kind::Champion.steps().contains(&Step::Picture));
        assert_eq!((Kind::Avatar.a_name(), Kind::Title.a_name(), Kind::Pose.a_name()), ("an avatar".into(), "a title".into(), "an MVP pose".into()));
    }

    #[test]
    fn pictures_are_measured() {
        let file = std::env::temp_dir().join(format!("tempest-png-{}.png", std::process::id()));
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend([0, 0, 1, 0, 0, 0, 0, 128]);
        std::fs::write(&file, &png).unwrap();
        assert_eq!(png_size(&file.to_string_lossy()), Some((256, 128)));
        std::fs::write(&file, b"no picture, but long enough").unwrap();
        assert_eq!(png_size(&file.to_string_lossy()), None);
        std::fs::remove_file(&file).ok();
        assert!(stretched((256, 128), (256, 256)));
        assert!(!stretched((1920, 1080), (1280, 720)));
    }

    /// A project's maps are not in mod-files, which ships whole besides them.
    #[test]
    fn maps_are_kept_in_the_project() {
        let scripts = std::path::Path::new("/tmp/my-mod/mod-files/scripts");
        assert_eq!(default_map_dir(Some(scripts)), std::path::Path::new("/tmp/my-mod").join("maps").to_string_lossy());
        assert_eq!(default_map_dir(None), default_package_dir(None));
    }

    #[test]
    fn new_package_defaults_outside_cooked_game_dir() {
        let proj = std::path::Path::new("/tmp/my-mod/mod-files/scripts");
        let files = std::path::Path::new("/tmp/my-mod/mod-files").join("files");
        assert_eq!(default_package_dir(Some(proj)), files.to_string_lossy());
        assert!(!default_package_dir(None).to_ascii_lowercase().contains("cookedpcconsole"));
    }
}
