//! Library operations shared by the UI, the local API and the MCP server: importing paths,
//! saving downloads and filling in bookmarks.

use std::path::{Path, PathBuf};

use crate::library::{AddOpts, Store};
use crate::net;

/// Import files and folders (recursively). Returns the new item ids.
pub fn import_paths(store: &Store, paths: &[PathBuf], opts: &AddOpts) -> Vec<String> {
    let mut files = Vec::new();
    for p in paths {
        collect(p, &mut files, 0);
    }
    if files.is_empty() {
        return Vec::new();
    }
    let batched = files.len() > 1;
    let process_one = |f: &PathBuf| -> Option<String> {
        // A file dragged out of Kept and dropped back in only joins the folder.
        let existing = store.lock().item_for_path(f);
        if let Some(id) = existing {
            if !opts.folders.is_empty() {
                store.edit(|lib| {
                    let p = crate::library::Patch { add_folders: opts.folders.clone(), ..Default::default() };
                    lib.update(&id, &p);
                });
            }
            return None;
        }
        let r = if batched { store.add_file_batched(f, opts) } else { store.add_file(f, opts) };
        match r {
            Ok(id) => {
                // A file already in the library comes back as the existing item, which already
                // has its thumbnail.
                if store.lock().get(&id).is_some_and(|it| it.thumb.is_none() && !it.thumb_failed) {
                    store.process(&id);
                }
                Some(id)
            }
            Err(e) => {
                eprintln!("kept: could not import {}: {e}", f.display());
                None
            }
        }
    };
    let ids: Vec<String> = if files.len() >= 4 {
        use std::sync::Mutex;
        use std::sync::atomic::{AtomicUsize, Ordering};
        let next = AtomicUsize::new(0);
        let results: Mutex<Vec<(usize, String)>> = Mutex::new(Vec::with_capacity(files.len()));
        let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(2, 4).min(files.len());
        std::thread::scope(|sc| {
            for _ in 0..threads {
                sc.spawn(|| {
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some(f) = files.get(i) else { break };
                        if let Some(id) = process_one(f) {
                            results.lock().unwrap_or_else(|e| e.into_inner()).push((i, id));
                        }
                    }
                });
            }
        });
        let mut ordered = results.into_inner().unwrap_or_else(|e| e.into_inner());
        ordered.sort_by_key(|(i, _)| *i);
        ordered.into_iter().map(|(_, id)| id).collect()
    } else {
        files.iter().filter_map(process_one).collect()
    };
    if batched && !ids.is_empty() {
        store.changed();
    }
    ids
}

fn collect(p: &Path, out: &mut Vec<PathBuf>, depth: usize) {
    if p.is_dir() {
        if depth > 8 {
            return;
        }
        if let Ok(rd) = std::fs::read_dir(p) {
            let mut entries: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
            entries.sort();
            for e in entries {
                let hidden = e.file_name().map(|n| n.to_string_lossy().starts_with('.')).unwrap_or(false);
                if !hidden {
                    collect(&e, out, depth + 1);
                }
            }
        }
    } else if p.is_file() {
        out.push(p.to_path_buf());
    }
}

/// Download `url` into the library.
/// The site's name for a message: "x.com" from "https://x.com/…".
fn host(url: &str) -> String {
    url.split("://").nth(1).and_then(|r| r.split('/').next()).unwrap_or(url).trim_start_matches("www.").to_string()
}

/// Download the video on `page` with yt-dlp, for videos with no file of their own (they play
/// from streams). Runs in the background as a job the window shows. `cookies` (the site's, from
/// the extension) let it reach posts the user sees signed in; they're written to a file only
/// for the download and removed after. If the video can't be had, the frame the extension
/// sent is kept with a link back to the page, and the job says so.
pub fn save_page_video(store: &Store, page: &str, index: Option<u32>, cookies: Vec<serde_json::Value>, frame: Option<Vec<u8>>, opts: &AddOpts) {
    let (store, page, opts) = (store.clone(), page.to_string(), opts.clone());
    std::thread::spawn(move || {
        let job = store.job_start(&format!("Getting the video from {}", host(&page)));
        // Its own folder, so what a failed try leaves behind (pieces of a stream) goes with it.
        let dir = store.root().join(".downloads").join(crate::library::new_id());
        let r = (|| {
            let tools = crate::tools::ensure(&|what, f| store.job_update(job, Some(what), f))?;
            store.job_update(job, Some(&format!("Downloading the video from {}", host(&page))), 0.0);
            let _ = std::fs::create_dir_all(&dir);
            let jar = (!cookies.is_empty()).then(|| dir.join("cookies.txt")).filter(|p| crate::tools::cookie_file(&cookies, p).is_ok());
            // X keeps each size as one whole MP4 as well as a stream in pieces; the whole file
            // is as sharp and doesn't stop halfway when a piece is refused.
            let on_x = is_x(&page);
            let mut tries: Vec<(bool, bool)> = vec![(on_x, true)];
            // Then the other kind of format, then (if it went signed in) signed out: a site
            // can answer a signed-in request with a stream it won't let through.
            tries.push((!on_x, true));
            if jar.is_some() {
                tries.push((on_x, false));
            }
            let mut last = String::new();
            let mut got = None;
            for (single_file, signed_in) in tries {
                let v = crate::tools::download_video(&tools, &page, index, &dir, single_file, jar.as_deref().filter(|_| signed_in), &|t| store.job_update(job, Some(&format!("Downloading \u{201c}{t}\u{201d}")), 0.0), &|f| store.job_update(job, None, f));
                match v {
                    Ok(v) => {
                        got = Some(v);
                        break;
                    }
                    // Nothing to download there: trying again won't find one.
                    Err(e) if no_video_there(&e) => {
                        last = e;
                        break;
                    }
                    Err(e) => last = e,
                }
            }
            let v = got.ok_or(last)?;
            let mut o = opts.clone();
            if o.name.is_none() && !v.title.is_empty() {
                o.name = Some(v.title.clone());
            }
            if o.url.is_empty() {
                o.url = v.url.clone();
            }
            o.source_url = v.url.clone();
            let added = store.add_file(&v.path, &o).map_err(|e| e.to_string());
            let id = added?;
            store.process(&id);
            Ok::<String, String>(id)
        })();
        let _ = std::fs::remove_dir_all(&dir);
        match r {
            Ok(_) => store.job_finish(job, None),
            Err(e) => {
                let kept_frame = frame.is_some();
                if let Some(shot) = frame {
                    let mut o = opts.clone();
                    o.tags.push("video".into());
                    let id = store.edit(|lib| lib.add_link(&page, &o));
                    enrich_link(&store, &id, Some(shot));
                }
                let tail = if kept_frame { " Kept the frame with a link instead." } else { "" };
                let why = if no_video_there(&e) && is_x(&page) {
                    "that post has no video of its own (it may be in a post above it)".to_string()
                } else {
                    e.trim_end_matches('.').to_string()
                };
                store.job_finish(job, Some(format!("Couldn't download the video: {why}.{tail}")));
            }
        }
    });
}

/// An X (Twitter) page.
fn is_x(page: &str) -> bool {
    matches!(host(page).to_ascii_lowercase().as_str(), "x.com" | "twitter.com" | "mobile.x.com" | "mobile.twitter.com")
}

/// yt-dlp found the page but no video on it (a post with only text or pictures).
fn no_video_there(e: &str) -> bool {
    let l = e.to_lowercase();
    l.contains("no video could be found") || l.contains("no video formats found") || l.contains("there's no video in this")
}

pub fn save_url(store: &Store, url: &str, referer: Option<&str>, opts: &AddOpts) -> Result<String, String> {
    // The full-size version first, where the site's CDN keeps one (see upgrade.rs); a guess
    // counts only if it comes back as a picture or a video.
    let better = crate::upgrade::better_image_urls(url).into_iter().chain(crate::upgrade::better_video_urls(url)).find_map(|u| {
        net::download(&u, referer).ok().filter(|d| !d.bytes.is_empty() && (d.mime.starts_with("image/") || d.mime.starts_with("video/"))).map(|d| (u, d))
    });
    let (url, fetched) = match better {
        Some((u, d)) => (u, net::Fetched::Memory(d)),
        None => (url.to_string(), net::download_any(url, referer, &store.root().join(".downloads"))?),
    };
    let url = url.as_str();
    let d = match fetched {
        net::Fetched::Memory(d) => d,
        // Big files and videos arrive on disk: import that file, then tidy up.
        net::Fetched::File(f) => {
            let mut o = opts.clone();
            if o.source_url.is_empty() && url.starts_with("http") {
                o.source_url = url.to_string();
            }
            if o.name.is_none() {
                o.name = f.filename.as_deref().map(|n| n.rsplit_once('.').map(|(s, _)| s).unwrap_or(n).to_string());
            }
            let r = store.add_file(&f.path, &o).map_err(|e| e.to_string());
            let _ = std::fs::remove_file(&f.path);
            let id = r?;
            store.process(&id);
            return Ok(id);
        }
    };
    if d.bytes.is_empty() {
        return Err("empty download".into());
    }
    let mut o = opts.clone();
    if o.source_url.is_empty() && url.starts_with("http") {
        o.source_url = url.to_string();
    }
    let id = store.add_bytes(&d.bytes, d.filename.as_deref(), Some(&d.mime), &o).map_err(|e| e.to_string())?;
    store.process(&id);
    Ok(id)
}

/// Fill in a bookmark: title and description from the page, and its preview from the
/// screenshot the extension sent or else the page's `og:image`. Runs on its own thread.
pub fn enrich_link(store: &Store, id: &str, screenshot: Option<Vec<u8>>) {
    let store = store.clone();
    let id = id.to_string();
    std::thread::spawn(move || enrich_link_sync(&store, &id, screenshot, false));
}

/// Synchronous bookmark enrichment. When `inline_media` is true (offline MCP mode without
/// background media workers), also builds the thumbnail/palette synchronously.
pub fn enrich_link_sync(store: &Store, id: &str, screenshot: Option<Vec<u8>>, inline_media: bool) {
    let (url, has_name, has_desc) = {
        let lib = store.lock();
        let Some(it) = lib.get(id) else { return };
        (it.url.clone(), !it.name.is_empty() && it.name != it.site, !it.description.is_empty())
    };
    if let Some(shot) = screenshot.filter(|s| !s.is_empty()) {
        let _ = store.edit(|lib| lib.set_thumb_bytes(id, &shot));
        if inline_media {
            crate::media::process(store, id);
        } else {
            store.process(id);
        }
    }
    let Ok(meta) = net::fetch_meta(&url) else { return };
    store.edit(|lib| {
        if let Some(it) = lib.get_mut(id) {
            if !has_name && !meta.title.is_empty() {
                it.name = meta.title.clone();
            }
            if !has_desc && !meta.description.is_empty() {
                it.description = meta.description.chars().take(400).collect();
            }
            if !meta.site.is_empty() {
                it.site = meta.site.clone();
            }
        }
    });
    let needs_thumb = store.lock().get(id).is_some_and(|it| it.thumb.is_none());
    if needs_thumb
        && !meta.image.is_empty()
        && let Ok(d) = net::download(&meta.image, Some(&url))
        && !d.bytes.is_empty()
    {
        let _ = store.edit(|lib| lib.set_thumb_bytes(id, &d.bytes));
        if inline_media {
            crate::media::process(store, id);
        } else {
            store.process(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn x_pages() {
        for u in ["https://x.com/a/status/1", "https://twitter.com/a/status/1", "https://www.x.com/a/status/1", "https://mobile.twitter.com/a/status/1"] {
            assert!(is_x(u), "{u}");
        }
        for u in ["https://notx.com/a", "https://youtube.com/watch?v=1", "https://x.company.com/"] {
            assert!(!is_x(u), "{u}");
        }
    }

    #[test]
    fn posts_without_a_video() {
        assert!(no_video_there("[twitter] 2137099662205042719: No video could be found in this tweet"));
        assert!(!no_video_there("unable to download video data: HTTP Error 403: Forbidden"));
    }
}
