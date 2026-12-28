//! What Kept says and where it looks differs between Windows and macOS: shortcut names
//! (Ctrl+F or ⌘F), the file manager, where its own files and other programs live. Everything
//! platform-dependent that isn't a whole module of its own (`winocr`, `macos`…) is here.

use std::path::PathBuf;

/// Whether this is the macOS build.
pub const MAC: bool = cfg!(target_os = "macos");

/// The person's home folder.
pub fn home() -> PathBuf {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| ".".into())
}

/// Where Kept keeps its settings: `%APPDATA%\Kept` (roaming) on Windows,
/// `~/Library/Application Support/Kept` on a Mac.
pub fn config_base() -> PathBuf {
    if MAC {
        return home().join("Library").join("Application Support").join("Kept");
    }
    std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| home().join(".config")).join("Kept")
}

/// Where Kept keeps things it can fetch again (its tools): `%LOCALAPPDATA%\Kept` on Windows,
/// the same folder as the settings on a Mac.
pub fn data_base() -> PathBuf {
    if MAC {
        return config_base();
    }
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("Kept")
}

/// A program's file name: `ffmpeg.exe` on Windows, `ffmpeg` elsewhere.
pub fn exe(name: &str) -> String {
    if cfg!(windows) { format!("{name}.exe") } else { name.to_string() }
}

/// What the file manager is called.
pub fn file_manager() -> &'static str {
    if MAC { "Finder" } else { "Explorer" }
}

/// Where API keys are kept, as a person would name it.
pub fn key_store() -> &'static str {
    if MAC { "your Mac's Keychain" } else { "Windows Credential Manager" }
}

/// Where Kept's icon sits while its window is closed.
pub fn tray_place() -> &'static str {
    if MAC { "the menu bar" } else { "the notification area" }
}

/// The tray, in a short label.
pub fn tray_word() -> &'static str {
    if MAC { "menu bar" } else { "tray" }
}

/// Starting with the system, in the words of a menu item.
pub fn start_at_login() -> &'static str {
    if MAC { "Open at Login" } else { "Start with Windows" }
}

/// Shortcuts written the Windows way ("Ctrl+Shift+N", "Alt+right-click", "Ctrl+wheel") as
/// this platform writes them: "⇧⌘N", "⌥-right-click", "⌘-scroll" on a Mac. Anything else in
/// the text stays as it is.
pub fn keys(text: &str) -> String {
    if !MAC {
        return text.to_string();
    }
    mac_keys(text)
}

fn mac_keys(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    'outer: while !rest.is_empty() {
        // A run of modifiers at a word start: Ctrl+, Alt+, Shift+ (also "Ctrl + ").
        let at_word = out.chars().last().is_none_or(|c| !c.is_alphanumeric());
        if at_word {
            let (mut ctrl, mut alt, mut shift) = (false, false, false);
            let mut r = rest;
            loop {
                let mut hit = false;
                for (name, flag) in [("Ctrl", &mut ctrl), ("Alt", &mut alt), ("Shift", &mut shift)] {
                    for sep in ["+", " + "] {
                        if let Some(after) = r.strip_prefix(name).and_then(|a| a.strip_prefix(sep)) {
                            *flag = true;
                            r = after;
                            hit = true;
                        }
                    }
                }
                if !hit {
                    break;
                }
            }
            if ctrl || alt || shift {
                // Mac order: ⌥ ⇧ ⌘.
                let mods = format!("{}{}{}", if alt { "\u{2325}" } else { "" }, if shift { "\u{21e7}" } else { "" }, if ctrl { "\u{2318}" } else { "" });
                // A pointer action after the modifiers reads "⌘-scroll", a key reads "⌘F".
                for (word, mac) in [("wheel", "scroll"), ("right-click", "right-click"), ("click", "click"), ("drag", "drag")] {
                    if let Some(after) = r.strip_prefix(word) {
                        out.push_str(&mods);
                        out.push('-');
                        out.push_str(mac);
                        rest = after;
                        continue 'outer;
                    }
                }
                out.push_str(&mods);
                rest = r;
                continue;
            }
        }
        let c = rest.chars().next().unwrap_or_default();
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// A global shortcut as Rune spells it ("ctrl+alt+a") the way this platform writes it:
/// "Ctrl+Alt+A" on Windows, "⌃⌥A" on a Mac (where `ctrl` is the Control key).
pub fn global_keys(accel: &str) -> String {
    let parts: Vec<&str> = accel.split('+').collect();
    let cap = |p: &str| {
        let mut c = p.chars();
        c.next().map(|f| f.to_uppercase().chain(c).collect::<String>()).unwrap_or_default()
    };
    if !MAC {
        return parts.iter().map(|p| cap(p)).collect::<Vec<_>>().join("+");
    }
    let has = |m: &str| parts.iter().any(|p| p.eq_ignore_ascii_case(m));
    let key = parts.iter().rev().find(|p| !["ctrl", "alt", "shift", "super", "cmd"].contains(&p.to_ascii_lowercase().as_str())).map(|p| cap(p)).unwrap_or_default();
    format!(
        "{}{}{}{}{key}",
        if has("ctrl") { "\u{2303}" } else { "" },
        if has("alt") { "\u{2325}" } else { "" },
        if has("shift") { "\u{21e7}" } else { "" },
        if has("super") || has("cmd") { "\u{2318}" } else { "" },
    )
}

/// Folders where command-line programs live on a Mac but that a Mac app opened from the Finder
/// doesn't have on its PATH (it gets only `/usr/bin:/bin:/usr/sbin:/sbin`): Homebrew, the
/// Claude Code installer's `~/.local/bin`, npm, bun, volta, nvm, cargo.
#[cfg(not(windows))]
fn extra_bin_dirs() -> Vec<PathBuf> {
    let h = home();
    let mut dirs: Vec<PathBuf> = vec![
        "/opt/homebrew/bin".into(),
        "/opt/homebrew/sbin".into(),
        "/usr/local/bin".into(),
        h.join(".local/bin"),
        h.join(".npm-global/bin"),
        h.join(".bun/bin"),
        h.join(".volta/bin"),
        h.join(".cargo/bin"),
        h.join("Library/pnpm"),
    ];
    // nvm: the newest installed Node.
    if let Ok(rd) = std::fs::read_dir(h.join(".nvm/versions/node")) {
        let mut versions: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        versions.sort_by_key(|p| {
            p.file_name().map(|n| n.to_string_lossy().trim_start_matches('v').split('.').map(|x| x.parse::<u32>().unwrap_or(0)).collect::<Vec<_>>()).unwrap_or_default()
        });
        if let Some(v) = versions.pop() {
            dirs.push(v.join("bin"));
        }
    }
    dirs
}

/// Put the usual program folders on PATH, so the tools and AI command lines Kept starts (and
/// what they start, such as `node`) are found however Kept was opened. Call it first thing in
/// `main`, before any thread starts.
#[allow(unsafe_code)]
pub fn fix_path() {
    #[cfg(not(windows))]
    {
        let current = std::env::var_os("PATH").unwrap_or_default();
        let mut paths: Vec<PathBuf> = std::env::split_paths(&current).collect();
        for d in extra_bin_dirs() {
            if d.is_dir() && !paths.contains(&d) {
                paths.push(d);
            }
        }
        if let Ok(joined) = std::env::join_paths(paths) {
            // SAFETY: called at the start of main, before Kept starts any thread.
            unsafe { std::env::set_var("PATH", joined) };
        }
    }
}

/// A program on PATH (with the folders [`fix_path`] adds), without starting a shell.
pub fn which(name: &str) -> Option<PathBuf> {
    let file = exe(name);
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|d| d.join(&file)).find(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    #[test]
    fn mac_shortcut_names() {
        let k = super::mac_keys;
        assert_eq!(k("Search (Ctrl+F)"), "Search (\u{2318}F)");
        assert_eq!(k("New collection (Ctrl+Shift+N)"), "New collection (\u{21e7}\u{2318}N)");
        assert_eq!(k("Thumbnail size (Ctrl + wheel)"), "Thumbnail size (\u{2318}-scroll)");
        assert_eq!(k("Alt+right-click  Save"), "\u{2325}-right-click  Save");
        assert_eq!(k("Alt+Shift+K  Popup"), "\u{2325}\u{21e7}K  Popup");
        assert_eq!(k("Ctrl+\\  Sidebar"), "\u{2318}\\  Sidebar");
        assert_eq!(k("paste (Ctrl+V) images"), "paste (\u{2318}V) images");
        // Only at the start of a word, and plain words stay.
        assert_eq!(k("MyCtrl+X and Shift"), "MyCtrl+X and Shift");
    }
}
