//! The video downloader Kept hands a page to when the video on it has no file of its own
//! (X, YouTube, Instagram, TikTok, Vimeo… play from streams): yt-dlp, with ffmpeg to join the
//! separate video and audio streams, and deno, which yt-dlp needs to read YouTube.
//!
//! Kept uses copies already on the computer (its own tools folder, then PATH, then winget's or
//! Homebrew's), and downloads what's missing into its tools folder (`%LOCALAPPDATA%\Kept\tools`,
//! or `~/Library/Application Support/Kept/tools` on a Mac) the first time a video needs it.

use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[cfg(windows)]
mod urls {
    pub const YTDLP: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe";
    pub const FFMPEG: &str = "https://github.com/yt-dlp/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl.zip";
    pub const DENO: &str = "https://github.com/denoland/deno/releases/latest/download/deno-x86_64-pc-windows-msvc.zip";
}
#[cfg(not(windows))]
mod urls {
    // yt-dlp's macOS build is universal (Apple silicon and Intel); ffmpeg is Martin Riedl's
    // static Apple silicon build, the one ffmpeg.org links for macOS.
    pub const YTDLP: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_macos";
    pub const FFMPEG: &str = "https://ffmpeg.martin-riedl.de/redirect/latest/macos/arm64/release/ffmpeg.zip";
    pub const DENO: &str = "https://github.com/denoland/deno/releases/latest/download/deno-aarch64-apple-darwin.zip";
}
use urls::{DENO as DENO_URL, FFMPEG as FFMPEG_URL, YTDLP as YTDLP_URL};

/// Kept's own tools folder.
pub fn dir() -> PathBuf {
    crate::os::data_base().join("tools")
}

/// Let a downloaded program run (macOS and Linux keep the permission bits off).
fn make_runnable(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755));
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// No console window, and an empty input: Kept has no console, so a tool would otherwise get
/// an invalid input handle, and yt-dlp stops on it with "[Errno 22] Invalid argument".
#[cfg(windows)]
fn hide(c: &mut Command) {
    use std::os::windows::process::CommandExt;
    c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    c.stdin(Stdio::null());
}
#[cfg(not(windows))]
fn hide(c: &mut Command) {
    c.stdin(Stdio::null());
}

fn runs(exe: &Path, arg: &str) -> bool {
    let mut c = Command::new(exe);
    c.arg(arg).stdout(Stdio::null()).stderr(Stdio::null());
    hide(&mut c);
    c.status().map(|s| s.success()).unwrap_or(false)
}

/// `name` (`name.exe` on Windows) in Kept's tools folder, on PATH, or in winget's links or
/// packages.
pub fn find(name: &str) -> Option<PathBuf> {
    let exe = crate::os::exe(name);
    let own = dir().join(&exe);
    if own.is_file() {
        return Some(own);
    }
    if !cfg!(windows) {
        // PATH has Homebrew and the other usual folders (os::fix_path).
        return crate::os::which(name);
    }
    let mut c = Command::new("where");
    c.arg(&exe);
    hide(&mut c);
    if let Ok(o) = c.output()
        && o.status.success()
        && let Some(line) = String::from_utf8_lossy(&o.stdout).lines().map(str::trim).find(|l| !l.is_empty())
    {
        return Some(PathBuf::from(line));
    }
    let local = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Microsoft").join("WinGet");
    let link = local.join("Links").join(&exe);
    if link.is_file() {
        return Some(link);
    }
    // winget's ffmpeg packages keep it under Packages\<id>\ffmpeg-*\bin.
    let pkgs = std::fs::read_dir(local.join("Packages")).ok()?;
    for p in pkgs.flatten() {
        if !p.file_name().to_string_lossy().to_ascii_lowercase().contains(name) {
            continue;
        }
        for sub in std::fs::read_dir(p.path()).ok()?.flatten() {
            let candidate = sub.path().join("bin").join(&exe);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// The tools a download needs, found or fetched.
pub struct Tools {
    pub ytdlp: PathBuf,
    pub ffmpeg: PathBuf,
    pub deno: Option<PathBuf>,
}

/// Find the tools, downloading any that are missing; `status` hears what's happening.
pub fn ensure(status: &dyn Fn(&str, f32)) -> Result<Tools, String> {
    std::fs::create_dir_all(dir()).map_err(|e| e.to_string())?;
    // Always Kept's own yt-dlp, kept current: an old copy elsewhere breaks as sites change.
    let ytdlp = dir().join(crate::os::exe("yt-dlp"));
    if !(ytdlp.is_file() && runs(&ytdlp, "--version")) {
        fetch(YTDLP_URL, &ytdlp, &|f| status("Getting the video downloader", f))?;
        make_runnable(&ytdlp);
    }
    let ffmpeg = match find("ffmpeg").filter(|p| runs(p, "-version")) {
        Some(p) => p,
        None => {
            let to = dir().join(crate::os::exe("ffmpeg"));
            fetch_from_zip(FFMPEG_URL, &crate::os::exe("ffmpeg"), &to, &|f| status("Getting ffmpeg", f))?;
            make_runnable(&to);
            to
        }
    };
    let deno = match find("deno").filter(|p| runs(p, "--version")) {
        Some(p) => Some(p),
        None => {
            let to = dir().join(crate::os::exe("deno"));
            fetch_from_zip(DENO_URL, &crate::os::exe("deno"), &to, &|f| status("Getting deno for YouTube", f)).ok().map(|_| {
                make_runnable(&to);
                to
            })
        }
    };
    // Kept's own yt-dlp keeps up with the sites (they change often): update once a day.
    if ytdlp.starts_with(dir()) {
        let stamp = dir().join("yt-dlp.updated");
        let fresh = std::fs::metadata(&stamp).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|d| d.as_secs() < 24 * 3600);
        if !fresh {
            status("Updating the video downloader", 0.0);
            let mut c = Command::new(&ytdlp);
            c.arg("-U").stdout(Stdio::null()).stderr(Stdio::null());
            hide(&mut c);
            let _ = c.status();
            // The time goes in as well as on the file: writing an empty file over an empty
            // one leaves its modified time alone on Windows, so it would update every time.
            let now = std::time::SystemTime::now();
            let _ = std::fs::write(&stamp, format!("{}", now.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)));
            let _ = std::fs::File::options().write(true).open(&stamp).and_then(|f| f.set_modified(now));
        }
    }
    Ok(Tools { ytdlp, ffmpeg, deno })
}

/// Stream `url` into `to`, reporting how much has arrived.
fn fetch(url: &str, to: &Path, progress: &dyn Fn(f32)) -> Result<(), String> {
    let resp = crate::net::agent().get(url).call().map_err(|e| format!("couldn't download {url}: {e}"))?;
    let total = resp.header("Content-Length").and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
    let part = to.with_extension("part");
    let mut out = std::io::BufWriter::new(std::fs::File::create(&part).map_err(|e| e.to_string())?);
    let mut r = resp.into_reader();
    let mut buf = vec![0u8; 256 * 1024];
    let mut got = 0u64;
    loop {
        let n = r.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        got += n as u64;
        if total > 0 {
            progress(got as f32 / total as f32);
        }
    }
    out.flush().map_err(|e| e.to_string())?;
    drop(out);
    if total > 0 && got != total {
        let _ = std::fs::remove_file(&part);
        return Err("the download stopped before the end".into());
    }
    std::fs::rename(&part, to).map_err(|e| e.to_string())
}

/// Download a zip and keep one file from it.
fn fetch_from_zip(url: &str, file: &str, to: &Path, progress: &dyn Fn(f32)) -> Result<(), String> {
    let zip_path = to.with_extension("zip");
    fetch(url, &zip_path, progress)?;
    let r = (|| {
        let mut z = zip::ZipArchive::new(std::fs::File::open(&zip_path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        let name = (0..z.len()).filter_map(|i| z.by_index(i).ok().map(|f| f.name().to_string())).find(|n| n.ends_with(&format!("/{file}")) || n == file).ok_or(format!("{file} isn't in the download"))?;
        let mut f = z.by_name(&name).map_err(|e| e.to_string())?;
        let mut out = std::fs::File::create(to).map_err(|e| e.to_string())?;
        std::io::copy(&mut f, &mut out).map_err(|e| e.to_string())?;
        Ok::<(), String>(())
    })();
    let _ = std::fs::remove_file(&zip_path);
    r
}

/// A Netscape cookie file (what yt-dlp reads) from the cookies the extension sent: each has
/// domain, path, secure, hostOnly, expirationDate, name and value, as chrome.cookies gives them.
pub fn cookie_file(cookies: &[serde_json::Value], to: &Path) -> std::io::Result<()> {
    let mut s = String::from("# Netscape HTTP Cookie File\n");
    for c in cookies {
        let (Some(name), Some(value), Some(domain)) = (c["name"].as_str(), c["value"].as_str(), c["domain"].as_str()) else { continue };
        if name.contains(['\t', '\n']) || value.contains(['\t', '\n']) {
            continue;
        }
        let host_only = c["hostOnly"].as_bool().unwrap_or(false);
        let domain = if host_only { domain.trim_start_matches('.').to_string() } else if domain.starts_with('.') { domain.to_string() } else { format!(".{domain}") };
        let expiry = c["expirationDate"].as_f64().map(|e| e as i64).unwrap_or(0);
        s.push_str(&format!(
            "{domain}\t{}\t{}\t{}\t{expiry}\t{name}\t{value}\n",
            if host_only { "FALSE" } else { "TRUE" },
            c["path"].as_str().unwrap_or("/"),
            if c["secure"].as_bool().unwrap_or(false) { "TRUE" } else { "FALSE" },
        ));
    }
    std::fs::write(to, s)
}

/// A video yt-dlp brought in.
pub struct Video {
    pub path: PathBuf,
    pub title: String,
    pub url: String,
}

/// Download the video on `page` into `out_dir` at the best quality, preferring what Windows
/// plays natively (H.264 and AAC) when the sizes are the same, merged into one MP4.
/// `single_file` takes a format that is one whole file (X's MP4s) over streams in pieces
/// (HLS), at the same size. `cookies` is a Netscape cookie file for sites that need the user
/// signed in.
pub fn download_video(tools: &Tools, page: &str, index: Option<u32>, out_dir: &Path, single_file: bool, cookies: Option<&Path>, on_title: &dyn Fn(&str), progress: &dyn Fn(f32)) -> Result<Video, String> {
    std::fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;
    let mut c = Command::new(&tools.ytdlp);
    // One video: the page's, or the `index`th of a post with several.
    match index {
        Some(n) => c.args(["--yes-playlist", "--playlist-items", &n.to_string()]),
        None => c.arg("--no-playlist"),
    };
    // --print makes yt-dlp quiet; --progress brings the progress lines back.
    c.args(["--newline", "--progress", "--no-mtime", "--no-part", "--no-warnings"])
        // YouTube's player checks are solved by a script yt-dlp fetches and runs in deno.
        .args(["--remote-components", "ejs:github"])
        .args(["-f", if single_file { "b[protocol=https]/b[protocol=http]/bv*+ba/b" } else { "bv*+ba/b" }])
        .args(["-S", "res,fps,vcodec:h264,acodec:aac", "--merge-output-format", "mp4"])
        .args(["--progress-template", "download:KEPT %(progress._percent_str)s"])
        .args(["--print", "before_dl:KEPTTITLE %(title)s"])
        .args(["--print", "after_move:KEPTFILE %(filepath)s"])
        .arg("--ffmpeg-location")
        .arg(&tools.ffmpeg)
        .arg("-P")
        .arg(out_dir)
        .args(["-o", "%(id)s.%(ext)s"]);
    if let Some(d) = &tools.deno {
        c.arg("--js-runtimes").arg(format!("deno:{}", d.display()));
    }
    if let Some(k) = cookies {
        c.arg("--cookies").arg(k);
    }
    c.arg("--").arg(page);
    // UTF-8 out: without a console yt-dlp writes in the ANSI code page, and a title with a
    // curly quote, an emoji or Japanese wouldn't come through.
    c.env("PYTHONIOENCODING", "utf-8").env("PYTHONUTF8", "1");
    c.stdout(Stdio::piped()).stderr(Stdio::piped());
    hide(&mut c);
    let mut child = c.spawn().map_err(|e| format!("couldn't start yt-dlp: {e}"))?;
    let stderr = child.stderr.take();
    let errs = std::thread::spawn(move || {
        let mut b = Vec::new();
        if let Some(mut e) = stderr {
            let _ = e.read_to_end(&mut b);
        }
        String::from_utf8_lossy(&b).into_owned()
    });
    let (mut title, mut file) = (String::new(), None);
    // Several downloads (video, then audio) each count 0→100; show the video's, then hold.
    let mut stream = 0;
    let mut last = 0.0f32;
    if let Some(out) = child.stdout.take() {
        // Read to the end, as bytes: stopping at a line that isn't UTF-8 would close the pipe,
        // and yt-dlp fails its next write ("[Errno 22] Invalid argument") and the download.
        for line in std::io::BufReader::new(out).split(b'\n').map_while(Result::ok) {
            let line = String::from_utf8_lossy(&line);
            let line = line.trim();
            if let Some(p) = line.strip_prefix("KEPT ") {
                if let Ok(v) = p.trim().trim_end_matches('%').trim().parse::<f32>() {
                    let f = v / 100.0;
                    if f + 0.2 < last {
                        stream += 1;
                    }
                    last = f;
                    // The video stream is most of the bytes: 0–90%, audio and merging the rest.
                    progress(if stream == 0 { f * 0.9 } else { 0.9 + f * 0.08 });
                }
            } else if let Some(t) = line.strip_prefix("KEPTTITLE ") {
                title = t.to_string();
                on_title(&title);
            } else if let Some(f) = line.strip_prefix("KEPTFILE ") {
                file = Some(PathBuf::from(f));
            }
        }
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    let errs = errs.join().unwrap_or_default();
    match file.filter(|p| p.is_file()) {
        Some(path) if status.success() => Ok(Video { path, title, url: page.to_string() }),
        _ => {
            // All of it, for the log; the window shows its last error.
            eprintln!("kept: yt-dlp couldn't download {page}:\n{}", errs.trim_end());
            let why = errs.lines().filter(|l| l.contains("ERROR")).last().unwrap_or(errs.lines().last().unwrap_or("")).replace("ERROR: ", "");
            Err(if why.trim().is_empty() { "yt-dlp couldn't download this video".into() } else { why.trim().chars().take(300).collect() })
        }
    }
}
