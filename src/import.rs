//! Bringing existing collections into Kept: a whole Eagle library (`*.library`), or a folder on
//! disk whose subfolders become nested collections.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::library::{AddOpts, Store, now_ms};
use crate::model::Annotation;

/// What an import did, for the toast and for agents.
#[derive(Debug, Default, Clone)]
pub struct Report {
    pub added: usize,
    pub reused: usize,
    pub folders: usize,
    pub skipped: usize,
}

impl Report {
    pub fn summary(&self) -> String {
        let mut parts = vec![if self.added == 1 { "Imported 1 item".to_string() } else { format!("Imported {} items", self.added) }];
        if self.folders > 0 {
            parts.push(if self.folders == 1 { "1 collection".into() } else { format!("{} collections", self.folders) });
        }
        if self.reused > 0 {
            parts.push(format!("{} already here", self.reused));
        }
        if self.skipped > 0 {
            parts.push(format!("{} skipped", self.skipped));
        }
        parts.join(" · ")
    }
}

/// Whether `dir` looks like an Eagle library.
pub fn is_eagle_library(dir: &Path) -> bool {
    dir.join("metadata.json").is_file() && dir.join("images").is_dir()
}

/// Import an Eagle library: its folder tree, then every item with its tags, notes, link,
/// rating, comments and dates. Items already in Kept (same bytes) are reused and filed.
pub fn import_eagle(store: &Store, root: &Path, mut progress: impl FnMut(usize, usize)) -> Result<Report, String> {
    let meta: Value = read_json(&root.join("metadata.json")).ok_or("This folder isn't an Eagle library (no metadata.json).")?;
    let mut report = Report::default();

    // Folders, depth first, keeping parents and descriptions.
    let mut map: HashMap<String, String> = HashMap::new();
    fn walk(store: &Store, list: &Value, parent: Option<&str>, map: &mut HashMap<String, String>, report: &mut Report) {
        for f in list.as_array().into_iter().flatten() {
            let name = f["name"].as_str().unwrap_or("Folder").trim();
            if name.is_empty() {
                continue;
            }
            let id = store.edit(|lib| {
                // Re-importing finds the same folder instead of making a second one.
                let existing = lib
                    .data
                    .folders
                    .iter()
                    .find(|x| x.name.eq_ignore_ascii_case(name) && x.parent.as_deref() == parent)
                    .map(|x| x.id.clone());
                existing.unwrap_or_else(|| {
                    report.folders += 1;
                    let id = lib.create_folder(name, parent);
                    if let Some(fd) = lib.folder_mut(&id) {
                        fd.description = f["description"].as_str().unwrap_or("").to_string();
                        fd.auto_tags = crate::library::clean_tags(f["tags"].as_array().into_iter().flatten().filter_map(|t| t.as_str()));
                        fd.expanded = false;
                    }
                    id
                })
            });
            if let Some(eid) = f["id"].as_str() {
                map.insert(eid.to_string(), id.clone());
            }
            walk(store, &f["children"], Some(&id), map, report);
        }
    }
    walk(store, &meta["folders"], None, &mut map, &mut report);

    let dirs: Vec<PathBuf> = std::fs::read_dir(root.join("images"))
        .map_err(|e| e.to_string())?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_dir() && p.extension().is_some_and(|e| e == "info"))
        .collect();
    let total = dirs.len();
    for (n, dir) in dirs.iter().enumerate() {
        progress(n, total);
        match import_eagle_item(store, dir, &map) {
            Some(true) => report.added += 1,
            Some(false) => report.reused += 1,
            None => report.skipped += 1,
        }
    }
    progress(total, total);
    store.changed();
    Ok(report)
}

/// One `<id>.info` folder. `Some(true)` added, `Some(false)` already in Kept, `None` skipped.
fn import_eagle_item(store: &Store, dir: &Path, folders: &HashMap<String, String>) -> Option<bool> {
    let m: Value = read_json(&dir.join("metadata.json"))?;
    if m["isDeleted"].as_bool() == Some(true) {
        return None;
    }
    let name = m["name"].as_str().unwrap_or("").to_string();
    let ext = m["ext"].as_str().unwrap_or("").to_lowercase();
    let file = main_file(dir, &name, &ext)?;
    let s = |v: &Value| v.as_str().unwrap_or("").to_string();
    let opts = AddOpts {
        name: (!name.is_empty()).then(|| name.clone()),
        note: s(&m["annotation"]),
        tags: m["tags"].as_array().into_iter().flatten().filter_map(|t| t.as_str().map(str::to_string)).collect(),
        folders: m["folders"].as_array().into_iter().flatten().filter_map(|f| f.as_str().and_then(|f| folders.get(f).cloned())).collect(),
        url: s(&m["url"]),
        origin: "eagle".into(),
        rating: m["star"].as_u64().unwrap_or(0).min(5) as u8,
        ..Default::default()
    };
    let before = store.lock().dup_hits;
    let id = if ext == "url" {
        // Eagle keeps bookmarks as internet-shortcut files with a page thumbnail beside them.
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        let url = text.lines().find_map(|l| l.strip_prefix("URL=")).map(str::trim).map(str::to_string).unwrap_or_else(|| opts.url.clone());
        if url.is_empty() {
            return None;
        }
        let id = store.edit(|lib| lib.add_link(&url, &opts));
        if let Some(thumb) = thumbnail_file(dir)
            && let Ok(bytes) = std::fs::read(thumb)
        {
            let _ = store.edit(|lib| lib.set_thumb_bytes(&id, &bytes));
        }
        id
    } else {
        store.add_file_batched(&file, &opts).ok()?
    };
    let reused = store.lock().dup_hits > before;
    let (w, h) = (m["width"].as_f64().unwrap_or(0.0) as f32, m["height"].as_f64().unwrap_or(0.0) as f32);
    let comments: Vec<Annotation> = m["comments"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| {
            let text = c["annotation"].as_str()?.trim().to_string();
            if text.is_empty() {
                return None;
            }
            let f = |k: &str, d: f32| (c[k].as_f64().unwrap_or(0.0) as f32 / d.max(1.0)).clamp(0.0, 1.0);
            Some(Annotation {
                id: crate::library::new_id(),
                x: f("x", w),
                y: f("y", h),
                w: f("width", w),
                h: f("height", h),
                text,
                added: c["lastModified"].as_i64().unwrap_or_else(now_ms),
                time: None,
            })
        })
        .collect();
    store.edit(|lib| {
        if let Some(it) = lib.get_mut(&id) {
            if !reused {
                if let Some(b) = m["btime"].as_i64().filter(|b| *b > 0) {
                    it.added = b;
                }
                if let Some(t) = m["mtime"].as_i64().or(m["modificationTime"].as_i64()).filter(|t| *t > 0) {
                    it.modified = t;
                }
            }
            for c in comments {
                if !it.annotations.iter().any(|a| a.text == c.text) {
                    it.annotations.push(c);
                }
            }
        }
    });
    if !reused {
        store.process(&id);
    }
    Some(!reused)
}

/// The item's own file in its `.info` folder: `<name>.<ext>`, else the one file that isn't
/// metadata or Eagle's thumbnail.
fn main_file(dir: &Path, name: &str, ext: &str) -> Option<PathBuf> {
    let direct = dir.join(format!("{name}.{ext}"));
    if direct.is_file() {
        return Some(direct);
    }
    std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_file())
        .filter(|p| {
            let n = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
            n != "metadata.json" && !n.contains("_thumbnail.")
        })
        .find(|p| ext.is_empty() || p.extension().is_some_and(|e| e.to_string_lossy().eq_ignore_ascii_case(ext)))
}

fn thumbnail_file(dir: &Path) -> Option<PathBuf> {
    std::fs::read_dir(dir).ok()?.filter_map(|e| e.ok().map(|e| e.path())).find(|p| {
        p.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase().contains("_thumbnail."))
    })
}

fn read_json(p: &Path) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(p).ok()?).ok()
}

/// Import a folder on disk keeping its shape: the folder becomes a collection, each subfolder
/// a collection inside it, and every file lands in the collection of the folder it sat in.
pub fn import_folder_tree(store: &Store, root: &Path, base: &AddOpts, mut progress: impl FnMut(usize, usize)) -> Report {
    let mut report = Report::default();
    let mut jobs: Vec<(PathBuf, String)> = Vec::new();
    fn walk(store: &Store, dir: &Path, parent: Option<&str>, depth: usize, jobs: &mut Vec<(PathBuf, String)>, report: &mut Report) {
        if depth > 12 {
            return;
        }
        let name = dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "Imported".into());
        let id = store.edit(|lib| {
            let existing = lib.data.folders.iter().find(|f| f.name == name && f.parent.as_deref() == parent).map(|f| f.id.clone());
            existing.unwrap_or_else(|| {
                report.folders += 1;
                lib.create_folder(&name, parent)
            })
        });
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        let mut entries: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
        entries.sort();
        for e in entries {
            let hidden = e.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'));
            if hidden {
                continue;
            }
            if e.is_dir() {
                walk(store, &e, Some(&id), depth + 1, jobs, report);
            } else if e.is_file() {
                jobs.push((e, id.clone()));
            }
        }
    }
    walk(store, root, None, 0, &mut jobs, &mut report);
    let total = jobs.len();
    for (n, (file, folder)) in jobs.into_iter().enumerate() {
        progress(n, total);
        let mut opts = base.clone();
        opts.folders = vec![folder];
        let before = store.lock().dup_hits;
        match store.add_file_batched(&file, &opts) {
            Ok(id) => {
                if store.lock().dup_hits > before {
                    report.reused += 1;
                } else {
                    report.added += 1;
                    store.process(&id);
                }
            }
            Err(_) => report.skipped += 1,
        }
    }
    progress(total, total);
    store.changed();
    report
}
