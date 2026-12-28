//! Kept: a native visual-inspiration library for Windows, built on Rune.
//!
//! `kept` opens the app; `kept --hidden` starts it in the tray (how Windows starts it at sign-in);
//! `kept mcp` runs the MCP server for agents on stdio; `kept serve` runs the local API (for the
//! browser extension and agents) without a window or tray icon. `kept install` and
//! `kept uninstall` add Kept to (or take it from) this Windows account, and so does opening
//! kept.exe under the name `Kept-Setup.exe`; `kept import-eagle
//! <path>` brings in an Eagle library.

#![deny(unsafe_code)]
// Release builds open no console window. `kept mcp` still works: the agent that starts it
// hands it pipes for stdin and stdout.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ai;
mod filter;
mod import;
mod install;
mod library;
mod mcp;
mod media;
mod model;
mod model3d;
mod net;
mod os;
mod ops;
mod plugins;
mod psdread;
#[allow(unsafe_code)]
mod secret;
mod upgrade;
mod tools;
mod server;
mod settings;
mod tray;
mod ui;
#[cfg(windows)]
#[allow(unsafe_code)]
mod wincapture;
#[cfg(windows)]
#[allow(unsafe_code)]
mod winmedia;
#[cfg(windows)]
#[allow(unsafe_code)]
mod winshell;
#[cfg(windows)]
#[allow(unsafe_code)]
mod wicimage;
#[cfg(windows)]
mod winocr;
#[cfg(windows)]
#[allow(unsafe_code)]
mod winwindow;
#[cfg(target_os = "macos")]
mod macos;

// The screen and the clipboard, for the capture shortcuts.
#[cfg(target_os = "macos")]
use macos::capture;
#[cfg(windows)]
use wincapture as capture;

fn main() {
    os::fix_path();
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("mcp") => mcp::run(),
        Some("serve") => serve(),
        Some("pack-extension") => {
            let out = args.get(2).map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from("dist"));
            match install::pack_extensions(&out) {
                Ok(zips) => zips.iter().for_each(|z| println!("{}", z.display())),
                Err(e) => {
                    eprintln!("Couldn't pack the extension: {e}");
                    std::process::exit(1);
                }
            }
        }
        Some("--version" | "-V") => println!("kept {}", env!("CARGO_PKG_VERSION")),
        Some("install") => match install::install() {
            Ok(exe) => {
                // Start the installed copy (unless this is it) and say where it went.
                if !install::is_installed_copy() && !args.iter().any(|a| a == "--quiet") {
                    let _ = std::process::Command::new(&exe).spawn();
                }
                println!("Kept is installed in {}", exe.parent().map(|p| p.display().to_string()).unwrap_or_default());
            }
            Err(e) => {
                eprintln!("kept: install failed: {e}");
                std::process::exit(1);
            }
        },
        Some("uninstall") => {
            if let Err(e) = install::uninstall() {
                eprintln!("kept: uninstall failed: {e}");
                std::process::exit(1);
            }
            println!("Kept is uninstalled. Your libraries are where they were.");
        }
        Some("update") => match install::check() {
            Ok(Some(rel)) => {
                println!("Installing Kept {}...", rel.version);
                match install::apply(&rel) {
                    Ok(()) => println!("Kept {} is installed. Restart Kept to use it.", rel.version),
                    Err(e) => {
                        eprintln!("kept: update failed: {e}");
                        std::process::exit(1);
                    }
                }
            }
            Ok(None) => println!("Kept {} is up to date.", env!("CARGO_PKG_VERSION")),
            Err(e) => {
                eprintln!("kept: {e}");
                std::process::exit(1);
            }
        },
        Some("capture") => capture_cli(args.get(2).map(String::as_str).unwrap_or("")),
        Some("import-eagle") => {
            let Some(dir) = args.get(2) else {
                eprintln!("usage: kept import-eagle <path to .library>");
                std::process::exit(2);
            };
            if running_api().is_some() {
                // Two writers on one library.json would lose one side's changes.
                eprintln!("kept: Kept is open. Use Add > Import an Eagle library in the app, or quit Kept and run this again.");
                std::process::exit(1);
            }
            let store = ui::open_store();
            match import::import_eagle(&store, std::path::Path::new(dir), |n, t| {
                if t > 0 && (n % 50 == 0 || n == t) {
                    eprintln!("{n}/{t}");
                }
            }) {
                Ok(r) => {
                    store.save_now();
                    println!("{}", r.summary());
                }
                Err(e) => {
                    eprintln!("kept: {e}");
                    std::process::exit(1);
                }
            }
        }
        #[cfg(windows)]
        None if install::is_setup_exe() => setup(),
        #[cfg(windows)]
        None if !install::is_installed_copy() && !install::is_dev_build() => adopt(),
        _ => ui::run(),
    }
}

/// Kept-Setup.exe: install Kept for this account and open it, or say what went wrong.
#[cfg(windows)]
fn setup() {
    let version = env!("CARGO_PKG_VERSION");
    let was_running = install::installed_is_running();
    match install::install() {
        Ok(_) if was_running => winshell::message(
            "Kept",
            &format!("Kept {version} is installed.\n\nKept is still open, so quit it from its tray icon and open it again to use the new version."),
            false,
        ),
        Ok(exe) => {
            if let Err(e) = std::process::Command::new(&exe).spawn() {
                winshell::message("Kept", &format!("Kept {version} is installed, but it couldn't be opened: {e}\n\nOpen it from the Start menu."), true);
            }
        }
        Err(e) => winshell::message("Kept Setup", &format!("Kept couldn't be installed.\n\n{e}"), true),
    }
}

/// Kept opened from anywhere but its install folder (an unzipped download, a copy on the
/// desktop) installs itself and opens the installed copy, as Kept-Setup.exe does. A newer or
/// already running installed Kept is opened instead of being replaced.
#[cfg(windows)]
fn adopt() {
    let installed = install::install_dir().join("kept.exe");
    let theirs = install::installed_version().filter(|_| installed.is_file());
    // The installed Kept is this version or newer: open it (a running one comes to the front).
    if theirs.as_deref().is_some_and(|v| !install::newer(env!("CARGO_PKG_VERSION"), v)) {
        if let Err(e) = std::process::Command::new(&installed).spawn() {
            winshell::message("Kept", &format!("Kept couldn't be opened: {e}"), true);
        }
        return;
    }
    setup();
}

/// The local API of a Kept that's running on this machine's library, if one is.
fn running_api() -> Option<String> {
    let want = settings::Settings::load().library_path();
    let want = std::fs::canonicalize(&want).unwrap_or(want);
    (server::DEFAULT_PORT..server::DEFAULT_PORT + 5).find_map(|p| {
        let api = format!("http://127.0.0.1:{p}/api");
        let v: serde_json::Value = ureq::get(&format!("{api}/ping")).timeout(std::time::Duration::from_millis(400)).call().ok()?.into_json().ok()?;
        let path = std::path::PathBuf::from(v["libraryPath"].as_str()?);
        (std::fs::canonicalize(&path).unwrap_or(path) == want).then_some(api)
    })
}

/// `kept capture screen|clipboard`: save the whole screen or the clipboard's image to the
/// library, through the running app when there is one (so it shows up at once), otherwise
/// straight into the library. Handy to bind to another hotkey tool.
fn capture_cli(what: &str) {
    #[cfg(any(windows, target_os = "macos"))]
    let img = match what {
        "screen" => capture::capture_screen(),
        "clipboard" => capture::clipboard_image(),
        _ => {
            eprintln!("usage: kept capture screen|clipboard");
            std::process::exit(2);
        }
    };
    #[cfg(not(any(windows, target_os = "macos")))]
    let img: Option<image::RgbaImage> = {
        let _ = what;
        eprintln!("kept: capture needs Windows or macOS");
        std::process::exit(1);
    };
    let Some(img) = img else {
        eprintln!("kept: {}", if what == "screen" { "couldn't capture the screen" } else { "there's no image on the clipboard" });
        std::process::exit(1);
    };
    let name = format!("{} {}.png", if what == "screen" { "Screenshot" } else { "Clipboard" }, library::short_date(library::now_ms()));
    let mut png = Vec::new();
    if let Err(e) = image::DynamicImage::ImageRgba8(img).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png) {
        eprintln!("kept: {e}");
        std::process::exit(1);
    }
    if let Some(api) = running_api() {
        // A folder of its own, so the file (and the item) keep the clean name.
        let dir = std::env::temp_dir().join(format!("kept-capture-{}", std::process::id()));
        let tmp = dir.join(&name);
        let sent = std::fs::create_dir_all(&dir).is_ok()
            && std::fs::write(&tmp, &png).is_ok()
            && ureq::post(&format!("{api}/import")).send_json(serde_json::json!({ "paths": [tmp.to_string_lossy()], "allowDuplicate": true })).is_ok();
        let _ = std::fs::remove_dir_all(&dir);
        if sent {
            println!("Saved {name}");
            return;
        }
    }
    let store = ui::open_store();
    let opts = library::AddOpts { allow_duplicate: true, origin: "capture".into(), ..Default::default() };
    match store.add_bytes(&png, Some(&name), Some("image/png"), &opts) {
        Ok(_) => {
            store.save_now();
            println!("Saved {name}");
        }
        Err(e) => {
            eprintln!("kept: {e}");
            std::process::exit(1);
        }
    }
}

/// Headless mode: the local API and media workers, no window. Stops on Ctrl+C.
fn serve() {
    ai::configure(&settings::Settings::load().ai);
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
