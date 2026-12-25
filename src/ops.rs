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
        let dir = store.root().join(".downloads");
        let r = (|| {
            let tools = crate::tools::ensure(&|what, f| store.job_update(job, Some(what), f))?;
            store.job_update(job, Some(&format!("Downloading the video from {}", host(&page))), 0.0);
            let _ = std::fs::create_dir_all(&dir);
            let jar = (!cookies.is_empty()).then(|| dir.join(format!("{}.cookies.txt", crate::library::new_id()))).filter(|p| crate::tools::cookie_file(&cookies, p).is_ok());
            let v = crate::tools::download_video(&tools, &page, index, &dir, jar.as_deref(), &|t| store.job_update(job, Some(&format!("Downloading \u{201c}{t}\u{201d}")), 0.0), &|f| store.job_update(job, None, f));
            if let Some(j) = &jar {
                let _ = std::fs::remove_file(j);
            }
            let v = v?;
            let mut o = opts.clone();
            if o.name.is_none() && !v.title.is_empty() {
                o.name = Some(v.title.clone());
            }
            if o.url.is_empty() {
                o.url = v.url.clone();
            }
            o.source_url = v.url.clone();
            let added = store.add_file(&v.path, &o).map_err(|e| e.to_string());
            let _ = std::fs::remove_file(&v.path);
            let id = added?;
            store.process(&id);
            Ok::<String, String>(id)
        })();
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
                store.job_finish(job, Some(format!("Couldn't download the video: {e}.{tail}")));
            }
        }
    });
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
