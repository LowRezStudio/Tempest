// No console window behind a release build on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod assets;
mod audio;
mod backend;
mod driver;
mod game_material;
mod git;
mod gpu_trace;
mod map_render;
mod mcp;
mod mesh_view;
mod model;
mod particle_view;
mod particles;
mod screenshot;
mod shell;
mod studio;
mod swf_player;
mod update;

use clap::{Parser, Subcommand};
use gpui::App;

// The backend's many small parse allocations, and freed memory given back to
// the system once a folder is open (the system allocator keeps it).
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// The command line: `tempest-studio [PATH]` opens the Studio (a .twrk file, a
/// package, or a game folder); `tempest-studio mcp …` runs the MCP server
/// without a window.
#[derive(Parser)]
#[command(
    name = "tempest-studio",
    version,
    about = "Tempest Studio, the native modding studio",
    disable_help_subcommand = true
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
    /// A .twrk changes file, a package, or a game folder to open
    path: Option<String>,
}

#[derive(Subcommand)]
enum Command {
    /// Run the MCP server without a window
    Mcp(mcp::McpArgs),
}

fn main() {
    let cli = Cli::parse();
    if let Some(Command::Mcp(args)) = cli.command {
        std::process::exit(mcp::run_headless(args));
    }
    // What a finished or abandoned update left, and the file associations of a bundled build.
    std::thread::spawn(|| {
        update::clean_leftovers();
        shell::register();
    });
    let app = gpui_platform::application().with_assets(assets::Assets);
    // Files opened from the OS arrive here; the app routes them once it runs.
    let (tx, rx) = futures::channel::mpsc::unbounded::<Vec<String>>();
    app.on_open_urls(move |urls| {
        let _ = tx.unbounded_send(urls);
    });
    app.run(|cx: &mut App| {
        gpui_component::init(cx);
        studio::init(cx);
        let studio = studio::open_window(cli.path, cx);
        if let Some(studio) = studio {
            if let Some(w) = cx.windows().first().copied() {
                driver::start(w, studio, cx);
            }
        }
        cx.spawn(async move |cx| {
            use futures::StreamExt;
            let mut rx = rx;
            while let Some(urls) = rx.next().await {
                cx.update(|cx| studio::open_urls(urls, cx));
            }
        })
        .detach();
        cx.activate(true);
    });
}
