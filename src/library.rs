//! The library on disk: a folder holding `library.json` (its name, collections and smart
//! folders), `items/` (one small JSON file per item), `files/` (the originals) and `thumbs/`
//! (generated previews). One file per item is what lets a library live in Dropbox, OneDrive or
//! iCloud: an edit rewrites only that item's file, so two computers rarely touch the same file,
//! and a conflicted copy a sync service leaves is merged (the newer edit wins). One `Store` is
//! shared by the UI, the local API and the media worker; every change marks it dirty and a
//! saver thread writes the files that changed, each atomically.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use serde_json::{Value, json};

use crate::model::*;

pub const LIBRARY_FILE: &str = "library.json";
/// One `<id>.json` per item.
pub const ITEMS_DIR: &str = "items";

/// The library-level part of `library.json` (everything but the items).
fn head_json(d: &LibraryData) -> Value {
    json!({ "version": d.version, "name": d.name, "created": d.created, "folders": d.folders, "smart_folders": d.smart_folders })
}

/// An item's file contents and their hash, to tell what changed since the last save.
fn item_bytes(it: &Item) -> (Vec<u8>, u64) {
    let b = serde_json::to_vec_pretty(it).unwrap_or_default();
    let h = xxhash_rust::xxh3::xxh3_64(&b);
    (b, h)
}

/// Read every item file, merging the conflicted copies sync services leave (`id (1).json`,
/// `id (conflicted copy).json`, `id-PCNAME.json`): the most recently modified version of an item
/// wins, and the other files move to `items/.conflicts`, never deleted. Returns the items and
/// the ids whose own `<id>.json` needs writing (it lost, or was missing).
fn read_items(dir: &Path) -> (Vec<Item>, Vec<String>) {
    let mut best: HashMap<String, (Item, PathBuf)> = HashMap::new();
    let mut extra: Vec<PathBuf> = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else { return (Vec::new(), Vec::new()) };
    for e in entries.flatten() {
        let p = e.path();
        if p.extension().and_then(|x| x.to_str()) != Some("json") {
            continue;
        }
        let Ok(bytes) = std::fs::read(&p) else { continue };
        let Ok(it) = serde_json::from_slice::<Item>(&bytes) else {
            eprintln!("kept: skipping unreadable {}", p.display());
            continue;
        };
        if it.id.is_empty() {
            continue;
        }
        match best.get(&it.id) {
            Some((cur, cur_path)) => {
                let canonical = |q: &Path| q.file_stem().is_some_and(|s| s == it.id.as_str());
                let newer = it.modified > cur.modified || (it.modified == cur.modified && canonical(&p) && !canonical(cur_path));
                if newer {
                    extra.push(cur_path.clone());
                    best.insert(it.id.clone(), (it, p));
                } else {
                    extra.push(p);
                }
            }
            None => {
                best.insert(it.id.clone(), (it, p));
            }
        }
    }
    let mut rewrite = Vec::new();
    if !extra.is_empty() {
        let keep = dir.join(".conflicts");
        let _ = std::fs::create_dir_all(&keep);
        for p in extra {
            if let Some(name) = p.file_name() {
                let _ = std::fs::rename(&p, keep.join(name));
            }
        }
    }
    let mut items: Vec<Item> = Vec::with_capacity(best.len());
    for (id, (it, p)) in best {
        // The winner came from a copy (or a misnamed file): its contents go to <id>.json, and
        // the copy is kept aside with the rest.
        if p.file_stem().is_none_or(|s| s != id.as_str()) {
            rewrite.push(id);
            let keep = dir.join(".conflicts");
            let _ = std::fs::create_dir_all(&keep);
            let _ = std::fs::rename(&p, keep.join(p.file_name().unwrap_or_default()));
        }
        items.push(it);
    }
    // A stable order for the grid's ties: when each was added.
    items.sort_by(|a, b| a.added.cmp(&b.added).then_with(|| a.id.cmp(&b.id)));
    (items, rewrite)
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

static ID_COUNTER: AtomicU64 = AtomicU64::new(0);
static NEXT_REV: AtomicU64 = AtomicU64::new(1);

fn next_rev() -> u64 {
    NEXT_REV.fetch_add(1, Ordering::Relaxed)
}

/// Short, sortable, unique ids: base-36 milliseconds plus a counter and a little noise.
pub fn new_id() -> String {
    const DIGITS: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";
    let mut n = now_ms() as u64;
    let mut out = Vec::new();
    while n > 0 {
        out.push(DIGITS[(n % 36) as usize]);
        n /= 36;
    }
    out.reverse();
    let c = ID_COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut x = (c.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ std::process::id() as u64 ^ now_ms() as u64)
        .rotate_left(17);
    for _ in 0..4 {
        out.push(DIGITS[(x % 36) as usize]);
        x /= 36;
    }
    String::from_utf8(out).unwrap_or_default()
}

pub fn kind_for_ext(ext: &str) -> Kind {
    match ext {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "tif" | "tiff" | "svg" | "avif" | "jfif" | "psd" | "psb" | "heic"
        | "heif" | "jxr" | "wdp" => Kind::Image,
        e if crate::media::RAW_EXTS.contains(&e) => Kind::Image,
        "mp4" | "mov" | "webm" | "m4v" | "mkv" | "avi" | "wmv" | "mpg" | "mpeg" | "3gp" | "ts" | "mts" | "m2ts" | "flv" => Kind::Video,
        "mp3" | "wav" | "flac" | "m4a" | "aac" | "ogg" | "oga" | "opus" | "aif" | "aiff" | "wma" => Kind::Audio,
        _ => Kind::File,
    }
}

/// Formats Rune decodes itself, so Quick Look can show the original file.
pub fn draws_natively(ext: &str) -> bool {
    matches!(ext, "png" | "jpg" | "jpeg" | "jfif" | "gif" | "webp" | "bmp" | "ico" | "tif" | "tiff" | "svg" | "avif")
}

pub fn ext_for_mime(mime: &str) -> &'static str {
    let m = mime.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    match m.as_str() {
        "image/png" => "png",
        "image/jpeg" | "image/jpg" | "image/pjpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/svg+xml" => "svg",
        "image/bmp" => "bmp",
        "image/avif" => "avif",
        "image/x-icon" | "image/vnd.microsoft.icon" => "ico",
        "image/tiff" => "tiff",
        "video/mp4" => "mp4",
        "video/webm" => "webm",
        "video/quicktime" => "mov",
        "audio/mpeg" | "audio/mp3" => "mp3",
        "audio/wav" | "audio/x-wav" | "audio/wave" => "wav",
        "audio/ogg" => "ogg",
        "audio/flac" => "flac",
        "audio/mp4" | "audio/x-m4a" => "m4a",
        "image/vnd.adobe.photoshop" => "psd",
        "text/plain" => "txt",
        "application/pdf" => "pdf",
        _ => "",
    }
}

/// Guess a file type from its first bytes.
pub fn sniff_ext(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(b"\x89PNG") {
        "png"
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "jpg"
    } else if bytes.starts_with(b"GIF8") {
        "gif"
    } else if bytes.len() > 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "webp"
    } else if bytes.starts_with(b"BM") {
        "bmp"
    } else if bytes.len() > 12 && &bytes[4..8] == b"ftyp" {
        if &bytes[8..12] == b"avif" || &bytes[8..12] == b"avis" { "avif" } else { "mp4" }
    } else if bytes.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        "webm"
    } else if bytes.starts_with(b"%PDF") {
        "pdf"
    } else if bytes.starts_with(b"8BPS") {
        "psd"
    } else if bytes.starts_with(b"ID3") || (bytes.len() > 2 && bytes[0] == 0xFF && bytes[1] & 0xE0 == 0xE0 && bytes[1] & 0x06 != 0) {
        "mp3"
    } else if bytes.len() > 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE" {
        "wav"
    } else if bytes.starts_with(b"fLaC") {
        "flac"
    } else if bytes.starts_with(b"OggS") {
        "ogg"
    } else {
        let head = String::from_utf8_lossy(&bytes[..bytes.len().min(512)]).to_ascii_lowercase();
        if head.contains("<svg") { "svg" } else { "" }
    }
}

pub fn clean_tag(t: &str) -> String {
    t.trim().trim_start_matches('#').trim().to_lowercase()
}

pub fn clean_tags(tags: impl IntoIterator<Item = impl AsRef<str>>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in tags {
        let t = clean_tag(t.as_ref());
        if !t.is_empty() && !out.contains(&t) {
            out.push(t);
        }
    }
    out
}

fn sanitize_stem(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { ' ' } else { c })
        .collect();
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    s.chars().take(120).collect()
}

/// Options for anything added to the library.
#[derive(Clone, Debug, Default)]
pub struct AddOpts {
    pub name: Option<String>,
    pub description: String,
    pub note: String,
    pub tags: Vec<String>,
    pub folders: Vec<String>,
    pub url: String,
    pub source_url: String,
    pub origin: String,
    pub rating: u8,
    /// Add a file even when the library already holds the same bytes.
    pub allow_duplicate: bool,
}

/// A partial update to one item. `None` leaves a field alone.
#[derive(Clone, Debug, Default)]
pub struct Patch {
    pub name: Option<String>,
    pub description: Option<String>,
    pub note: Option<String>,
    pub content: Option<String>,
    pub url: Option<String>,
    pub rating: Option<u8>,
    pub liked: Option<bool>,
    pub tags: Option<Vec<String>>,
    pub add_tags: Vec<String>,
    pub remove_tags: Vec<String>,
    pub folders: Option<Vec<String>>,
    pub add_folders: Vec<String>,
    pub remove_folders: Vec<String>,
}

pub struct Library {
    pub root: PathBuf,
    pub data: LibraryData,
    index: HashMap<String, usize>,
    /// Bumped on every change; the UI rebuilds its caches when it moves.
    pub rev: u64,
    /// Content hash -> item id, for spotting a file that is already in the library.
    hashes: HashMap<String, String>,
    /// How many adds found the same file already in the library (and reused it).
    pub dup_hits: u64,
}

impl Library {
    pub fn open(root: &Path) -> std::io::Result<Library> {
        std::fs::create_dir_all(root.join("files"))?;
        std::fs::create_dir_all(root.join("thumbs"))?;
        let path = root.join(LIBRARY_FILE);
        let mut fresh = false;
        let data = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice::<LibraryData>(&bytes).unwrap_or_else(|e| {
                eprintln!("kept: library.json unreadable ({e}); keeping a backup and starting fresh");
                let _ = std::fs::copy(&path, root.join("library.broken.json"));
                fresh = true;
                LibraryData::default()
            }),
            Err(_) => {
                fresh = true;
                LibraryData::default()
            }
        };
        let mut lib = Library { root: root.to_path_buf(), data, index: HashMap::new(), rev: next_rev(), hashes: HashMap::new(), dup_hits: 0 };
        if lib.data.name.is_empty() {
            lib.data.name = root
                .file_name()
                .map(|n| n.to_string_lossy().trim_end_matches(".library").to_string())
                .unwrap_or_else(|| "My Library".into());
        }
        // Items: one file each in items/. A library from before that keeps them all inside
        // library.json; they move out once (after a backup copy), and library.json keeps the rest.
        let dir = root.join(ITEMS_DIR);
        let legacy = std::mem::take(&mut lib.data.items);
        let (mut items, rewrite) = read_items(&dir);
        let mut to_write: Vec<String> = rewrite;
        if !legacy.is_empty() {
            let _ = std::fs::copy(&path, root.join("library.v2-backup.json"));
            let have: std::collections::HashSet<String> = items.iter().map(|i| i.id.clone()).collect();
            for it in legacy {
                if !have.contains(&it.id) {
                    to_write.push(it.id.clone());
                    items.push(it);
                }
            }
        }
        lib.data.items = items;
        let upgrade = lib.data.version < 3;
        lib.data.version = 3;
        if fresh {
            lib.data.created = now_ms();
            lib.seed();
        }
        lib.reindex();
        if fresh || upgrade || !to_write.is_empty() {
            std::fs::create_dir_all(&dir)?;
            for id in &to_write {
                if let Some(it) = lib.get(id) {
                    write_atomic(&dir.join(format!("{id}.json")), &item_bytes(it).0)?;
                }
            }
            if fresh {
                lib.save()?;
            } else {
                // Only once every item is in its own file does library.json drop them.
                write_atomic(&path, &serde_json::to_vec_pretty(&head_json(&lib.data)).map_err(std::io::Error::other)?)?;
            }
        }
        Ok(lib)
    }

    fn seed(&mut self) {
        let names = ["Websites", "UI & Interactions", "Motion & Launch", "Brand & Identity", "3D & Visual Art"];
        for (i, n) in names.iter().enumerate() {
            self.data.folders.push(Folder {
                id: new_id(),
                name: (*n).into(),
                order: i as i64,
                expanded: true,
                ..Default::default()
            });
        }
        self.data.smart_folders.push(SmartFolder {
            id: new_id(),
            name: "Top Rated".into(),
            match_all: true,
            rules: vec![Rule { field: RuleField::Rating, op: RuleOp::Gte, value: "4".into() }],
        });
        self.data.smart_folders.push(SmartFolder {
            id: new_id(),
            name: "AI & Agents".into(),
            match_all: false,
            rules: vec![
                Rule { field: RuleField::Tags, op: RuleOp::Contains, value: "ai".into() },
                Rule { field: RuleField::Tags, op: RuleOp::Contains, value: "agents".into() },
            ],
        });
        self.data.smart_folders.push(SmartFolder {
            id: new_id(),
            name: "Dark Mode".into(),
            match_all: true,
            rules: vec![Rule { field: RuleField::Tags, op: RuleOp::Contains, value: "dark".into() }],
        });
        let now = now_ms();
        self.data.items.push(Item {
            id: new_id(),
            kind: Kind::Note,
            name: "Welcome to Kept".into(),
            content: WELCOME.into(),
            description: "How this library works, for people and for agents.".into(),
            tags: vec!["kept".into()],
            added: now,
            modified: now,
            origin: "seed".into(),
            ..Default::default()
        });
    }

    fn reindex(&mut self) {
        self.index = self.data.items.iter().enumerate().map(|(i, it)| (it.id.clone(), i)).collect();
        self.hashes = self.data.items.iter().filter(|it| !it.hash.is_empty()).map(|it| (it.hash.clone(), it.id.clone())).collect();
    }

    /// Record an item's content hash (worked out after it was added).
    pub fn note_hash(&mut self, id: &str, hash: &str) {
        if let Some(it) = self.get_mut(id) {
            it.hash = hash.to_string();
            self.hashes.entry(hash.to_string()).or_insert_with(|| id.to_string());
        }
    }

    /// The item that already holds these bytes, if any (in the trash too).
    pub fn find_by_hash(&self, hash: &str) -> Option<String> {
        let id = self.hashes.get(hash)?;
        self.get(id).filter(|it| it.hash == hash).map(|it| it.id.clone())
    }

    /// The same file was added again: file the existing item where the new one was headed,
    /// with its tags, and bring it back from the trash.
    fn reuse(&mut self, id: &str, opts: &AddOpts) -> String {
        let p = Patch { add_tags: opts.tags.clone(), add_folders: opts.folders.clone(), ..Default::default() };
        self.update(id, &p);
        if let Some(it) = self.get_mut(id) {
            it.deleted = None;
            if it.description.is_empty() && !opts.description.is_empty() {
                it.description = opts.description.clone();
            }
            if it.url.is_empty() && !opts.url.is_empty() {
                it.url = opts.url.clone();
                it.site = site_of(&opts.url);
            }
        }
        self.dup_hits += 1;
        self.touch();
        id.to_string()
    }

    pub fn touch(&mut self) {
        self.rev = next_rev();
    }

    /// Write the whole library: library.json and every item's file.
    pub fn save(&self) -> std::io::Result<()> {
        let dir = self.root.join(ITEMS_DIR);
        std::fs::create_dir_all(&dir)?;
        for it in &self.data.items {
            write_atomic(&dir.join(format!("{}.json", it.id)), &item_bytes(it).0)?;
        }
        write_atomic(&self.root.join(LIBRARY_FILE), &serde_json::to_vec_pretty(&head_json(&self.data)).map_err(std::io::Error::other)?)
    }

    pub fn get(&self, id: &str) -> Option<&Item> {
        self.index.get(id).and_then(|&i| self.data.items.get(i))
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut Item> {
        let i = *self.index.get(id)?;
        self.data.items.get_mut(i)
    }

    pub fn abs(&self, rel: &str) -> PathBuf {
        // Stored paths use `/`; build them part by part so Windows gets clean `\` paths.
        let mut p = self.root.clone();
        p.extend(rel.split('/').filter(|s| !s.is_empty()));
        p
    }

    pub fn file_path(&self, it: &Item) -> Option<PathBuf> {
        it.file.as_deref().map(|f| self.abs(f))
    }

    pub fn thumb_path(&self, it: &Item) -> Option<PathBuf> {
        it.thumb.as_deref().map(|f| self.abs(f))
    }

    /// The id of the item whose stored file is `path`, for drags that start in Kept itself.
    pub fn item_for_path(&self, path: &Path) -> Option<String> {
        let files = self.root.join("files");
        let rel = path.strip_prefix(&files).ok()?;
        let stem = rel.file_stem()?.to_string_lossy().to_string();
        let id = stem.split('.').next().unwrap_or(&stem).to_string();
        self.get(&id).map(|it| it.id.clone())
    }

    pub fn folder(&self, id: &str) -> Option<&Folder> {
        self.data.folders.iter().find(|f| f.id == id)
    }

    /// Resolve folder names or ids, creating any named folder that doesn't exist yet.
    pub fn resolve_folders(&mut self, names: &[String]) -> Vec<String> {
        let mut out = Vec::new();
        for n in names {
            let n = n.trim();
            if n.is_empty() {
                continue;
            }
            let found = self
                .data
                .folders
                .iter()
                .find(|f| f.id == n)
                .or_else(|| self.data.folders.iter().find(|f| f.name.eq_ignore_ascii_case(n)))
                .map(|f| f.id.clone());
            let id = match found {
                Some(id) => id,
                None => self.create_folder(n, None),
            };
            if !out.contains(&id) {
                out.push(id);
            }
        }
        out
    }

    fn base_item(&self, kind: Kind, opts: &AddOpts) -> Item {
        let now = now_ms();
        Item {
            id: new_id(),
            kind,
            name: opts.name.clone().unwrap_or_default(),
            url: opts.url.clone(),
            source_url: opts.source_url.clone(),
            site: site_of(&opts.url),
            description: opts.description.clone(),
            note: opts.note.clone(),
            tags: clean_tags(&opts.tags),
            folders: Vec::new(),
            rating: opts.rating.min(5),
            added: now,
            modified: now,
            origin: if opts.origin.is_empty() { "import".into() } else { opts.origin.clone() },
            ..Default::default()
        }
    }

    fn push(&mut self, mut it: Item, folders: &[String]) -> String {
        for f in folders {
            self.add_to_folder(&mut it, f);
        }
        let id = it.id.clone();
        if !it.hash.is_empty() {
            self.hashes.entry(it.hash.clone()).or_insert_with(|| id.clone());
        }
        self.index.insert(id.clone(), self.data.items.len());
        self.data.items.push(it);
        self.touch();
        id
    }

    fn add_to_folder(&self, it: &mut Item, folder: &str) {
        let Some(f) = self.folder(folder) else { return };
        if !it.folders.iter().any(|x| x == folder) {
            it.folders.push(folder.to_string());
        }
        for t in &f.auto_tags {
            if !it.has_tag(t) {
                it.tags.push(t.clone());
            }
        }
    }

    /// The item holding `hash`, refiled where `opts` sends it, unless duplicates are wanted.
    fn reuse_hash(&mut self, hash: &str, opts: &AddOpts) -> Option<String> {
        if opts.allow_duplicate || hash.is_empty() {
            return None;
        }
        let id = self.find_by_hash(hash)?;
        Some(self.reuse(&id, opts))
    }

    /// Add a file already copied into `files/` (by [`StagedFile::copy_into`] or
    /// [`StagedFile::write_into`]).
    fn add_staged(&mut self, f: StagedFile, opts: &AddOpts) -> String {
        // Another import may have added the same bytes while this one copied.
        if let Some(id) = self.reuse_hash(&f.hash, opts) {
            if let Some(rel) = &f.rel {
                let _ = std::fs::remove_file(self.abs(rel));
            }
            return id;
        }
        let kind = kind_for_ext(&f.ext);
        let mut it = self.base_item(kind, opts);
        it.id = f.id;
        it.hash = f.hash;
        if it.name.is_empty() {
            it.name = f.name.unwrap_or_else(|| format!("{} {}", kind.label(), short_date(it.added)));
        }
        it.ext = f.ext;
        it.size = f.size;
        it.file = f.rel;
        let folders = opts.folders.clone();
        self.push(it, &folders)
    }

    /// A bookmark. Metadata and its preview come later (`set_link_meta`, `set_thumb_bytes`).
    pub fn add_link(&mut self, url: &str, opts: &AddOpts) -> String {
        let mut o = opts.clone();
        o.url = url.to_string();
        let mut it = self.base_item(Kind::Link, &o);
        if it.name.is_empty() {
            it.name = it.site.clone();
        }
        let folders = opts.folders.clone();
        self.push(it, &folders)
    }

    pub fn add_note(&mut self, text: &str, opts: &AddOpts) -> String {
        let mut it = self.base_item(Kind::Note, opts);
        it.content = text.to_string();
        if it.name.is_empty() {
            let first = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("Note");
            it.name = first.trim_start_matches('#').trim().chars().take(80).collect();
        }
        let folders = opts.folders.clone();
        self.push(it, &folders)
    }

    /// Put a better copy of an item's file in its place (the same item, so its tags, folders,
    /// notes and comments stay): the full-size picture behind a small one that was saved. Its
    /// size and previews are worked out again by `Store::process`.
    pub fn replace_file(&mut self, id: &str, bytes: &[u8], mime: Option<&str>, source_url: &str) -> std::io::Result<()> {
        let staged = StagedFile::from_bytes(bytes, None, mime);
        let old = self.get(id).ok_or_else(|| std::io::Error::other("no such item"))?.file.clone();
        let rel = if staged.ext.is_empty() { format!("files/{id}") } else { format!("files/{id}.{}", staged.ext) };
        write_atomic(&self.abs(&rel), bytes)?;
        if let Some(o) = old.filter(|o| *o != rel) {
            let _ = std::fs::remove_file(self.abs(&o));
        }
        let hash = staged.hash.clone();
        if let Some(it) = self.get_mut(id) {
            it.file = Some(rel);
            it.ext = staged.ext;
            it.size = bytes.len() as u64;
            it.source_url = source_url.to_string();
            it.width = 0;
            it.height = 0;
            it.thumb = None;
            it.preview = None;
            it.thumb_failed = false;
        }
        self.note_hash(id, &hash);
        self.touch();
        Ok(())
    }

    pub fn set_thumb_bytes(&mut self, id: &str, bytes: &[u8]) -> std::io::Result<()> {
        let ext = match sniff_ext(bytes) {
            "" => "jpg",
            e => e,
        };
        let rel = format!("thumbs/{id}.src.{ext}");
        write_atomic(&self.abs(&rel), bytes)?;
        if let Some(it) = self.get_mut(id) {
            it.thumb = Some(rel);
            it.thumb_failed = false;
        }
        self.touch();
        Ok(())
    }

    pub fn update(&mut self, id: &str, p: &Patch) -> bool {
        let add_folders: Vec<String> = p.add_folders.clone();
        let folder_set = p.folders.clone();
        let Some(i) = self.index.get(id).copied() else { return false };
        let mut it = std::mem::take(&mut self.data.items[i]);
        if let Some(v) = &p.name {
            it.name = v.clone();
        }
        if let Some(v) = &p.description {
            it.description = v.clone();
        }
        if let Some(v) = &p.note {
            it.note = v.clone();
        }
        if let Some(v) = &p.content {
            it.content = v.clone();
        }
        if let Some(v) = &p.url {
            it.url = v.clone();
            it.site = site_of(v);
        }
        if let Some(l) = p.liked {
            it.liked = l;
        }
        if let Some(r) = p.rating {
            it.rating = r.min(5);
        }
        if let Some(t) = &p.tags {
            it.tags = clean_tags(t);
        }
        for t in clean_tags(&p.add_tags) {
            if !it.has_tag(&t) {
                it.tags.push(t);
            }
        }
        if !p.remove_tags.is_empty() {
            let rm = clean_tags(&p.remove_tags);
            it.tags.retain(|t| !rm.contains(t));
        }
        if let Some(fs) = folder_set {
            it.folders.clear();
            for f in &fs {
                self.add_to_folder(&mut it, f);
            }
        }
        for f in &add_folders {
            self.add_to_folder(&mut it, f);
        }
        if !p.remove_folders.is_empty() {
            it.folders.retain(|f| !p.remove_folders.contains(f));
        }
        it.modified = now_ms();
        self.data.items[i] = it;
        self.touch();
        true
    }

    pub fn trash(&mut self, ids: &[String]) {
        let now = now_ms();
        for id in ids {
            if let Some(it) = self.get_mut(id) {
                it.deleted = Some(now);
            }
        }
        self.touch();
    }

    pub fn restore(&mut self, ids: &[String]) {
        for id in ids {
            if let Some(it) = self.get_mut(id) {
                it.deleted = None;
            }
        }
        self.touch();
    }

    pub fn delete_forever(&mut self, ids: &[String]) {
        let mut paths = Vec::new();
        for id in ids {
            if let Some(it) = self.get(id) {
                paths.extend(it.file.iter().chain(it.thumb.iter()).chain(it.preview.iter()).map(|p| self.abs(p)));
                paths.push(self.root.join("thumbs").join(format!("{id}.jpg")));
                paths.push(self.root.join("thumbs").join(format!("{id}.png")));
            }
        }
        let gone: std::collections::HashSet<&String> = ids.iter().collect();
        self.data.items.retain(|it| !gone.contains(&it.id));
        self.reindex();
        self.touch();
        std::thread::spawn(move || {
            for p in paths {
                let _ = std::fs::remove_file(p);
            }
        });
    }

    pub fn empty_trash(&mut self) -> usize {
        let ids: Vec<String> = self.data.items.iter().filter(|i| !i.is_live()).map(|i| i.id.clone()).collect();
        let n = ids.len();
        self.delete_forever(&ids);
        n
    }

    // Folders ---------------------------------------------------------------------------------

    pub fn create_folder(&mut self, name: &str, parent: Option<&str>) -> String {
        let id = new_id();
        let order = self.data.folders.iter().map(|f| f.order).max().unwrap_or(0) + 1;
        self.data.folders.push(Folder {
            id: id.clone(),
            name: name.trim().to_string(),
            parent: parent.map(str::to_string),
            order,
            expanded: true,
            ..Default::default()
        });
        if let Some(p) = parent
            && let Some(f) = self.data.folders.iter_mut().find(|f| f.id == p)
        {
            f.expanded = true;
        }
        self.touch();
        id
    }

    pub fn folder_mut(&mut self, id: &str) -> Option<&mut Folder> {
        self.data.folders.iter_mut().find(|f| f.id == id)
    }

    pub fn descendants(&self, id: &str) -> Vec<String> {
        let mut out = vec![id.to_string()];
        let mut i = 0;
        while i < out.len() {
            let cur = out[i].clone();
            for f in &self.data.folders {
                if f.parent.as_deref() == Some(cur.as_str()) && !out.contains(&f.id) {
                    out.push(f.id.clone());
                }
            }
            i += 1;
        }
        out
    }

    /// Delete a folder and its subfolders. Items stay in the library.
    pub fn delete_folder(&mut self, id: &str) {
        let gone = self.descendants(id);
        self.data.folders.retain(|f| !gone.contains(&f.id));
        for it in &mut self.data.items {
            it.folders.retain(|f| !gone.contains(f));
        }
        self.touch();
    }

    pub fn move_folder(&mut self, id: &str, parent: Option<&str>) {
        if let Some(p) = parent
            && self.descendants(id).iter().any(|d| d == p)
        {
            return;
        }
        if let Some(f) = self.folder_mut(id) {
            f.parent = parent.map(str::to_string);
        }
        self.touch();
    }

    // Tags ------------------------------------------------------------------------------------

    pub fn tag_counts(&self) -> Vec<(String, usize)> {
        let mut m: HashMap<&str, usize> = HashMap::new();
        for it in self.data.items.iter().filter(|i| i.is_live()) {
            for t in &it.tags {
                *m.entry(t.as_str()).or_default() += 1;
            }
        }
        let mut v: Vec<(String, usize)> = m.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        v
    }

    pub fn rename_tag(&mut self, from: &str, to: &str) {
        let to = clean_tag(to);
        for it in &mut self.data.items {
            if it.has_tag(from) {
                it.tags.retain(|t| !t.eq_ignore_ascii_case(from));
                if !to.is_empty() && !it.has_tag(&to) {
                    it.tags.push(to.clone());
                }
            }
        }
        for f in &mut self.data.folders {
            for t in &mut f.auto_tags {
                if t.eq_ignore_ascii_case(from) {
                    t.clone_from(&to);
                }
            }
            f.auto_tags.retain(|t| !t.is_empty());
        }
        self.touch();
    }

    pub fn delete_tag(&mut self, tag: &str) {
        self.rename_tag(tag, "");
    }

    // For agents ------------------------------------------------------------------------------

    pub fn folder_path_name(&self, id: &str) -> String {
        let mut parts = Vec::new();
        let mut cur = self.folder(id);
        let mut guard = 0;
        while let Some(f) = cur {
            parts.push(f.name.clone());
            cur = f.parent.as_deref().and_then(|p| self.folder(p));
            guard += 1;
            if guard > 32 {
                break;
            }
        }
        parts.reverse();
        parts.join(" / ")
    }

    /// The JSON an agent sees: absolute paths, folder names, no internal fields.
    pub fn public_item(&self, it: &Item) -> Value {
        json!({
            "id": it.id,
            "type": it.kind,
            "name": it.name,
            "description": it.description,
            "notes": it.note,
            "content": if it.kind == Kind::Note { Value::String(it.content.clone()) } else { Value::Null },
            "tags": it.tags,
            "folders": it.folders.iter().map(|f| self.folder_path_name(f)).collect::<Vec<_>>(),
            "rating": it.rating,
            "liked": it.liked,
            "url": it.url,
            "sourceUrl": it.source_url,
            "site": it.site,
            "ext": it.ext,
            "width": it.width,
            "height": it.height,
            "size": it.size,
            "duration": it.duration,
            "pages": it.pages,
            "text": it.ocr.as_deref().unwrap_or(""),
            "comments": it.annotations.iter().map(|a| json!({"id": a.id, "text": a.text, "x": a.x, "y": a.y, "w": a.w, "h": a.h, "added": a.added})).collect::<Vec<_>>(),
            "palette": it.palette.iter().map(|s| s.hex.clone()).collect::<Vec<_>>(),
            "file": self.file_path(it).map(|p| p.to_string_lossy().to_string()),
            "thumbnail": self.thumb_path(it).map(|p| p.to_string_lossy().to_string()),
            "preview": it.preview.as_deref().map(|p| self.abs(p).to_string_lossy().to_string()),
            "added": it.added,
            "modified": it.modified,
            "inTrash": it.deleted.is_some(),
        })
    }

    /// Every folder in display order (depth first, siblings by `order`) with its depth.
    pub fn folder_tree(&self) -> Vec<(&Folder, usize)> {
        let mut out = Vec::with_capacity(self.data.folders.len());
        let is_root = |f: &Folder| f.parent.as_ref().is_none_or(|p| self.folder(p).is_none());
        let mut roots: Vec<&Folder> = self.data.folders.iter().filter(|f| is_root(f)).collect();
        roots.sort_by_key(|f| f.order);
        fn walk<'a>(lib: &'a Library, f: &'a Folder, depth: usize, out: &mut Vec<(&'a Folder, usize)>) {
            out.push((f, depth));
            if depth > 32 {
                return;
            }
            let mut kids: Vec<&Folder> = lib.data.folders.iter().filter(|c| c.parent.as_deref() == Some(f.id.as_str())).collect();
            kids.sort_by_key(|c| c.order);
            for k in kids {
                walk(lib, k, depth + 1, out);
            }
        }
        for r in roots {
            walk(self, r, 0, &mut out);
        }
        out
    }

    pub fn public_folders(&self) -> Value {
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for it in self.data.items.iter().filter(|i| i.is_live()) {
            for f in &it.folders {
                *counts.entry(f.as_str()).or_default() += 1;
            }
        }
        Value::Array(
            self.folder_tree()
                .into_iter()
                .enumerate()
                .map(|(i, (f, depth))| {
                    let color = if f.color.is_empty() { format!("#{:06x}", COLLECTION_COLORS[i % COLLECTION_COLORS.len()]) } else { f.color.clone() };
                    json!({
                        "depth": depth,
                        "color": color,
                        "icon": folder_glyph(f),
                        "id": f.id,
                        "name": f.name,
                        "path": self.folder_path_name(&f.id),
                        "parent": f.parent,
                        "autoTags": f.auto_tags,
                        "description": f.description,
                        "count": counts.get(f.id.as_str()).copied().unwrap_or(0),
                    })
                })
                .collect(),
        )
    }
}

pub fn site_of(url: &str) -> String {
    let rest = url.split("://").nth(1).unwrap_or("");
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit('@').next().unwrap_or(host);
    let host = host.split(':').next().unwrap_or(host);
    host.trim_start_matches("www.").to_string()
}

/// The glyphs a collection's colour tile can wear, by stored id, in the order picked from.
pub const COLLECTION_GLYPHS: [&str; 13] = ["star", "arrow", "command", "up", "x", "bolt", "hash", "check", "plus", "heart", "bookmark", "flame", "circle"];

/// A folder's glyph: its own, or one picked from its id.
pub fn folder_glyph(f: &Folder) -> &str {
    if COLLECTION_GLYPHS.contains(&f.icon.as_str()) {
        return &f.icon;
    }
    let h = f.id.bytes().fold(0u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32));
    COLLECTION_GLYPHS[h as usize % COLLECTION_GLYPHS.len()]
}

/// The system colours collections cycle through.
pub const COLLECTION_COLORS: [u32; 9] = [0xffd60a, 0x0a84ff, 0xbf5af2, 0xff9f0a, 0x40c8e0, 0x5e5ce6, 0xff453a, 0x30d158, 0xff375f];

pub fn short_date(ms: i64) -> String {
    let (y, m, d) = civil_from_days(ms.div_euclid(86_400_000));
    format!("{y:04}-{m:02}-{d:02}")
}

pub fn long_date(ms: i64) -> String {
    let (y, m, d) = civil_from_days(ms.div_euclid(86_400_000));
    let secs = ms.div_euclid(1000).rem_euclid(86_400);
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    format!("{} {d}, {y} {:02}:{:02} UTC", MONTHS[(m as usize).saturating_sub(1).min(11)], secs / 3600, (secs % 3600) / 60)
}

/// Days since 1970-01-01 to (year, month, day), from Howard Hinnant's algorithm.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

pub fn human_size(bytes: u64) -> String {
    let b = bytes as f64;
    if b >= 1024.0 * 1024.0 * 1024.0 {
        format!("{:.2} GB", b / (1024.0 * 1024.0 * 1024.0))
    } else if b >= 1024.0 * 1024.0 {
        format!("{:.1} MB", b / (1024.0 * 1024.0))
    } else if b >= 1024.0 {
        format!("{:.0} KB", b / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension(format!(
        "{}.tmp",
        path.extension().map(|e| e.to_string_lossy().to_string()).unwrap_or_default()
    ));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

/// A file on its way into the library: hashed, then copied (or written) into `files/` under
/// its new id, all before the library is locked, so a big import never stalls the window.
pub struct StagedFile {
    id: String,
    ext: String,
    name: Option<String>,
    size: u64,
    hash: String,
    /// `files/<id>.<ext>`, once the bytes are in place.
    rel: Option<String>,
    src: Option<PathBuf>,
}

impl StagedFile {
    /// Read and hash a file on disk.
    pub fn hash(src: &Path) -> std::io::Result<StagedFile> {
        let meta = std::fs::metadata(src)?;
        if !meta.is_file() {
            return Err(std::io::Error::other("not a file"));
        }
        Ok(StagedFile {
            id: new_id(),
            ext: src.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default(),
            name: src.file_stem().map(|s| s.to_string_lossy().to_string()).filter(|s| !s.is_empty()),
            size: meta.len(),
            hash: crate::media::file_hash(src).unwrap_or_default(),
            rel: None,
            src: Some(src.to_path_buf()),
        })
    }

    /// Bytes from the extension, the clipboard or a download, typed by their content first.
    pub fn from_bytes(bytes: &[u8], filename: Option<&str>, mime: Option<&str>) -> StagedFile {
        let mut ext = sniff_ext(bytes).to_string();
        if ext.is_empty() {
            ext = mime.map(ext_for_mime).unwrap_or("").to_string();
        }
        if ext.is_empty() {
            ext = filename
                .and_then(|f| Path::new(f).extension())
                .map(|e| e.to_string_lossy().to_lowercase())
                .unwrap_or_else(|| "bin".into());
        }
        let name = filename
            .map(|f| Path::new(f).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default())
            .filter(|s| !s.is_empty())
            .map(|s| sanitize_stem(&s));
        StagedFile { id: new_id(), ext, name, size: bytes.len() as u64, hash: crate::media::bytes_hash(bytes), rel: None, src: None }
    }

    fn file_name(&self) -> String {
        if self.ext.is_empty() { self.id.clone() } else { format!("{}.{}", self.id, self.ext) }
    }

    /// Copy the source file into the library at `root`.
    pub fn copy_into(mut self, root: &Path) -> std::io::Result<StagedFile> {
        let name = self.file_name();
        let src = self.src.clone().ok_or_else(|| std::io::Error::other("no source file"))?;
        std::fs::copy(&src, root.join("files").join(&name))?;
        self.rel = Some(format!("files/{name}"));
        Ok(self)
    }

    /// Copy and hash a file in a single streaming pass (used when duplicates are allowed,
    /// avoiding reading the source file twice).
    pub fn copy_and_hash_into(src: &Path, root: &Path) -> std::io::Result<StagedFile> {
        use std::io::{Read, Write};
        let meta = std::fs::metadata(src)?;
        if !meta.is_file() {
            return Err(std::io::Error::other("not a file"));
        }
        let id = new_id();
        let ext = src.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let name = src.file_stem().map(|s| s.to_string_lossy().to_string()).filter(|s| !s.is_empty());
        let file_name = if ext.is_empty() { id.clone() } else { format!("{id}.{ext}") };
        let dst = root.join("files").join(&file_name);
        let mut reader = std::fs::File::open(src)?;
        let mut writer = std::io::BufWriter::with_capacity(256 * 1024, std::fs::File::create(&dst)?);
        let mut hasher = xxhash_rust::xxh3::Xxh3::new();
        let mut buf = vec![0u8; 256 * 1024];
        let mut size = 0u64;
        let res: std::io::Result<()> = (|| {
            loop {
                let n = reader.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                hasher.update(&buf[..n]);
                writer.write_all(&buf[..n])?;
                size += n as u64;
            }
            writer.flush()
        })();
        if let Err(e) = res {
            let _ = std::fs::remove_file(&dst);
            return Err(e);
        }
        Ok(StagedFile {
            id,
            ext,
            name,
            size,
            hash: format!("{:032x}", hasher.digest128()),
            rel: Some(format!("files/{file_name}")),
            src: Some(src.to_path_buf()),
        })
    }

    /// Write `bytes` into the library at `root`.
    pub fn write_into(mut self, root: &Path, bytes: &[u8]) -> std::io::Result<StagedFile> {
        let name = self.file_name();
        write_atomic(&root.join("files").join(&name), bytes)?;
        self.rel = Some(format!("files/{name}"));
        Ok(self)
    }
}

// The shared store -----------------------------------------------------------------------------

/// Live UI state mirrored from the window so agents (`GET /api/context` and MCP
/// `get_current_context`) know what the user is looking at and what they have selected.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UiContext {
    pub view: String,
    pub view_label: String,
    pub search: String,
    pub selection: Vec<String>,
    pub window_open: bool,
}

type Notify = Box<dyn Fn() + Send + Sync>;

pub struct StoreInner {
    lib: Mutex<Library>,
    dirty: AtomicBool,
    notify: Mutex<Option<Notify>>,
    media: Mutex<Option<std::sync::mpsc::Sender<String>>>,
    /// Wakes the media publisher (see `media::publish`).
    media_done: Mutex<Option<std::sync::mpsc::Sender<()>>>,
    ui_context: Mutex<UiContext>,
    /// Incremented whenever media workers restart (e.g. switching libraries) so stale
    /// background workers and hash-backfill threads exit immediately.
    generation: AtomicU64,
    /// What's on disk: each item file's hash and library.json's, so a save writes only what
    /// changed (and removes the files of items that are gone).
    written: Mutex<(u64, HashMap<String, u64>)>,
    /// Downloads running in the background (videos through yt-dlp), for the window to show.
    jobs: Mutex<Vec<Job>>,
    next_job: AtomicU64,
}

/// A background download the window shows while it runs (and briefly if it fails).
#[derive(Clone, Debug)]
pub struct Job {
    pub id: u64,
    pub label: String,
    /// 0 to 1.
    pub progress: f32,
    pub error: Option<String>,
    /// The error is fixed in Settings › AI (signing in again, say), so the card offers it.
    pub ai_setup: bool,
}

#[derive(Clone)]
pub struct Store(Arc<StoreInner>);

impl Store {
    pub fn new(lib: Library) -> Store {
        // What Library::open left on disk, as this build writes it.
        let written = {
            let head = xxhash_rust::xxh3::xxh3_64(&serde_json::to_vec_pretty(&head_json(&lib.data)).unwrap_or_default());
            (head, lib.data.items.iter().map(|it| (it.id.clone(), item_bytes(it).1)).collect())
        };
        Store(Arc::new(StoreInner {
            written: Mutex::new(written),
            lib: Mutex::new(lib),
            dirty: AtomicBool::new(false),
            notify: Mutex::new(None),
            media: Mutex::new(None),
            media_done: Mutex::new(None),
            ui_context: Mutex::new(UiContext::default()),
            generation: AtomicU64::new(0),
            jobs: Mutex::new(Vec::new()),
            next_job: AtomicU64::new(1),
        }))
    }

    /// Tell the window something changed without marking the library for saving.
    fn ping(&self) {
        if let Some(n) = self.0.notify.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            n();
        }
    }

    pub fn jobs(&self) -> Vec<Job> {
        self.0.jobs.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn job_start(&self, label: &str) -> u64 {
        let id = self.0.next_job.fetch_add(1, Ordering::Relaxed);
        self.0.jobs.lock().unwrap_or_else(|e| e.into_inner()).push(Job { id, label: label.to_string(), progress: 0.0, error: None, ai_setup: false });
        self.ping();
        id
    }

    /// Update a job's label and progress; the window hears about whole-percent changes.
    pub fn job_update(&self, id: u64, label: Option<&str>, progress: f32) {
        let tell = {
            let mut jobs = self.0.jobs.lock().unwrap_or_else(|e| e.into_inner());
            let Some(j) = jobs.iter_mut().find(|j| j.id == id) else { return };
            let renamed = label.is_some_and(|l| l != j.label);
            if let Some(l) = label {
                j.label = l.to_string();
            }
            let step = (progress * 100.0) as i32 != (j.progress * 100.0) as i32;
            j.progress = progress.clamp(0.0, 1.0);
            renamed || step
        };
        if tell {
            self.ping();
        }
    }

    /// A job ended. A failure stays on screen a few seconds so it can be read.
    pub fn job_finish(&self, id: u64, error: Option<String>) {
        self.job_end(id, error, false);
    }

    /// Fail a job with a problem fixed in Settings › AI; its card stays up longer and offers it.
    pub fn job_fail_ai_setup(&self, id: u64, error: String) {
        self.job_end(id, Some(error), true);
    }

    fn job_end(&self, id: u64, error: Option<String>, ai_setup: bool) {
        let failed = error.is_some();
        {
            let mut jobs = self.0.jobs.lock().unwrap_or_else(|e| e.into_inner());
            if failed {
                if let Some(j) = jobs.iter_mut().find(|j| j.id == id) {
                    j.error = error;
                    j.ai_setup = ai_setup;
                }
            } else {
                jobs.retain(|j| j.id != id);
            }
        }
        self.ping();
        if failed {
            let store = self.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(if ai_setup { 20 } else { 8 }));
                store.0.jobs.lock().unwrap_or_else(|e| e.into_inner()).retain(|j| j.id != id);
                store.ping();
            });
        }
    }

    pub fn bump_generation(&self) -> u64 {
        self.0.generation.fetch_add(1, Ordering::AcqRel) + 1
    }

    pub fn generation(&self) -> u64 {
        self.0.generation.load(Ordering::Acquire)
    }

    pub fn set_ui_context(&self, ctx: UiContext) {
        *self.0.ui_context.lock().unwrap_or_else(|e| e.into_inner()) = ctx;
    }

    pub fn ui_context(&self) -> UiContext {
        self.0.ui_context.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn lock(&self) -> MutexGuard<'_, Library> {
        self.0.lib.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Run `f` on the library, then save soon and tell the UI.
    pub fn edit<R>(&self, f: impl FnOnce(&mut Library) -> R) -> R {
        let r = {
            let mut lib = self.lock();
            let r = f(&mut lib);
            lib.touch();
            r
        };
        self.changed();
        r
    }

    /// Like [`Self::edit`], but batches the UI refresh through the media publisher when one is
    /// running (for bulk imports so 500 files don't trigger 500 UI re-queries).
    pub fn edit_batched<R>(&self, f: impl FnOnce(&mut Library) -> R) -> R {
        let r = {
            let mut lib = self.lock();
            let r = f(&mut lib);
            lib.touch();
            r
        };
        self.0.dirty.store(true, Ordering::Release);
        if !self.media_done() {
            self.changed();
        }
        r
    }

    /// Copy a file from disk into the library. Hashing and copying happen before the library
    /// is locked, so the window keeps drawing through a big import.
    pub fn add_file(&self, src: &Path, opts: &AddOpts) -> std::io::Result<String> {
        self.add_file_inner(src, opts, false)
    }

    /// Same as [`Self::add_file`], batching UI refresh notifications during multi-file imports.
    pub fn add_file_batched(&self, src: &Path, opts: &AddOpts) -> std::io::Result<String> {
        self.add_file_inner(src, opts, true)
    }

    fn add_file_inner(&self, src: &Path, opts: &AddOpts, batched: bool) -> std::io::Result<String> {
        let root = self.root();
        let staged = if opts.allow_duplicate {
            StagedFile::copy_and_hash_into(src, &root)?
        } else {
            let staged = StagedFile::hash(src)?;
            if let Some(id) = self.edit_if(|lib| lib.reuse_hash(&staged.hash, opts), batched) {
                return Ok(id);
            }
            staged.copy_into(&root)?
        };
        Ok(if batched {
            self.edit_batched(|lib| lib.add_staged(staged, opts))
        } else {
            self.edit(|lib| lib.add_staged(staged, opts))
        })
    }

    /// Store raw bytes, writing the file before the library is locked.
    pub fn add_bytes(&self, bytes: &[u8], filename: Option<&str>, mime: Option<&str>, opts: &AddOpts) -> std::io::Result<String> {
        let staged = StagedFile::from_bytes(bytes, filename, mime);
        if let Some(id) = self.edit_if(|lib| lib.reuse_hash(&staged.hash, opts), false) {
            return Ok(id);
        }
        let root = self.root();
        let staged = staged.write_into(&root, bytes)?;
        Ok(self.edit(|lib| lib.add_staged(staged, opts)))
    }

    /// Like [`Self::edit`], but saves and tells the UI only when `f` returns something.
    fn edit_if<R>(&self, f: impl FnOnce(&mut Library) -> Option<R>, batched: bool) -> Option<R> {
        let r = {
            let mut lib = self.lock();
            let r = f(&mut lib)?;
            lib.touch();
            r
        };
        if batched {
            self.0.dirty.store(true, Ordering::Release);
            if !self.media_done() {
                self.changed();
            }
        } else {
            self.changed();
        }
        Some(r)
    }

    pub fn changed(&self) {
        self.0.dirty.store(true, Ordering::Release);
        if let Some(n) = self.0.notify.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            n();
        }
    }

    pub fn set_notify(&self, f: impl Fn() + Send + Sync + 'static) {
        *self.0.notify.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(f));
    }

    pub fn set_media_queue(&self, tx: std::sync::mpsc::Sender<String>) {
        *self.0.media.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);
    }

    pub fn set_media_done(&self, tx: std::sync::mpsc::Sender<()>) {
        *self.0.media_done.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);
    }

    /// Hand a finished media item to the publisher, which shows results in batches. False
    /// when there is none (the caller then shows it at once).
    pub fn media_done(&self) -> bool {
        self.0.media_done.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|tx| tx.send(()).is_ok())
    }

    /// Ask the media worker to (re)build an item's thumbnail, size and palette.
    pub fn process(&self, id: &str) {
        if let Some(tx) = self.0.media.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            let _ = tx.send(id.to_string());
        }
    }

    pub fn has_media_workers(&self) -> bool {
        self.0.media.lock().unwrap_or_else(|e| e.into_inner()).is_some()
    }

    pub fn save_now(&self) {
        if self.0.dirty.swap(false, Ordering::AcqRel) {
            let t = std::time::Instant::now();
            if let Err(e) = self.write_streaming() {
                eprintln!("kept: could not save library: {e}");
                self.0.dirty.store(true, Ordering::Release);
            }
            if crate::media::timing() {
                eprintln!("kept: saved in {:?}", t.elapsed());
            }
        }
    }

    /// Write what changed since the last save: library.json if collections or the name
    /// changed, the file of each item that changed, and remove the files of items that are gone.
    /// Items are compared in chunks, releasing the lock in between so the window never stalls.
    fn write_streaming(&self) -> std::io::Result<()> {
        let (root, head_bytes, ids) = {
            let lib = self.lock();
            let head = serde_json::to_vec_pretty(&head_json(&lib.data)).map_err(std::io::Error::other)?;
            (lib.root.clone(), head, lib.data.items.iter().map(|i| i.id.clone()).collect::<Vec<_>>())
        };
        let dir = root.join(ITEMS_DIR);
        std::fs::create_dir_all(&dir)?;
        let mut written = self.0.written.lock().unwrap_or_else(|e| e.into_inner());
        let head_hash = xxhash_rust::xxh3::xxh3_64(&head_bytes);
        if head_hash != written.0 {
            write_atomic(&root.join(LIBRARY_FILE), &head_bytes)?;
            written.0 = head_hash;
        }
        let mut changed: Vec<(String, Vec<u8>, u64)> = Vec::new();
        for chunk in ids.chunks(2000) {
            {
                let lib = self.lock();
                for id in chunk {
                    if let Some(it) = lib.get(id) {
                        let (bytes, h) = item_bytes(it);
                        if written.1.get(id) != Some(&h) {
                            changed.push((id.clone(), bytes, h));
                        }
                    }
                }
            }
            // The files are written with the library unlocked.
            for (id, bytes, h) in changed.drain(..) {
                write_atomic(&dir.join(format!("{id}.json")), &bytes)?;
                written.1.insert(id, h);
            }
        }
        let live: std::collections::HashSet<&String> = ids.iter().collect();
        let gone: Vec<String> = written.1.keys().filter(|k| !live.contains(k)).cloned().collect();
        for id in gone {
            let _ = std::fs::remove_file(dir.join(format!("{id}.json")));
            written.1.remove(&id);
        }
        Ok(())
    }

    /// Save every half second while there are changes.
    pub fn start_saver(&self) {
        let me = self.clone();
        std::thread::Builder::new()
            .name("kept-saver".into())
            .spawn(move || {
                // Every half second while there are changes, backing off for big libraries so
                // saving never takes more than a fifth of the time.
                let mut wait = Duration::from_millis(500);
                loop {
                    std::thread::sleep(wait);
                    let t = std::time::Instant::now();
                    me.save_now();
                    wait = (t.elapsed() * 4).max(Duration::from_millis(500));
                }
            })
            .ok();
    }

    pub fn root(&self) -> PathBuf {
        self.lock().root.clone()
    }
}

const WELCOME: &str = "# Welcome to Kept\n\nKept is your visual library: screenshots, websites, motion, references and notes.\n\n- **Drop** files or folders anywhere in the window, or **paste** (Ctrl+V) images, files and links.\n- Save from the browser with the **Kept extension**: hover an image and press Save, drag images to the dock, Alt+right-click, or capture an area, the visible page or the full page.\n- Organise with **folders** (an item can be in many), **tags**, **ratings** and **smart folders**.\n- Press **Space** for Quick Look, **Ctrl+F** to search and **F** for the filter bar.\n- Every item has a short **description for agents**. Agents reach your library through the local API (http://127.0.0.1:47821/api) or the MCP server (`kept.exe mcp`).\n";

#[cfg(test)]
mod split_tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("kept-test-{name}-{}", new_id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    fn item(id: &str, name: &str, modified: i64) -> Item {
        Item { id: id.into(), name: name.into(), modified, added: 1, ..Default::default() }
    }

    #[test]
    fn moves_an_old_library_into_item_files() {
        let root = temp("migrate");
        let old = LibraryData { version: 2, name: "Old".into(), items: vec![item("A1", "first", 5), item("B2", "second", 6)], ..Default::default() };
        std::fs::write(root.join(LIBRARY_FILE), serde_json::to_vec(&old).unwrap()).unwrap();
        let lib = Library::open(&root).unwrap();
        assert_eq!(lib.data.items.len(), 2);
        assert!(root.join(ITEMS_DIR).join("A1.json").is_file());
        assert!(root.join(ITEMS_DIR).join("B2.json").is_file());
        assert!(root.join("library.v2-backup.json").is_file());
        let head: Value = serde_json::from_slice(&std::fs::read(root.join(LIBRARY_FILE)).unwrap()).unwrap();
        assert!(head.get("items").is_none(), "library.json keeps no items");
        assert_eq!(head["version"], 3);
        // Opening again reads the item files.
        let again = Library::open(&root).unwrap();
        assert_eq!(again.get("B2").map(|i| i.name.as_str()), Some("second"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_newer_conflicted_copy_wins_and_is_kept_aside() {
        let root = temp("conflict");
        Library::open(&root).unwrap();
        let dir = root.join(ITEMS_DIR);
        std::fs::write(dir.join("C3.json"), serde_json::to_vec(&item("C3", "mine", 10)).unwrap()).unwrap();
        std::fs::write(dir.join("C3 (conflicted copy 2026-12-25).json"), serde_json::to_vec(&item("C3", "theirs, newer", 20)).unwrap()).unwrap();
        let lib = Library::open(&root).unwrap();
        assert_eq!(lib.get("C3").map(|i| i.name.as_str()), Some("theirs, newer"));
        let on_disk: Item = serde_json::from_slice(&std::fs::read(dir.join("C3.json")).unwrap()).unwrap();
        assert_eq!(on_disk.name, "theirs, newer", "the winner is written to C3.json");
        assert!(dir.join(".conflicts").read_dir().unwrap().count() >= 1, "the other version is kept, not deleted");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn saves_only_what_changed() {
        let root = temp("save");
        let lib = Library::open(&root).unwrap();
        let store = Store::new(lib);
        let id = store.edit(|lib| lib.add_note("hello", &AddOpts::default()));
        store.save_now();
        let dir = root.join(ITEMS_DIR);
        let f = dir.join(format!("{id}.json"));
        assert!(f.is_file());
        let head_before = std::fs::metadata(root.join(LIBRARY_FILE)).unwrap().modified().unwrap();
        let other = store.edit(|lib| lib.add_note("other", &AddOpts::default()));
        store.save_now();
        let first_mtime = std::fs::metadata(&f).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));
        store.edit(|lib| {
            lib.get_mut(&other).unwrap().name = "renamed".into();
        });
        store.save_now();
        assert_eq!(std::fs::metadata(&f).unwrap().modified().unwrap(), first_mtime, "an untouched item isn't rewritten");
        assert_eq!(std::fs::metadata(root.join(LIBRARY_FILE)).unwrap().modified().unwrap(), head_before, "library.json isn't rewritten for an item");
        let renamed: Item = serde_json::from_slice(&std::fs::read(dir.join(format!("{other}.json"))).unwrap()).unwrap();
        assert_eq!(renamed.name, "renamed");
        // Gone from the library, gone from disk.
        store.edit(|lib| {
            lib.data.items.retain(|i| i.id != other);
            lib.reindex();
        });
        store.save_now();
        assert!(!dir.join(format!("{other}.json")).exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}
