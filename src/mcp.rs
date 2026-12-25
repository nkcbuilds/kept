//! `kept mcp`: a Model Context Protocol server on stdio, so agents (Claude Code, Claude
//! Desktop, Cursor, Codex, …) can search, visually inspect, annotate and organize the library.
//!
//! Supports MCP tools (with readOnly/destructive annotations), resources (`kept://context`,
//! `kept://stats`, `kept://folders`, `kept://tags`, `kept://item/{id}`), and prompts.
//!
//! Routing is dynamic and self-healing: whenever Kept is running, calls go through its local
//! HTTP API so the window updates live and there is never a second writer on `library.json`.
//! If Kept is closed, the server opens the library on disk (reloading whenever `library.json`
//! changes) and processes thumbnails/metadata inline. If Kept starts or restarts later, the
//! server automatically reconnects without restarting the agent session.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde_json::{Value, json};

use crate::library::{ITEMS_DIR, LIBRARY_FILE, Library, Store};

/// When the library last changed on disk: library.json, or the items folder (whose own time
/// moves whenever an item's file is written, added or removed).
fn library_mtime(path: &std::path::Path) -> Option<std::time::SystemTime> {
    let a = std::fs::metadata(path.join(LIBRARY_FILE)).and_then(|m| m.modified()).ok();
    let b = std::fs::metadata(path.join(ITEMS_DIR)).and_then(|m| m.modified()).ok();
    a.max(b)
}
use crate::server::{self, Req};
use crate::settings::Settings;

struct Backend {
    agent: ureq::Agent,
    /// Last port where a live Kept instance answered `/api/ping`.
    port: Option<u16>,
    /// Offline library cache: `(path, store, library.json mtime)`. Dropped as soon as a live
    /// Kept HTTP instance is detected so there are never two concurrent writers.
    local: Option<(PathBuf, Store, Option<SystemTime>)>,
}

impl Backend {
    fn new() -> Backend {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_millis(350))
            .timeout(Duration::from_secs(120))
            .build();
        Backend { agent, port: None, local: None }
    }

    /// Check whether a running Kept instance matches the desired library (when `KEPT_LIBRARY`
    /// is explicitly set) or is any running Kept instance otherwise.
    fn probe_port(&self, p: u16, want_lib: Option<&Path>) -> bool {
        let Ok(resp) = self.agent.get(&format!("http://127.0.0.1:{p}/api/ping")).timeout(Duration::from_millis(350)).call() else {
            return false;
        };
        let Ok(v) = resp.into_json::<Value>() else { return false };
        if v["app"] != "Kept" {
            return false;
        }
        if let Some(want) = want_lib {
            let Some(got) = v["libraryPath"].as_str() else { return false };
            let got = std::fs::canonicalize(got).unwrap_or_else(|_| PathBuf::from(got));
            let want = std::fs::canonicalize(want).unwrap_or_else(|_| want.to_path_buf());
            return got == want;
        }
        true
    }

    fn find_http(&mut self) -> Option<u16> {
        let explicit = std::env::var_os("KEPT_LIBRARY").map(|_| Settings::load().library_path());
        if let Some(p) = self.port
            && self.probe_port(p, explicit.as_deref())
        {
            return Some(p);
        }
        self.port = None;
        for p in server::DEFAULT_PORT..server::DEFAULT_PORT + server::PORT_RANGE {
            if self.probe_port(p, explicit.as_deref()) {
                self.port = Some(p);
                // Kept is running now: drop any offline copy so we never split-brain.
                self.local = None;
                return Some(p);
            }
        }
        None
    }

    fn http_call(&self, port: u16, method: &str, path: &str, body: &Option<Value>) -> Result<Value, HttpErr> {
        let url = format!("http://127.0.0.1:{port}{path}");
        let req = self.agent.request(method, &url);
        let resp = match body {
            Some(b) => req.send_json(b.clone()),
            None => req.call(),
        };
        match resp {
            Ok(r) => r.into_json::<Value>().map_err(|e| HttpErr::App(e.to_string())),
            Err(ureq::Error::Status(_, r)) => {
                let v: Value = r.into_json().unwrap_or(json!({ "error": "request failed" }));
                Err(HttpErr::App(v["error"].as_str().unwrap_or("request failed").to_string()))
            }
            Err(ureq::Error::Transport(_)) => Err(HttpErr::Transport),
        }
    }

    fn ensure_local(&mut self) -> Result<&Store, String> {
        let path = Settings::load().library_path();
        let mtime = library_mtime(&path);
        let reuse = self
            .local
            .as_ref()
            .is_some_and(|(p, _, mt)| *p == path && *mt == mtime);
        if !reuse {
            let lib = Library::open(&path).map_err(|e| format!("cannot open library {}: {e}", path.display()))?;
            self.local = Some((path, Store::new(lib), mtime));
        }
        Ok(&self.local.as_ref().expect("just set").1)
    }

    fn call(&mut self, method: &str, path: &str, body: Option<Value>) -> Result<Value, String> {
        // Prefer a live Kept instance; if a cached port went away (Kept restarted/closed),
        // re-probe once before falling back to local mode.
        if let Some(p) = self.find_http() {
            match self.http_call(p, method, path, &body) {
                Ok(v) => return Ok(v),
                Err(HttpErr::App(e)) => return Err(e),
                Err(HttpErr::Transport) => {
                    self.port = None;
                    if let Some(p2) = self.find_http() {
                        match self.http_call(p2, method, path, &body) {
                            Ok(v) => return Ok(v),
                            Err(HttpErr::App(e)) => return Err(e),
                            Err(HttpErr::Transport) => self.port = None,
                        }
                    }
                }
            }
        }
        let store = self.ensure_local()?;
        let (p, qs) = path.split_once('?').unwrap_or((path, ""));
        let req = Req::new(method, p, qs, body.map(|b| serde_json::to_vec(&b).unwrap_or_default()).unwrap_or_default());
        let r = server::route_json(&req, store);
        store.save_now();
        // Record the mtime we just wrote so the next offline call doesn't re-parse needlessly.
        if let Some((lib_path, _, mt)) = &mut self.local {
            *mt = library_mtime(&lib_path);
        }
        r
    }

    fn flush(&self) {
        if let Some((_, store, _)) = &self.local {
            store.save_now();
        }
    }
}

enum HttpErr {
    App(String),
    Transport,
}

fn enc(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn read_only() -> Value {
    json!({ "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false })
}
fn write_local() -> Value {
    json!({ "readOnlyHint": false, "destructiveHint": false, "idempotentHint": false, "openWorldHint": false })
}
fn write_idempotent() -> Value {
    json!({ "readOnlyHint": false, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false })
}
fn write_open() -> Value {
    json!({ "readOnlyHint": false, "destructiveHint": false, "idempotentHint": false, "openWorldHint": true })
}
fn destructive() -> Value {
    json!({ "readOnlyHint": false, "destructiveHint": true, "idempotentHint": true, "openWorldHint": false })
}

fn tools() -> Value {
    let str_arr = json!({ "type": "array", "items": { "type": "string" } });
    json!([
        {
            "name": "get_current_context",
            "description": "See what the user currently has open and selected in the Kept desktop window (active view, search query, and selected items). Call this first when the user refers to 'what I selected', 'these references', or 'what I'm looking at in Kept'. Set include_images to also receive labeled thumbnails of up to 4 selected items.",
            "annotations": read_only(),
            "inputSchema": { "type": "object", "properties": {
                "include_images": { "type": "boolean", "default": false, "description": "Attach labeled thumbnails of up to 4 selected items so you can inspect them visually" }
            } }
        },
        {
            "name": "get_library_stats",
            "description": "Get an overview of the Kept library: total item count, counts by type, inbox/untagged/liked/trash/duplicate counts, folder count, total size, and top 25 tags.",
            "annotations": read_only(),
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "search_library",
            "description": "Search the user's Kept visual-inspiration library (images, videos, websites, notes). Supports words, \"quoted phrases\", #tag, -#tag, -word, type:image, ext:psd, rating:4, is:liked, is:untagged, is:inbox. Set include_images to visually inspect the top 4 hits in the same call.",
            "annotations": read_only(),
            "inputSchema": { "type": "object", "properties": {
                "query": { "type": "string", "description": "Search query (supports \"phrases\", #tag, -#tag, -word, type:, ext:, rating:, is:liked|untagged|inbox)" },
                "type": { "type": "string", "enum": ["image", "video", "audio", "link", "note", "file"] },
                "tag": { "type": "string", "description": "Comma-separated tags that must all be present" },
                "folder": { "type": "string", "description": "Folder name or id (includes subfolders)" },
                "smart_folder": { "type": "string" },
                "min_rating": { "type": "integer", "minimum": 0, "maximum": 5 },
                "color": { "type": "string", "description": "Hex colour like #ff5500; matches item palettes" },
                "liked": { "type": "boolean", "description": "Only return liked/hearted items" },
                "untagged": { "type": "boolean", "description": "Only return items with no tags" },
                "uncategorized": { "type": "boolean", "description": "Only return items not in any folder (Inbox)" },
                "sort": { "type": "string", "enum": ["added", "modified", "name", "rating", "size", "random"] },
                "limit": { "type": "integer", "default": 20 },
                "offset": { "type": "integer", "default": 0 },
                "include_images": { "type": "boolean", "default": false, "description": "Also attach labeled thumbnails for up to the first 4 matching items" }
            } }
        },
        {
            "name": "get_item",
            "description": "Get one item by id with all fields. Set include_image to also receive its thumbnail so you can see it (set full_size for higher detail).",
            "annotations": read_only(),
            "inputSchema": { "type": "object", "required": ["id"], "properties": {
                "id": { "type": "string" },
                "include_image": { "type": "boolean", "default": false },
                "full_size": { "type": "boolean", "default": false, "description": "When include_image is true, send the larger Quick Look preview or original instead of the small thumbnail" }
            } }
        },
        {
            "name": "inspect_items",
            "description": "Fetch metadata and labeled preview images for up to 6 items in a single call. Prefer this over calling get_item(include_image=true) in a loop when comparing references.",
            "annotations": read_only(),
            "inputSchema": { "type": "object", "required": ["ids"], "properties": {
                "ids": str_arr,
                "full_size": { "type": "boolean", "default": false, "description": "Send larger Quick Look previews instead of compact thumbnails" }
            } }
        },
        { "name": "list_folders", "description": "List folders (with full paths, auto-tags, descriptions and item counts).", "annotations": read_only(), "inputSchema": { "type": "object", "properties": {} } },
        { "name": "list_tags", "description": "List tags with item counts.", "annotations": read_only(), "inputSchema": { "type": "object", "properties": {} } },
        { "name": "list_smart_folders", "description": "List smart folders and their rules.", "annotations": read_only(), "inputSchema": { "type": "object", "properties": {} } },
        {
            "name": "save_link",
            "description": "Save a website or page to the library. Kept fetches its title and preview image.",
            "annotations": write_open(),
            "inputSchema": { "type": "object", "required": ["url"], "properties": {
                "url": { "type": "string" }, "name": { "type": "string" },
                "description": { "type": "string", "description": "What it is and why it matters, written for agents" },
                "notes": { "type": "string" }, "tags": str_arr, "folders": str_arr } }
        },
        {
            "name": "save_image",
            "description": "Save an image or video from a URL or a local file path into the library.",
            "annotations": write_open(),
            "inputSchema": { "type": "object", "properties": {
                "url": { "type": "string" }, "path": { "type": "string" }, "page_url": { "type": "string" },
                "name": { "type": "string" }, "description": { "type": "string" }, "notes": { "type": "string" },
                "tags": str_arr, "folders": str_arr } }
        },
        {
            "name": "save_note",
            "description": "Save a Markdown note to the library.",
            "annotations": write_local(),
            "inputSchema": { "type": "object", "required": ["text"], "properties": {
                "text": { "type": "string" }, "name": { "type": "string" }, "description": { "type": "string" },
                "tags": str_arr, "folders": str_arr } }
        },
        {
            "name": "update_item",
            "description": "Change an item: name, description (for agents), notes, url, rating (0-5), liked, tags or folders. Folders are names or ids; unknown names are created.",
            "annotations": write_idempotent(),
            "inputSchema": { "type": "object", "required": ["id"], "properties": {
                "id": { "type": "string" }, "name": { "type": "string" }, "description": { "type": "string" },
                "notes": { "type": "string" }, "url": { "type": "string" }, "rating": { "type": "integer", "minimum": 0, "maximum": 5 },
                "liked": { "type": "boolean" },
                "tags": str_arr, "add_tags": str_arr, "remove_tags": str_arr,
                "folders": str_arr, "add_folders": str_arr, "remove_folders": str_arr } }
        },
        {
            "name": "batch_update_items",
            "description": "Apply the same change (add/remove tags or folders, set rating or liked) to many items in one atomic operation. Prefer this over calling update_item in a loop.",
            "annotations": write_idempotent(),
            "inputSchema": { "type": "object", "required": ["ids"], "properties": {
                "ids": str_arr,
                "rating": { "type": "integer", "minimum": 0, "maximum": 5 },
                "liked": { "type": "boolean" },
                "tags": str_arr, "add_tags": str_arr, "remove_tags": str_arr,
                "folders": str_arr, "add_folders": str_arr, "remove_folders": str_arr } }
        },
        {
            "name": "create_folder",
            "description": "Create a folder, optionally inside another and with tags added to everything put in it.",
            "annotations": write_local(),
            "inputSchema": { "type": "object", "required": ["name"], "properties": {
                "name": { "type": "string" }, "parent": { "type": "string" }, "auto_tags": str_arr, "description": { "type": "string" } } }
        },
        {
            "name": "update_folder",
            "description": "Rename a folder, move it under another parent (empty string for top level), or update its description, auto_tags, color or icon.",
            "annotations": write_idempotent(),
            "inputSchema": { "type": "object", "required": ["id"], "properties": {
                "id": { "type": "string", "description": "Folder id or name" },
                "name": { "type": "string" }, "parent": { "type": "string" },
                "description": { "type": "string" }, "auto_tags": str_arr,
                "color": { "type": "string" }, "icon": { "type": "string" } } }
        },
        {
            "name": "find_similar",
            "description": "Find pictures in the library that look like the given item (near-identical crops, recolours, resized copies), nearest first.",
            "annotations": read_only(),
            "inputSchema": { "type": "object", "required": ["id"], "properties": { "id": { "type": "string" }, "limit": { "type": "integer", "default": 20 } } }
        },
        {
            "name": "list_duplicates",
            "description": "List items whose file is in the library more than once (same bytes), copies next to each other.",
            "annotations": read_only(),
            "inputSchema": { "type": "object", "properties": { "limit": { "type": "integer", "default": 100 } } }
        },
        {
            "name": "add_comment",
            "description": "Pin a comment to an item's picture: to an area given in fractions of the picture (x, y, w, h from 0 to 1), to a point (w and h 0), or to the whole picture (no area). The user sees it in Quick Look.",
            "annotations": write_local(),
            "inputSchema": { "type": "object", "required": ["id", "text"], "properties": {
                "id": { "type": "string" }, "text": { "type": "string" },
                "x": { "type": "number" }, "y": { "type": "number" }, "w": { "type": "number" }, "h": { "type": "number" } } }
        },
        {
            "name": "delete_comment",
            "description": "Remove a pinned comment from an item by its comment_id.",
            "annotations": destructive(),
            "inputSchema": { "type": "object", "required": ["id", "comment_id"], "properties": {
                "id": { "type": "string" }, "comment_id": { "type": "string" } } }
        },
        {
            "name": "trash_item",
            "description": "Move an item to Kept's trash (can be undone with restore_item or from the app).",
            "annotations": destructive(),
            "inputSchema": { "type": "object", "required": ["id"], "properties": { "id": { "type": "string" } } }
        },
        {
            "name": "restore_item",
            "description": "Restore a trashed item back to the library.",
            "annotations": write_idempotent(),
            "inputSchema": { "type": "object", "required": ["id"], "properties": { "id": { "type": "string" } } }
        }
    ])
}

fn resources() -> Value {
    json!([
        {
            "uri": "kept://context",
            "name": "Current Kept selection & view",
            "description": "Live snapshot of what the user currently has open and selected in the Kept desktop window.",
            "mimeType": "application/json"
        },
        {
            "uri": "kept://stats",
            "name": "Library stats & top tags",
            "description": "Overview of item counts by type, inbox/untagged/liked counts, and top tags.",
            "mimeType": "application/json"
        },
        {
            "uri": "kept://folders",
            "name": "Collections",
            "description": "All collections (folders) with hierarchy paths, descriptions, auto-tags and counts.",
            "mimeType": "application/json"
        },
        {
            "uri": "kept://tags",
            "name": "Tags",
            "description": "All tags in the library with item counts.",
            "mimeType": "application/json"
        }
    ])
}

fn resource_templates() -> Value {
    json!([
        {
            "uriTemplate": "kept://item/{id}",
            "name": "Kept item",
            "description": "Full JSON metadata, file paths, palette and pinned comments for one item.",
            "mimeType": "application/json"
        }
    ])
}

fn read_resource(be: &mut Backend, uri: &str) -> Result<Value, (i64, String)> {
    let api_path = match uri {
        "kept://context" => "/api/context".to_string(),
        "kept://stats" => "/api/stats".to_string(),
        "kept://folders" => "/api/folders".to_string(),
        "kept://tags" => "/api/tags".to_string(),
        u if u.starts_with("kept://item/") => {
            let id = &u["kept://item/".len()..];
            if id.is_empty() {
                return Err((-32602, "missing item id".into()));
            }
            format!("/api/items/{}", enc(id))
        }
        _ => return Err((-32002, format!("Unknown resource URI: {uri}"))),
    };
    let v = be.call("GET", &api_path, None).map_err(|e| (-32000, e))?;
    Ok(json!({
        "contents": [{
            "uri": uri,
            "mimeType": "application/json",
            "text": serde_json::to_string_pretty(&v).unwrap_or_default()
        }]
    }))
}

fn prompts() -> Value {
    json!([
        {
            "name": "use-selected-references",
            "description": "Inspect the items currently selected in Kept and extract layout, colour palette, typography, and interaction cues to guide design/code work.",
            "arguments": []
        },
        {
            "name": "organize-inbox",
            "description": "Review uncategorized or untagged items in Kept, write concise agent-facing descriptions, and file them into collections with tags.",
            "arguments": [
                { "name": "limit", "description": "Max items to review (default 15)", "required": false }
            ]
        },
        {
            "name": "design-brief-from-collection",
            "description": "Synthesize a structured frontend design brief (palette, visual patterns, references and pinned comments) from a Kept collection.",
            "arguments": [
                { "name": "folder", "description": "Collection name or id", "required": true }
            ]
        }
    ])
}

fn get_prompt(name: &str, args: &Value) -> Result<Value, (i64, String)> {
    let text = match name {
        "use-selected-references" => {
            "Call `get_current_context` with `include_images: true` to inspect what I currently have selected in Kept. \
             Review their palettes, agent descriptions, notes, and any pinned Quick Look comments, then summarize the key \
             visual cues (layout, colour tokens, typography, motion/surface feel) before proposing or writing code."
                .to_string()
        }
        "organize-inbox" => {
            let limit = args["limit"].as_str().and_then(|s| s.parse::<u64>().ok()).or(args["limit"].as_u64()).unwrap_or(15);
            format!(
                "First call `list_folders` and `list_tags` to see my existing taxonomy, then call `search_library` with \
                 `uncategorized: true` (and `limit: {limit}`). Use `inspect_items` to look at the visuals in small batches, \
                 propose concise agent-facing descriptions, tags, and collections for each item, and apply bulk tags/folders \
                 with `batch_update_items` and per-item descriptions with `update_item`."
            )
        }
        "design-brief-from-collection" => {
            let folder = args["folder"].as_str().unwrap_or("").trim();
            if folder.is_empty() {
                return Err((-32602, "folder argument is required".into()));
            }
            format!(
                "Search my Kept collection `{folder}` using `search_library(folder: \"{folder}\", include_images: true, limit: 20)`. \
                 Inspect key references and their pinned comments/palettes, then produce a concrete frontend design brief covering: \
                 (1) layout structure & rhythm, (2) exact colour palette & surface hierarchy, (3) typography & density, and \
                 (4) standout micro-interactions noted in descriptions or comments."
            )
        }
        _ => return Err((-32602, format!("Unknown prompt: {name}"))),
    };
    Ok(json!({
        "description": name,
        "messages": [{
            "role": "user",
            "content": { "type": "text", "text": text }
        }]
    }))
}

/// Read an item's image file for MCP image content (preferring the compact thumbnail unless
/// `full_size` is requested).
fn item_image_block(v: &Value, full_size: bool) -> Option<Value> {
    let candidates: [Option<&str>; 3] = if full_size {
        [
            v["preview"].as_str(),
            v["file"].as_str().filter(|_| v["type"] == "image"),
            v["thumbnail"].as_str(),
        ]
    } else {
        [
            v["thumbnail"].as_str(),
            v["preview"].as_str(),
            v["file"].as_str().filter(|_| v["type"] == "image"),
        ]
    };
    let max_bytes = if full_size { 6 * 1024 * 1024 } else { 2 * 1024 * 1024 };
    for p in candidates.into_iter().flatten() {
        let Ok(meta) = std::fs::metadata(p) else { continue };
        if meta.len() == 0 || meta.len() > max_bytes {
            continue;
        }
        let Ok(bytes) = std::fs::read(p) else { continue };
        let mime = match crate::library::sniff_ext(&bytes) {
            "png" => "image/png",
            "gif" => "image/gif",
            "webp" => "image/webp",
            "jpg" => "image/jpeg",
            _ => continue,
        };
        return Some(json!({ "type": "image", "data": b64_encode(&bytes), "mimeType": mime }));
    }
    None
}

/// Append labeled image blocks for up to `max_images` items so the model knows exactly which
/// image corresponds to which item id/name.
fn append_labeled_images(out: &mut Vec<Value>, items: &[Value], max_images: usize, full_size: bool) {
    let mut attached = 0usize;
    for it in items {
        if attached >= max_images {
            break;
        }
        if let Some(img) = item_image_block(it, full_size) {
            attached += 1;
            let id = it["id"].as_str().unwrap_or("");
            let name = it["name"].as_str().unwrap_or("Untitled");
            out.push(json!({ "type": "text", "text": format!("Image {attached}: {name} (id: {id})") }));
            out.push(img);
        }
    }
}

fn patch_body(a: &Value) -> Value {
    let mut body = json!({});
    for (k, key) in [
        ("name", "name"),
        ("description", "description"),
        ("notes", "notes"),
        ("url", "url"),
        ("rating", "rating"),
        ("liked", "liked"),
        ("tags", "tags"),
        ("add_tags", "addTags"),
        ("remove_tags", "removeTags"),
        ("folders", "folders"),
        ("add_folders", "addFolders"),
        ("remove_folders", "removeFolders"),
    ] {
        if !a[k].is_null() {
            body[key] = a[k].clone();
        }
    }
    body
}

fn call_tool(be: &mut Backend, name: &str, a: &Value) -> Result<Vec<Value>, String> {
    let s = |k: &str| a[k].as_str().unwrap_or("").to_string();
    let text = |v: Value| vec![json!({ "type": "text", "text": serde_json::to_string_pretty(&v).unwrap_or_default() })];
    match name {
        "get_current_context" => {
            let v = be.call("GET", "/api/context", None)?;
            let mut out = text(v.clone());
            if a["include_images"].as_bool() == Some(true)
                && let Some(items) = v["selectedItems"].as_array()
            {
                append_labeled_images(&mut out, items, 4, false);
            }
            Ok(out)
        }
        "get_library_stats" => be.call("GET", "/api/stats", None).map(text),
        "search_library" => {
            let mut q = format!(
                "/api/items?q={}&limit={}&offset={}",
                enc(&s("query")),
                a["limit"].as_u64().unwrap_or(20),
                a["offset"].as_u64().unwrap_or(0)
            );
            for (k, key) in [("type", "type"), ("tag", "tag"), ("folder", "folder"), ("smart_folder", "smart"), ("color", "color"), ("sort", "sort")] {
                if let Some(v) = a[k].as_str().filter(|v| !v.is_empty()) {
                    q.push_str(&format!("&{key}={}", enc(v)));
                }
            }
            if let Some(r) = a["min_rating"].as_u64() {
                q.push_str(&format!("&rating={r}"));
            }
            for (k, key) in [("liked", "liked"), ("untagged", "untagged"), ("uncategorized", "uncategorized")] {
                if a[k].as_bool() == Some(true) {
                    q.push_str(&format!("&{key}=1"));
                }
            }
            let v = be.call("GET", &q, None)?;
            let mut out = text(v.clone());
            if a["include_images"].as_bool() == Some(true)
                && let Some(items) = v["items"].as_array()
            {
                append_labeled_images(&mut out, items, 4, false);
            }
            Ok(out)
        }
        "get_item" => {
            let v = be.call("GET", &format!("/api/items/{}", enc(&s("id"))), None)?;
            let mut out = text(v.clone());
            if a["include_image"].as_bool() == Some(true)
                && let Some(img) = item_image_block(&v, a["full_size"].as_bool() == Some(true))
            {
                out.push(img);
            }
            Ok(out)
        }
        "inspect_items" => {
            let ids: Vec<String> = a["ids"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|x| x.as_str().map(str::to_string))
                .take(6)
                .collect();
            if ids.is_empty() {
                return Err("ids is required (up to 6 item ids)".into());
            }
            let full = a["full_size"].as_bool() == Some(true);
            let mut items = Vec::with_capacity(ids.len());
            for id in &ids {
                if let Ok(v) = be.call("GET", &format!("/api/items/{}", enc(id)), None) {
                    items.push(v);
                }
            }
            let mut out = text(json!({ "count": items.len(), "items": items }));
            append_labeled_images(&mut out, &items, 6, full);
            Ok(out)
        }
        "list_folders" => be.call("GET", "/api/folders", None).map(text),
        "list_tags" => be.call("GET", "/api/tags", None).map(text),
        "list_smart_folders" => be.call("GET", "/api/smart-folders", None).map(text),
        "save_link" => be
            .call(
                "POST",
                "/api/save",
                Some(json!({ "kind": "link", "url": s("url"), "name": a["name"], "description": a["description"], "notes": a["notes"], "tags": a["tags"], "folders": a["folders"], "origin": "agent" })),
            )
            .map(text),
        "save_image" => {
            let mut body = json!({ "kind": "image", "name": a["name"], "description": a["description"], "notes": a["notes"], "tags": a["tags"], "folders": a["folders"], "pageUrl": a["page_url"], "origin": "agent" });
            if let Some(p) = a["path"].as_str().filter(|p| !p.is_empty()) {
                body["path"] = json!(p);
            } else if let Some(u) = a["url"].as_str().filter(|u| !u.is_empty()) {
                body["srcUrl"] = json!(u);
            } else {
                return Err("give url or path".into());
            }
            be.call("POST", "/api/save", Some(body)).map(text)
        }
        "save_note" => be
            .call(
                "POST",
                "/api/save",
                Some(json!({ "kind": "note", "text": s("text"), "name": a["name"], "description": a["description"], "tags": a["tags"], "folders": a["folders"], "origin": "agent" })),
            )
            .map(text),
        "update_item" => be.call("PATCH", &format!("/api/items/{}", enc(&s("id"))), Some(patch_body(a))).map(text),
        "batch_update_items" => {
            let mut body = patch_body(a);
            body["ids"] = a["ids"].clone();
            be.call("POST", "/api/items/batch", Some(body)).map(text)
        }
        "create_folder" => be
            .call(
                "POST",
                "/api/folders",
                Some(json!({ "name": s("name"), "parent": a["parent"], "autoTags": a["auto_tags"], "description": a["description"] })),
            )
            .map(text),
        "update_folder" => {
            let mut body = json!({});
            for (k, key) in [
                ("name", "name"),
                ("parent", "parent"),
                ("description", "description"),
                ("auto_tags", "autoTags"),
                ("color", "color"),
                ("icon", "icon"),
            ] {
                if !a[k].is_null() {
                    body[key] = a[k].clone();
                }
            }
            be.call("PATCH", &format!("/api/folders/{}", enc(&s("id"))), Some(body)).map(text)
        }
        "trash_item" => be.call("DELETE", &format!("/api/items/{}", enc(&s("id"))), None).map(text),
        "restore_item" => be.call("POST", &format!("/api/items/{}/restore", enc(&s("id"))), None).map(text),
        "find_similar" => be.call("GET", &format!("/api/items?similar={}&limit={}", enc(&s("id")), a["limit"].as_u64().unwrap_or(20)), None).map(text),
        "list_duplicates" => be.call("GET", &format!("/api/items?duplicates=1&limit={}", a["limit"].as_u64().unwrap_or(100)), None).map(text),
        "add_comment" => be
            .call(
                "POST",
                &format!("/api/items/{}/comments", enc(&s("id"))),
                Some(json!({ "text": s("text"), "x": a["x"], "y": a["y"], "w": a["w"], "h": a["h"] })),
            )
            .map(text),
        "delete_comment" => be.call("DELETE", &format!("/api/items/{}/comments/{}", enc(&s("id")), enc(&s("comment_id"))), None).map(text),
        _ => Err(format!("unknown tool {name}")),
    }
}

pub fn run() {
    let mut be = Backend::new();
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let Ok(msg) = serde_json::from_str::<Value>(&line) else {
            let _ = writeln!(out, "{}", json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": "Parse error" } }));
            let _ = out.flush();
            continue;
        };
        let id = msg.get("id").cloned();
        let method = msg["method"].as_str().unwrap_or("");
        let result: Result<Value, (i64, String)> = match method {
            "initialize" => Ok(json!({
                "protocolVersion": msg["params"]["protocolVersion"].as_str().unwrap_or("2025-06-18"),
                "capabilities": { "tools": {}, "resources": {}, "prompts": {} },
                "serverInfo": { "name": "kept", "title": "Kept library", "version": env!("CARGO_PKG_VERSION") },
                "instructions": "Kept is the user's visual-inspiration library. Use get_current_context (or kept://context) to see what the user has open or selected in Kept right now, search_library (with include_images: true) or inspect_items to browse visuals in fewer turns, batch_update_items when organizing many items, and save useful finds with a clear agent-facing description and tags."
            })),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": tools() })),
            "tools/call" => {
                let name = msg["params"]["name"].as_str().unwrap_or("");
                let args = msg["params"]["arguments"].clone();
                match call_tool(&mut be, name, &args) {
                    Ok(content) => Ok(json!({ "content": content })),
                    Err(e) => Ok(json!({ "content": [{ "type": "text", "text": e }], "isError": true })),
                }
            }
            "resources/list" => Ok(json!({ "resources": resources() })),
            "resources/templates/list" => Ok(json!({ "resourceTemplates": resource_templates() })),
            "resources/read" => {
                let uri = msg["params"]["uri"].as_str().unwrap_or("");
                read_resource(&mut be, uri)
            }
            "prompts/list" => Ok(json!({ "prompts": prompts() })),
            "prompts/get" => {
                let name = msg["params"]["name"].as_str().unwrap_or("");
                let args = msg["params"]["arguments"].clone();
                get_prompt(name, &args)
            }
            m if m.starts_with("notifications/") => continue,
            _ => Err((-32601, format!("Method not found: {method}"))),
        };
        let Some(id) = id else { continue };
        let reply = match result {
            Ok(r) => json!({ "jsonrpc": "2.0", "id": id, "result": r }),
            Err((code, message)) => json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }),
        };
        let _ = writeln!(out, "{reply}");
        let _ = out.flush();
    }
    be.flush();
}

pub fn b64_encode(b: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        s.push(T[(n >> 18) as usize & 63] as char);
        s.push(T[(n >> 12) as usize & 63] as char);
        s.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        s.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    s
}
