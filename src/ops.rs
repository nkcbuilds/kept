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
pub fn save_url(store: &Store, url: &str, referer: Option<&str>, opts: &AddOpts) -> Result<String, String> {
    // The full-size version first, where the site's CDN keeps one (see upgrade.rs); a guess
    // counts only if it comes back as a picture or a video.
    let better = crate::upgrade::better_image_urls(url).into_iter().chain(crate::upgrade::better_video_urls(url)).find_map(|u| {
        net::download(&u, referer).ok().filter(|d| !d.bytes.is_empty() && (d.mime.starts_with("image/") || d.mime.starts_with("video/"))).map(|d| (u, d))
    });
    let (url, d) = match better {
        Some((u, d)) => (u, d),
        None => (url.to_string(), net::download(url, referer)?),
    };
    let url = url.as_str();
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
