//! Installing, uninstalling and updating Kept, per user and without admin rights.
//!
//! `kept install` copies Kept (with the browser extension and plugins bundled inside it) into
//! `%LOCALAPPDATA%\Programs\Kept`, adds it to the Start menu and to Settings › Apps, and starts
//! the installed copy. A copy of kept.exe named `Kept-Setup.exe` does the same when it's opened. `kept uninstall` takes all of that away again; libraries are never
//! touched. Updates come from the GitHub releases of the Kept repository: a release's
//! `Kept-<version>-windows-x64.zip` replaces the installed files, and the next start runs it.
//!
//! On a Mac, Kept is `Kept.app`, installed by dragging it to Applications and removed by moving
//! it to the Bin. Updates come from `Kept-<version>-macos-arm64.zip`, whose Kept.app takes the
//! place of the running one.

use std::path::{Path, PathBuf};
use std::process::Command;

pub const REPO: &str = "nkcbuilds/kept";
#[cfg(windows)]
const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Kept";

pub fn install_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("Programs").join("Kept")
}

fn start_menu_link() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join(r"Microsoft\Windows\Start Menu\Programs\Kept.lnk")
}

fn exe_dir() -> PathBuf {
    std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)).unwrap_or_default()
}

/// The Kept.app this copy runs from (macOS).
pub fn app_bundle() -> Option<PathBuf> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    exe.ancestors().find(|p| p.extension().is_some_and(|e| e == "app")).map(Path::to_path_buf)
}

/// Whether this copy of Kept is the installed one (on a Mac: any Kept.app).
pub fn is_installed_copy() -> bool {
    if cfg!(target_os = "macos") {
        return app_bundle().is_some();
    }
    let a = std::fs::canonicalize(exe_dir()).ok();
    let b = std::fs::canonicalize(install_dir()).ok();
    a.is_some() && a == b
}

/// A build straight out of Cargo (`…target\release\kept.exe`, or with `KEPT_DEV` set): it runs
/// where it is, never installs itself and never updates itself.
pub fn is_dev_build() -> bool {
    if std::env::var_os("KEPT_DEV").is_some() {
        return true;
    }
    is_cargo_output(&exe_dir())
}

/// `…\target\release` or `…\target\debug` (or a target folder with a prefix, `my-target`).
fn is_cargo_output(dir: &Path) -> bool {
    let name = |p: Option<&Path>| p.and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let profile = name(Some(dir));
    (profile == "release" || profile == "debug") && name(dir.parent()).ends_with("target")
}

/// The version of Kept installed for this account, from its entry in Settings › Apps.
#[cfg(windows)]
pub fn installed_version() -> Option<String> {
    let key = windows_registry::CURRENT_USER.open(UNINSTALL_KEY).ok()?;
    key.get_string("DisplayVersion").ok().filter(|v| !v.is_empty())
}

/// Copy `src` (a file or folder) to `dst`, replacing what's there.
fn copy_tree(src: &Path, dst: &Path) -> std::io::Result<()> {
    if src.is_dir() {
        std::fs::create_dir_all(dst)?;
        for e in std::fs::read_dir(src)? {
            let e = e?;
            copy_tree(&e.path(), &dst.join(e.file_name()))?;
        }
        Ok(())
    } else {
        std::fs::copy(src, dst).map(|_| ())
    }
}

/// Install from the folder this exe runs in (an unzipped release or a build).
pub fn install() -> Result<PathBuf, String> {
    if cfg!(target_os = "macos") {
        return Err("On a Mac, drag Kept.app into your Applications folder.".into());
    }
    let from = exe_dir();
    let to = install_dir();
    std::fs::create_dir_all(&to).map_err(|e| e.to_string())?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    if !is_installed_copy() {
        // A running installed copy can't be overwritten, but it can be moved aside.
        let target = to.join("kept.exe");
        if target.exists() {
            let _ = std::fs::remove_file(to.join("kept.old.exe"));
            let _ = std::fs::rename(&target, to.join("kept.old.exe"));
        }
        std::fs::copy(&exe, &target).map_err(|e| format!("couldn't copy kept.exe: {e}"))?;
        unblock(&target);
        write_bundle(&to)?;
        for extra in ["README.md", "LICENSE"] {
            let src = from.join(extra);
            if src.is_file() {
                let _ = std::fs::copy(&src, to.join(extra));
            }
        }
    }
    let target = to.join("kept.exe");
    shortcut(&start_menu_link(), &target)?;
    register_uninstall(&target)?;
    Ok(target)
}

mod bundle {
    include!(concat!(env!("OUT_DIR"), "/bundle.rs"));
}

/// Write the browser extension and the built-in plugins that are bundled in kept.exe into `to`,
/// replacing older copies.
fn write_bundle(to: &Path) -> Result<(), String> {
    for dir in ["extension", "plugins"] {
        let _ = std::fs::remove_dir_all(to.join(dir));
    }
    for (rel, bytes) in bundle::FILES {
        let dst = to.join(rel);
        if let Some(p) = dst.parent() {
            std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        std::fs::write(&dst, bytes).map_err(|e| format!("couldn't write {rel}: {e}"))?;
    }
    Ok(())
}

/// The add-on's id on Firefox; it can never change once Kept is on addons.mozilla.org.
pub const FIREFOX_ID: &str = "kept-extension@nkcbuilds.github.io";

/// Firefox's manifest, made from the one Chrome, Edge and Opera use: Firefox runs the
/// background as a page that loads its scripts in order (it has no service workers for
/// extensions), and wants an id and a statement on data collection.
pub fn firefox_manifest(chromium: &[u8]) -> Result<Vec<u8>, String> {
    let mut m: serde_json::Value = serde_json::from_slice(chromium).map_err(|e| e.to_string())?;
    let o = m.as_object_mut().ok_or("manifest.json isn't an object")?;
    o.insert("background".into(), serde_json::json!({ "scripts": ["quality.js", "background.js"] }));
    o.insert(
        "browser_specific_settings".into(),
        serde_json::json!({ "gecko": { "id": FIREFOX_ID, "strict_min_version": "140.0", "data_collection_permissions": { "required": ["none"] } } }),
    );
    serde_json::to_vec_pretty(&m).map_err(|e| e.to_string())
}

/// The bundled extension's files for a browser: `firefox` swaps in Firefox's manifest.
fn extension_files(firefox: bool) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut out = Vec::new();
    for (rel, bytes) in bundle::FILES {
        let Some(rel) = rel.strip_prefix("extension/") else { continue };
        let bytes = if firefox && rel == "manifest.json" { firefox_manifest(bytes)? } else { bytes.to_vec() };
        out.push((rel.to_string(), bytes));
    }
    Ok(out)
}

/// The extension for Firefox as a folder, to load with about:debugging › Load Temporary
/// Add-on. Written next to Kept's tools (and rewritten when Kept changes).
pub fn firefox_extension_path() -> PathBuf {
    crate::tools::dir().parent().map(Path::to_path_buf).unwrap_or_else(std::env::temp_dir).join("extension-firefox")
}

pub fn firefox_extension_dir() -> Result<PathBuf, String> {
    let dir = firefox_extension_path();
    write_extension(&dir, true)?;
    Ok(dir)
}

/// `kept pack-extension <folder>`: the zips the browser stores take, one for Edge and Opera
/// (and Chrome) and one for Firefox, with forward slashes in their paths as the stores require.
pub fn pack_extensions(out: &Path) -> Result<Vec<PathBuf>, String> {
    use std::io::Write;
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let manifest = extension_files(false)?.into_iter().find(|(r, _)| r == "manifest.json").map(|(_, b)| b).ok_or("no manifest.json")?;
    let version = serde_json::from_slice::<serde_json::Value>(&manifest).ok().and_then(|v| v["version"].as_str().map(str::to_string)).ok_or("no version in manifest.json")?;
    let mut made = Vec::new();
    for (firefox, name) in [(false, format!("Kept-extension-{version}.zip")), (true, format!("Kept-extension-{version}-firefox.zip"))] {
        let path = out.join(name);
        let mut z = zip::ZipWriter::new(std::fs::File::create(&path).map_err(|e| e.to_string())?);
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        let mut files = extension_files(firefox)?;
        files.sort_by(|a, b| a.0.cmp(&b.0));
        for (rel, bytes) in files {
            z.start_file(rel.replace('\\', "/"), opts).map_err(|e| e.to_string())?;
            z.write_all(&bytes).map_err(|e| e.to_string())?;
        }
        z.finish().map_err(|e| e.to_string())?;
        made.push(path);
    }
    Ok(made)
}

/// Drop the "downloaded from the internet" mark that copying keeps, so Windows doesn't warn
/// every time the installed Kept starts.
fn unblock(file: &Path) {
    let _ = std::fs::remove_file(format!("{}:Zone.Identifier", file.display()));
}

/// Whether this exe is the downloaded installer (`Kept-Setup.exe`, or a renamed copy such as
/// `Kept-Setup (1).exe`) rather than Kept itself.
#[cfg(windows)]
pub fn is_setup_exe() -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|e| e.file_stem().map(|s| s.to_string_lossy().to_lowercase()))
        .is_some_and(|s| s.contains("setup"))
        && !is_installed_copy()
}

/// A Start menu shortcut.
fn shortcut(link: &Path, target: &Path) -> Result<(), String> {
    if let Some(p) = link.parent() {
        let _ = std::fs::create_dir_all(p);
    }
    #[cfg(windows)]
    return crate::winshell::shortcut(link, target, "Kept, your visual library").map_err(|e| format!("couldn't add Kept to the Start menu: {e}"));
    #[cfg(not(windows))]
    {
        let _ = target;
        Ok(())
    }
}

/// Whether the installed Kept is running (Windows won't let a running exe be opened for writing).
#[cfg(windows)]
pub fn installed_is_running() -> bool {
    let exe = install_dir().join("kept.exe");
    exe.is_file() && std::fs::OpenOptions::new().write(true).open(&exe).is_err()
}

#[cfg(not(windows))]
fn register_uninstall(_exe: &Path) -> Result<(), String> {
    Ok(())
}

#[cfg(windows)]
fn register_uninstall(exe: &Path) -> Result<(), String> {
    let key = windows_registry::CURRENT_USER.create(UNINSTALL_KEY).map_err(|e| e.to_string())?;
    let exe_s = exe.to_string_lossy().to_string();
    let dir = exe.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
    let size_kb = std::fs::metadata(exe).map(|m| (m.len() / 1024) as u32).unwrap_or(0);
    let set = |k: &str, v: &str| key.set_string(k, v).map_err(|e| e.to_string());
    set("DisplayName", "Kept")?;
    set("DisplayVersion", env!("CARGO_PKG_VERSION"))?;
    set("Publisher", "Kept")?;
    set("DisplayIcon", &format!("{exe_s},0"))?;
    set("InstallLocation", &dir)?;
    set("UninstallString", &format!("\"{exe_s}\" uninstall"))?;
    set("QuietUninstallString", &format!("\"{exe_s}\" uninstall --quiet"))?;
    set("URLInfoAbout", &format!("https://github.com/{REPO}"))?;
    key.set_u32("NoModify", 1).map_err(|e| e.to_string())?;
    key.set_u32("NoRepair", 1).map_err(|e| e.to_string())?;
    key.set_u32("EstimatedSize", size_kb).map_err(|e| e.to_string())?;
    Ok(())
}

/// Remove the Start menu entry, the Apps entry, starting with Windows, and the installed files
/// (after this process exits). Libraries and settings stay.
pub fn uninstall() -> Result<(), String> {
    if cfg!(target_os = "macos") {
        return Err("On a Mac, move Kept.app to the Bin. Your libraries stay where they are.".into());
    }
    let _ = std::fs::remove_file(start_menu_link());
    #[cfg(windows)]
    let _ = windows_registry::CURRENT_USER.remove_tree(UNINSTALL_KEY);
    let _ = crate::tray::set_starts_with_windows(false);
    let dir = install_dir();
    if dir.exists() {
        // The running exe can't delete itself: a hidden shell waits for it to exit.
        shell_later(&format!("rmdir /s /q \"{}\"", dir.display())).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Clear what an update left behind.
pub fn cleanup_after_update() {
    let _ = std::fs::remove_file(exe_dir().join("kept.old.exe"));
    // On a Mac, the folder the update was unpacked in, with the old Kept.app inside it.
    if let Some(parent) = app_bundle().as_deref().and_then(Path::parent)
        && let Ok(rd) = std::fs::read_dir(parent)
    {
        for e in rd.flatten() {
            if e.file_name().to_string_lossy().starts_with(".Kept-update-") {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }
}

/// The browser extension as a folder to load unpacked, outside Kept (Chrome's folder picker
/// can't reach into an app bundle): `~/Library/Application Support/Kept/extension` on a Mac,
/// written again whenever Kept changes.
pub fn chromium_extension_dir() -> Result<PathBuf, String> {
    let dir = crate::os::data_base().join("extension");
    write_extension(&dir, false)?;
    Ok(dir)
}

fn write_extension(dir: &Path, firefox: bool) -> Result<(), String> {
    let files = extension_files(firefox)?;
    let stamp = dir.join(".kept-version");
    let version = format!("{}-{}", env!("CARGO_PKG_VERSION"), files.iter().map(|(_, b)| b.len()).sum::<usize>());
    if std::fs::read_to_string(&stamp).ok().as_deref() != Some(version.as_str()) {
        let _ = std::fs::remove_dir_all(dir);
        for (rel, bytes) in &files {
            let dst = dir.join(rel);
            if let Some(p) = dst.parent() {
                std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
            }
            std::fs::write(&dst, bytes).map_err(|e| format!("couldn't write {rel}: {e}"))?;
        }
        let _ = std::fs::write(&stamp, version);
    }
    Ok(())
}

/// Run a cmd line a couple of seconds from now, in a hidden shell, once this process has
/// exited (it holds the single-instance lock and its own exe open). The line goes to cmd
/// as is: Rust's argument quoting would turn its quotes into \" and break the paths.
fn shell_later(line: &str) -> std::io::Result<std::process::Child> {
    let mut c = Command::new("cmd");
    let line = format!("/C ping -n 3 127.0.0.1 >nul & {line}");
    #[cfg(windows)]
    crate::winwindow::clean_env(&mut c);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.raw_arg(line);
    }
    #[cfg(not(windows))]
    c.arg(line);
    hide(&mut c);
    c.spawn()
}

fn hide(c: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    #[cfg(not(windows))]
    let _ = c;
}

// Updates -------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct Release {
    pub version: String,
    pub notes: String,
    pub url: String,
    pub asset: Option<String>,
}

fn parse_version(v: &str) -> Vec<u64> {
    let mut n: Vec<u64> = v.trim().trim_start_matches(['v', 'V']).split(['.', '-', '+']).take(3).map(|p| p.parse().unwrap_or(0)).collect();
    n.resize(3, 0); // "0.4" is "0.4.0"
    n
}

pub fn newer(a: &str, b: &str) -> bool {
    parse_version(a) > parse_version(b)
}

/// The latest release on GitHub, when it's newer than this build.
pub fn check() -> Result<Option<Release>, String> {
    // KEPT_UPDATE_FEED points at another release feed in GitHub's format, for testing.
    let feed = std::env::var("KEPT_UPDATE_FEED").unwrap_or_else(|_| format!("https://api.github.com/repos/{REPO}/releases/latest"));
    let r = ureq::get(&feed)
        .set("User-Agent", "Kept-Updater")
        .set("Accept", "application/vnd.github+json")
        .timeout(std::time::Duration::from_secs(15))
        .call();
    let v: serde_json::Value = match r {
        Ok(resp) => resp.into_json().map_err(|e| e.to_string())?,
        Err(ureq::Error::Status(404, _)) => return Ok(None), // no releases yet
        Err(e) => return Err(format!("couldn't reach GitHub: {e}")),
    };
    let tag = v["tag_name"].as_str().unwrap_or("").to_string();
    if tag.is_empty() || !newer(&tag, env!("CARGO_PKG_VERSION")) {
        return Ok(None);
    }
    // Kept-<version>-windows-x64.zip, or Kept-<version>-macos-arm64.zip on a Mac.
    let platform = if cfg!(target_os = "macos") { "macos" } else { "windows" };
    let asset = v["assets"].as_array().into_iter().flatten().find_map(|a| {
        let name = a["name"].as_str()?.to_ascii_lowercase();
        let arch_ok = !cfg!(target_os = "macos") || name.contains(if cfg!(target_arch = "aarch64") { "arm64" } else { "x64" });
        (name.ends_with(".zip") && name.contains(platform) && arch_ok).then(|| a["browser_download_url"].as_str().map(str::to_string)).flatten()
    });
    Ok(Some(Release {
        version: tag.trim_start_matches(['v', 'V']).to_string(),
        notes: v["body"].as_str().unwrap_or("").to_string(),
        url: v["html_url"].as_str().unwrap_or("").to_string(),
        asset,
    }))
}

/// Download a release and put its files in place of this copy's. Kept runs the new version
/// from its next start.
pub fn apply(rel: &Release) -> Result<(), String> {
    apply_with_progress(rel, |_| {})
}

/// [`apply`], telling `progress` how much of the download has arrived (0 to 1) as it goes.
pub fn apply_with_progress(rel: &Release, progress: impl Fn(f32)) -> Result<(), String> {
    if is_dev_build() {
        return Err("Development builds don't update themselves. Install Kept to get updates.".into());
    }
    let url = rel.asset.as_deref().ok_or(if cfg!(target_os = "macos") { "This release has no Mac download." } else { "This release has no Windows download." })?;
    let resp = ureq::get(url).set("User-Agent", "Kept-Updater").timeout(std::time::Duration::from_secs(300)).call().map_err(|e| e.to_string())?;
    let total = resp.header("Content-Length").and_then(|v| v.parse::<u64>().ok()).filter(|&n| n > 0);
    let mut bytes = Vec::with_capacity(total.unwrap_or(0) as usize);
    let mut reader = resp.into_reader();
    let mut buf = vec![0u8; 256 * 1024];
    let mut told = -1i32;
    loop {
        let n = std::io::Read::read(&mut reader, &mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        bytes.extend_from_slice(&buf[..n]);
        if let Some(t) = total {
            let pct = (bytes.len() as f64 * 100.0 / t as f64) as i32;
            if pct != told {
                told = pct;
                progress((pct as f32 / 100.0).min(1.0));
            }
        }
    }
    #[cfg(target_os = "macos")]
    return apply_mac(&bytes, rel);
    #[allow(unreachable_code)]
    let stage = std::env::temp_dir().join(format!("kept-update-{}", rel.version));
    let _ = std::fs::remove_dir_all(&stage);
    std::fs::create_dir_all(&stage).map_err(|e| e.to_string())?;
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
    z.extract(&stage).map_err(|e| e.to_string())?;
    // The zip holds a `Kept` folder (or the files at its top).
    let root = if stage.join("Kept").join("kept.exe").is_file() { stage.join("Kept") } else { stage.clone() };
    let new_exe = root.join("kept.exe");
    if !new_exe.is_file() {
        return Err("The download didn't contain kept.exe.".into());
    }
    let here = exe_dir();
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let old = here.join("kept.old.exe");
    let _ = std::fs::remove_file(&old);
    std::fs::rename(&exe, &old).map_err(|e| format!("couldn't move the running Kept aside: {e}"))?;
    if let Err(e) = std::fs::copy(&new_exe, &exe) {
        let _ = std::fs::rename(&old, &exe);
        return Err(format!("couldn't put the new Kept in place: {e}"));
    }
    unblock(&exe);
    for extra in ["extension", "plugins", "README.md", "LICENSE"] {
        let src = root.join(extra);
        if src.exists() {
            let dst = here.join(extra);
            if src.is_dir() {
                let _ = std::fs::remove_dir_all(&dst);
            }
            let _ = copy_tree(&src, &dst);
        }
    }
    let _ = std::fs::remove_dir_all(&stage);
    if is_installed_copy() {
        let _ = register_uninstall(&exe);
    }
    Ok(())
}

/// A Mac update: the zip's Kept.app takes the running one's place (macOS lets a running app's
/// bundle move; this process keeps running from the old one until it quits). The new one is
/// unpacked beside the old so the swap is a rename, and `ditto` keeps its signature intact.
#[cfg(target_os = "macos")]
fn apply_mac(bytes: &[u8], rel: &Release) -> Result<(), String> {
    let bundle = app_bundle().ok_or("Kept isn't running from Kept.app, so it can't update itself.")?;
    let parent = bundle.parent().ok_or("Kept.app has no folder")?;
    let stage = parent.join(format!(".Kept-update-{}", rel.version));
    let _ = std::fs::remove_dir_all(&stage);
    std::fs::create_dir_all(&stage).map_err(|e| format!("couldn't write next to {}: {e}", bundle.display()))?;
    let zip = stage.join("update.zip");
    std::fs::write(&zip, bytes).map_err(|e| e.to_string())?;
    let unpacked = Command::new("ditto").args(["-x", "-k"]).arg(&zip).arg(&stage).status().is_ok_and(|s| s.success());
    let _ = std::fs::remove_file(&zip);
    let new = stage.join("Kept.app");
    if !unpacked || !new.join("Contents").join("MacOS").join("kept").is_file() {
        let _ = std::fs::remove_dir_all(&stage);
        return Err("The download didn't contain Kept.app.".into());
    }
    let old = stage.join("Kept.old.app");
    std::fs::rename(&bundle, &old).map_err(|e| format!("couldn't move the running Kept aside: {e}"))?;
    if let Err(e) = std::fs::rename(&new, &bundle) {
        let _ = std::fs::rename(&old, &bundle);
        return Err(format!("couldn't put the new Kept in place: {e}"));
    }
    // The old Kept.app (still running) goes when the new one starts (cleanup_after_update).
    Ok(())
}

/// Start the (new) Kept a moment after this one quits (a second Kept would only hand over
/// to this one).
pub fn relaunch() {
    if let Some(bundle) = app_bundle() {
        start_after_exit(&bundle);
        return;
    }
    // `kept.exe` in this folder, not the running file: after an update that one is kept.old.exe.
    start_after_exit(&exe_dir().join("kept.exe"));
}

/// Start the installed copy once this one has quit.
pub fn relaunch_installed() {
    if cfg!(target_os = "macos") {
        return relaunch();
    }
    start_after_exit(&install_dir().join("kept.exe"));
}

/// Start `exe` as soon as this process has exited (up to 30 s), so the new Kept never finds the
/// old one still running and steps aside for it.
fn start_after_exit(exe: &Path) {
    let pid = std::process::id();
    // A Mac: a shell waits for this process to end, then opens Kept.app (or the program).
    if !cfg!(windows) {
        let opener = if exe.extension().is_some_and(|e| e == "app") { "open \"$0\"" } else { "\"$0\" >/dev/null 2>&1 &" };
        let _ = Command::new("/bin/sh").arg("-c").arg(format!("while kill -0 {pid} 2>/dev/null; do sleep 0.2; done; {opener}")).arg(exe).stdin(std::process::Stdio::null()).spawn();
        return;
    }
    let path = exe.display().to_string().replace('\'', "''");
    let script = format!("Wait-Process -Id {pid} -Timeout 30 -ErrorAction SilentlyContinue; Start-Process -FilePath '{path}'");
    let mut c = Command::new("powershell");
    c.args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", &script]);
    #[cfg(windows)]
    crate::winwindow::clean_env(&mut c);
    hide(&mut c);
    if c.spawn().is_err() {
        // No PowerShell: the old way, a short pause then start.
        let _ = shell_later(&format!("start \"\" \"{}\"", exe.display()));
    }
}

#[cfg(test)]
mod tests {
    use super::{is_cargo_output, newer};
    use std::path::PathBuf;

    #[test]
    fn firefox_gets_its_own_manifest() {
        let chromium = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/extension/manifest.json")).unwrap();
        let ff: serde_json::Value = serde_json::from_slice(&super::firefox_manifest(&chromium).unwrap()).unwrap();
        let cr: serde_json::Value = serde_json::from_slice(&chromium).unwrap();
        assert_eq!(ff["background"]["scripts"], serde_json::json!(["quality.js", "background.js"]));
        assert!(ff["background"]["service_worker"].is_null());
        assert_eq!(ff["browser_specific_settings"]["gecko"]["id"], super::FIREFOX_ID);
        // Everything else is as Chrome, Edge and Opera have it.
        for k in ["version", "permissions", "host_permissions", "content_scripts", "commands", "web_accessible_resources", "action"] {
            assert_eq!(ff[k], cr[k], "{k}");
        }
        let files = super::extension_files(true).unwrap();
        assert!(files.iter().any(|(r, _)| r == "quality.js") && files.iter().all(|(r, _)| !r.contains('\\')));
    }

    #[test]
    fn cargo_builds() {
        // Windows paths, with the separators of the platform the test runs on.
        let p = |s: &str| PathBuf::from(if cfg!(windows) { s.to_string() } else { s.replace('\\', "/") });
        assert!(is_cargo_output(&p(r"S:\kept\target\release")));
        assert!(is_cargo_output(&p(r"C:\Temp\kept-target\debug")));
        assert!(!is_cargo_output(&p(r"C:\Users\me\AppData\Local\Programs\Kept")));
        assert!(!is_cargo_output(&p(r"C:\Users\me\Downloads\Kept")));
        assert!(!is_cargo_output(&p(r"C:\Users\me\release")));
    }

    #[test]
    fn versions() {
        assert!(newer("v0.4.0", "0.3.0"));
        assert!(newer("0.10.0", "0.9.9"));
        assert!(!newer("0.3", "0.3.0"));
        assert!(!newer("v0.3.0", "0.3.0"));
        assert!(!newer("0.2.9", "0.3.0"));
    }
}
