//! Plugins: small programs that act on the selection or the whole library. Each plugin is a
//! folder with a `plugin.json`:
//!
//! ```json
//! { "name": "Copy as Markdown", "description": "…", "run": "powershell",
//!   "args": ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", "main.ps1"],
//!   "for": "items", "toast": true }
//! ```
//!
//! Kept runs `run` with `args` in the plugin's folder, without a console window, and passes the
//! selected items as JSON on stdin (the same objects the API returns) plus `KEPT_API`,
//! `KEPT_LIBRARY`, `KEPT_ITEMS` (ids, comma-separated) and `KEPT_FILES` (paths, one per line).
//! A plugin changes the library through the local API. With `"toast": true` the last line it
//! prints is shown in the window.
//!
//! On a Mac, a `"mac": { "run": "osascript", "args": ["-l", "JavaScript", "main.js"] }` entry
//! takes the place of `run` and `args`; a plugin with only a PowerShell version isn't listed.
//!
//! Plugins live in `plugins\` beside `kept.exe` (the ones Kept ships; in `Kept.app/Contents/
//! Resources/plugins` on a Mac) and in Kept's settings folder under `plugins` (your own).

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use serde_json::Value;

use crate::library::Store;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scope {
    /// Acts on the selected items.
    Items,
    /// Acts on the library; needs no selection.
    Library,
}

#[derive(Clone, Debug)]
pub struct Plugin {
    /// The folder name, unique among plugins.
    pub id: String,
    pub name: String,
    pub description: String,
    pub dir: PathBuf,
    pub run: String,
    pub args: Vec<String>,
    pub scope: Scope,
    pub toast: bool,
}

/// Where plugins are looked for, the user's own folder first.
pub fn dirs() -> Vec<PathBuf> {
    let mut v = vec![user_dir()];
    if let Some(exe) = std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.join("plugins"))) {
        v.push(exe);
    }
    if let Some(app) = crate::install::app_bundle() {
        v.push(app.join("Contents").join("Resources").join("plugins"));
    }
    // A development build runs from target\…; use the repository's plugins too.
    if cfg!(debug_assertions) {
        v.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("plugins"));
    }
    v
}

pub fn user_dir() -> PathBuf {
    crate::settings::config_dir().join("plugins")
}

pub fn list() -> Vec<Plugin> {
    let mut out: Vec<Plugin> = Vec::new();
    for d in dirs() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        let mut dirs: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.is_dir()).collect();
        dirs.sort();
        for dir in dirs {
            let id = dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            if out.iter().any(|p| p.id == id) {
                continue; // the user's copy wins
            }
            let Some(m) = std::fs::read(dir.join("plugin.json")).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else {
                continue;
            };
            // The Mac's own way to run it, when the plugin has one.
            let m_run = if crate::os::MAC && m["mac"].is_object() { &m["mac"] } else { &m };
            let Some(run) = m_run["run"].as_str().filter(|r| !r.trim().is_empty()) else { continue };
            if crate::os::MAC && run.eq_ignore_ascii_case("powershell") {
                continue;
            }
            out.push(Plugin {
                id: id.clone(),
                name: m["name"].as_str().unwrap_or(&id).to_string(),
                description: m["description"].as_str().unwrap_or("").to_string(),
                run: run.to_string(),
                args: m_run["args"].as_array().into_iter().flatten().filter_map(|a| a.as_str().map(str::to_string)).collect(),
                scope: if m["for"].as_str() == Some("library") { Scope::Library } else { Scope::Items },
                toast: m["toast"].as_bool().unwrap_or(true),
                dir,
            });
        }
    }
    out
}

/// Run a plugin on `ids` and wait for it. Returns the line to show, if any.
pub fn run(p: &Plugin, store: &Store, ids: &[String]) -> Result<Option<String>, String> {
    let (items, files, root) = {
        let lib = store.lock();
        let items: Vec<Value> = ids.iter().filter_map(|id| lib.get(id)).map(|it| lib.public_item(it)).collect();
        let files: Vec<String> = ids.iter().filter_map(|id| lib.get(id)).filter_map(|it| lib.file_path(it)).map(|p| p.to_string_lossy().to_string()).collect();
        (items, files, lib.root.clone())
    };
    let port = crate::server::port();
    let mut cmd = Command::new(&p.run);
    cmd.args(&p.args)
        .current_dir(&p.dir)
        .env("KEPT_API", if port > 0 { format!("http://127.0.0.1:{port}/api") } else { String::new() })
        .env("KEPT_LIBRARY", &root)
        .env("KEPT_ITEMS", ids.join(","))
        .env("KEPT_FILES", files.join("\n"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = cmd.spawn().map_err(|e| format!("{} couldn't start: {e}", p.name))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(&serde_json::to_vec(&items).unwrap_or_default());
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    let last = |b: &[u8]| String::from_utf8_lossy(b).lines().map(str::trim).filter(|l| !l.is_empty()).next_back().map(str::to_string);
    if !out.status.success() {
        return Err(last(&out.stderr).or_else(|| last(&out.stdout)).unwrap_or_else(|| format!("{} failed", p.name)));
    }
    Ok(if p.toast { last(&out.stdout) } else { None })
}
