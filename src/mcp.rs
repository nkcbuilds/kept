//! `kept mcp`: a Model Context Protocol server on stdio, so agents (Claude Code, Claude
//! Desktop, Cursor, …) can search and add to the library.
//!
//! With Kept open, calls go through its local API, so the window updates live. With Kept
//! closed, the server opens the library itself.

use std::io::{BufRead, Write};

use serde_json::{Value, json};

use crate::library::{Library, Store};
use crate::server::{self, Req};
use crate::settings::Settings;

enum Backend {
    Http(u16),
    Local(Store),
}

impl Backend {
    fn connect() -> Backend {
        for p in server::DEFAULT_PORT..server::DEFAULT_PORT + server::PORT_RANGE {
            let ok = ureq::get(&format!("http://127.0.0.1:{p}/api/ping"))
                .timeout(std::time::Duration::from_millis(600))
                .call()
                .ok()
                .and_then(|r| r.into_json::<Value>().ok())
                .is_some_and(|v| v["app"] == "Kept");
            if ok {
                return Backend::Http(p);
            }
        }
        let path = Settings::load().library_path();
        let lib = Library::open(&path).unwrap_or_else(|e| {
            eprintln!("kept mcp: cannot open library {}: {e}", path.display());
            std::process::exit(1);
        });
        let store = Store::new(lib);
        Backend::Local(store)
    }

    fn call(&self, method: &str, path: &str, body: Option<Value>) -> Result<Value, String> {
        match self {
            Backend::Http(port) => {
                let url = format!("http://127.0.0.1:{port}{path}");
                let req = ureq::request(method, &url).timeout(std::time::Duration::from_secs(120));
                let resp = match body {
                    Some(b) => req.send_json(b),
                    None => req.call(),
                };
                match resp {
                    Ok(r) => r.into_json::<Value>().map_err(|e| e.to_string()),
                    Err(ureq::Error::Status(_, r)) => {
                        let v: Value = r.into_json().unwrap_or(json!({ "error": "request failed" }));
                        Err(v["error"].as_str().unwrap_or("request failed").to_string())
                    }
                    Err(e) => Err(e.to_string()),
                }
            }
            Backend::Local(store) => {
                let (p, qs) = path.split_once('?').unwrap_or((path, ""));
                let req = Req::new(method, p, qs, body.map(|b| serde_json::to_vec(&b).unwrap_or_default()).unwrap_or_default());
                let r = server::route_json(&req, store);
                store.save_now();
                r
            }
        }
    }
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

fn tools() -> Value {
    let str_arr = json!({ "type": "array", "items": { "type": "string" } });
    json!([
        {
            "name": "search_library",
            "description": "Search the user's Kept visual-inspiration library (images, videos, websites, notes). Matches names, agent descriptions, notes, URLs and tags. Use '#tag' to require a tag and '-word' to exclude. Returns items with absolute file paths you can open.",
            "inputSchema": { "type": "object", "properties": {
                "query": { "type": "string", "description": "Words to search for" },
                "type": { "type": "string", "enum": ["image", "video", "audio", "link", "note", "file"] },
                "tag": { "type": "string", "description": "Comma-separated tags that must all be present" },
                "folder": { "type": "string", "description": "Folder name or id (includes subfolders)" },
                "smart_folder": { "type": "string" },
                "min_rating": { "type": "integer", "minimum": 0, "maximum": 5 },
                "color": { "type": "string", "description": "Hex colour like #ff5500; matches item palettes" },
                "sort": { "type": "string", "enum": ["added", "modified", "name", "rating", "size", "random"] },
                "limit": { "type": "integer", "default": 20 }
            } }
        },
        {
            "name": "get_item",
            "description": "Get one item by id with all fields. Set include_image to also receive its thumbnail so you can see it.",
            "inputSchema": { "type": "object", "required": ["id"], "properties": {
                "id": { "type": "string" }, "include_image": { "type": "boolean", "default": false } } }
        },
        { "name": "list_folders", "description": "List folders (with full paths, auto-tags and item counts).", "inputSchema": { "type": "object", "properties": {} } },
        { "name": "list_tags", "description": "List tags with item counts.", "inputSchema": { "type": "object", "properties": {} } },
        { "name": "list_smart_folders", "description": "List smart folders and their rules.", "inputSchema": { "type": "object", "properties": {} } },
        {
            "name": "save_link",
            "description": "Save a website or page to the library. Kept fetches its title and preview image.",
            "inputSchema": { "type": "object", "required": ["url"], "properties": {
                "url": { "type": "string" }, "name": { "type": "string" },
                "description": { "type": "string", "description": "What it is and why it matters, written for agents" },
                "notes": { "type": "string" }, "tags": str_arr, "folders": str_arr } }
        },
        {
            "name": "save_image",
            "description": "Save an image or video from a URL or a local file path into the library.",
            "inputSchema": { "type": "object", "properties": {
                "url": { "type": "string" }, "path": { "type": "string" }, "page_url": { "type": "string" },
                "name": { "type": "string" }, "description": { "type": "string" }, "notes": { "type": "string" },
                "tags": str_arr, "folders": str_arr } }
        },
        {
            "name": "save_note",
            "description": "Save a Markdown note to the library.",
            "inputSchema": { "type": "object", "required": ["text"], "properties": {
                "text": { "type": "string" }, "name": { "type": "string" }, "description": { "type": "string" },
                "tags": str_arr, "folders": str_arr } }
        },
        {
            "name": "update_item",
            "description": "Change an item: name, description (for agents), notes, url, rating (0-5), liked, tags or folders. Folders are names or ids; unknown names are created.",
            "inputSchema": { "type": "object", "required": ["id"], "properties": {
                "id": { "type": "string" }, "name": { "type": "string" }, "description": { "type": "string" },
                "notes": { "type": "string" }, "url": { "type": "string" }, "rating": { "type": "integer", "minimum": 0, "maximum": 5 },
                "liked": { "type": "boolean" },
                "tags": str_arr, "add_tags": str_arr, "remove_tags": str_arr,
                "folders": str_arr, "add_folders": str_arr, "remove_folders": str_arr } }
        },
        {
            "name": "create_folder",
            "description": "Create a folder, optionally inside another and with tags added to everything put in it.",
            "inputSchema": { "type": "object", "required": ["name"], "properties": {
                "name": { "type": "string" }, "parent": { "type": "string" }, "auto_tags": str_arr } }
        },
        {
            "name": "find_similar",
            "description": "Find pictures in the library that look like the given item (near-identical crops, recolours, resized copies), nearest first.",
            "inputSchema": { "type": "object", "required": ["id"], "properties": { "id": { "type": "string" }, "limit": { "type": "integer", "default": 20 } } }
        },
        {
            "name": "list_duplicates",
            "description": "List items whose file is in the library more than once (same bytes), copies next to each other.",
            "inputSchema": { "type": "object", "properties": { "limit": { "type": "integer", "default": 100 } } }
        },
        {
            "name": "add_comment",
            "description": "Pin a comment to an item's picture: to an area given in fractions of the picture (x, y, w, h from 0 to 1), to a point (w and h 0), or to the whole picture (no area). The user sees it in Quick Look.",
            "inputSchema": { "type": "object", "required": ["id", "text"], "properties": {
                "id": { "type": "string" }, "text": { "type": "string" },
                "x": { "type": "number" }, "y": { "type": "number" }, "w": { "type": "number" }, "h": { "type": "number" } } }
        },
        {
            "name": "trash_item",
            "description": "Move an item to Kept's trash (it can be restored from the app).",
            "inputSchema": { "type": "object", "required": ["id"], "properties": { "id": { "type": "string" } } }
        }
    ])
}

fn call_tool(be: &Backend, name: &str, a: &Value) -> Result<Vec<Value>, String> {
    let s = |k: &str| a[k].as_str().unwrap_or("").to_string();
    let text = |v: Value| vec![json!({ "type": "text", "text": serde_json::to_string_pretty(&v).unwrap_or_default() })];
    match name {
        "search_library" => {
            let mut q = format!("/api/items?q={}&limit={}", enc(&s("query")), a["limit"].as_u64().unwrap_or(20));
            for (k, key) in [("type", "type"), ("tag", "tag"), ("folder", "folder"), ("smart_folder", "smart"), ("color", "color"), ("sort", "sort")] {
                if let Some(v) = a[k].as_str().filter(|v| !v.is_empty()) {
                    q.push_str(&format!("&{key}={}", enc(v)));
                }
            }
            if let Some(r) = a["min_rating"].as_u64() {
                q.push_str(&format!("&rating={r}"));
            }
            be.call("GET", &q, None).map(text)
        }
        "get_item" => {
            let v = be.call("GET", &format!("/api/items/{}", enc(&s("id"))), None)?;
            let mut out = text(v.clone());
            if a["include_image"].as_bool() == Some(true)
                && let Some(p) = v["thumbnail"].as_str().or(v["file"].as_str().filter(|_| v["type"] == "image"))
                && let Ok(bytes) = std::fs::read(p)
                && bytes.len() < 8 * 1024 * 1024
            {
                let mime = match crate::library::sniff_ext(&bytes) {
                    "png" => "image/png",
                    "gif" => "image/gif",
                    "webp" => "image/webp",
                    _ => "image/jpeg",
                };
                out.push(json!({ "type": "image", "data": b64_encode(&bytes), "mimeType": mime }));
            }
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
        "update_item" => {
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
            be.call("PATCH", &format!("/api/items/{}", enc(&s("id"))), Some(body)).map(text)
        }
        "create_folder" => be
            .call("POST", "/api/folders", Some(json!({ "name": s("name"), "parent": a["parent"], "autoTags": a["auto_tags"] })))
            .map(text),
        "trash_item" => be.call("DELETE", &format!("/api/items/{}", enc(&s("id"))), None).map(text),
        "find_similar" => be.call("GET", &format!("/api/items?similar={}&limit={}", enc(&s("id")), a["limit"].as_u64().unwrap_or(20)), None).map(text),
        "list_duplicates" => be.call("GET", &format!("/api/items?duplicates=1&limit={}", a["limit"].as_u64().unwrap_or(100)), None).map(text),
        "add_comment" => be
            .call(
                "POST",
                &format!("/api/items/{}/comments", enc(&s("id"))),
                Some(json!({ "text": s("text"), "x": a["x"], "y": a["y"], "w": a["w"], "h": a["h"] })),
            )
            .map(text),
        _ => Err(format!("unknown tool {name}")),
    }
}

pub fn run() {
    let be = Backend::connect();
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
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "kept", "title": "Kept library", "version": env!("CARGO_PKG_VERSION") },
                "instructions": "Kept is the user's visual-inspiration library. Search it for references before designing, and save useful finds with a clear agent-facing description and tags."
            })),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": tools() })),
            "tools/call" => {
                let name = msg["params"]["name"].as_str().unwrap_or("");
                let args = msg["params"]["arguments"].clone();
                match call_tool(&be, name, &args) {
                    Ok(content) => Ok(json!({ "content": content })),
                    Err(e) => Ok(json!({ "content": [{ "type": "text", "text": e }], "isError": true })),
                }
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
    if let Backend::Local(store) = &be {
        store.save_now();
    }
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
