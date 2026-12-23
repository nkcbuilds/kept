//! Kept: a native visual-inspiration library for Windows, built on Rune.
//!
//! `kept` opens the app; `kept --hidden` starts it in the tray (how Windows starts it at sign-in);
//! `kept mcp` runs the MCP server for agents on stdio; `kept serve` runs the local API (for the
//! browser extension and agents) without a window or tray icon.

#![forbid(unsafe_code)]
// Release builds open no console window. `kept mcp` still works: the agent that starts it
// hands it pipes for stdin and stdout.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod filter;
mod library;
mod mcp;
mod media;
mod model;
mod net;
mod ops;
mod server;
mod settings;
mod tray;
mod ui;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("mcp") => mcp::run(),
        Some("serve") => serve(),
        Some("--version" | "-V") => println!("kept {}", env!("CARGO_PKG_VERSION")),
        _ => ui::run(),
    }
}

/// Headless mode: the local API and media workers, no window. Stops on Ctrl+C.
fn serve() {
    let store = ui::open_store();
    store.start_saver();
    media::start(&store);
    server::start(store.clone());
    let port = server::port();
    if port == 0 {
        std::process::exit(1);
    }
    eprintln!("kept: serving {} on http://127.0.0.1:{port}/api", store.root().display());
    loop {
        std::thread::sleep(std::time::Duration::from_secs(2));
        store.save_now();
    }
}
