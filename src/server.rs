//! The local HTTP API on 127.0.0.1, for the browser extension and AI agents.
//!
//! Web pages cannot use it: a request with a web `Origin` is refused, and the `Host` must be
//! loopback (against DNS rebinding). Browser extensions and local tools (no `Origin`) get in.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

use crate::filter::{self, Filters, Sort, SortKey, View};
use crate::library::{AddOpts, Patch, Store};
use crate::model::Kind;
use crate::ops;

pub const DEFAULT_PORT: u16 = 47821;
pub const PORT_RANGE: u16 = 5;
const MAX_BODY: usize = 400 * 1024 * 1024;

static PORT: AtomicU16 = AtomicU16::new(0);

/// The port the API listens on, 0 if it isn't running.
pub fn port() -> u16 {
    PORT.load(Ordering::Relaxed)
}

pub fn start(store: Store) {
    let mut listener = None;
    for p in DEFAULT_PORT..DEFAULT_PORT + PORT_RANGE {
        if let Ok(l) = TcpListener::bind(("127.0.0.1", p)) {
            PORT.store(p, Ordering::Relaxed);
            listener = Some(l);
            break;
        }
    }
    let Some(listener) = listener else {
        eprintln!("kept: no free port for the local API in {DEFAULT_PORT}..{}", DEFAULT_PORT + PORT_RANGE);
        return;
    };
    let active = Arc::new((Mutex::new(0usize), Condvar::new()));
    const MAX_CONCURRENT: usize = 16;
    std::thread::Builder::new()
        .name("kept-api".into())
        .spawn(move || {
            for conn in listener.incoming().flatten() {
                // Cap concurrent request handlers so a 100-image batch from the extension
                // doesn't spawn 100 simultaneous decode threads and spike memory.
                {
                    let (lock, cvar) = &*active;
                    let mut n = lock.lock().unwrap_or_else(|e| e.into_inner());
                    while *n >= MAX_CONCURRENT {
                        n = cvar.wait(n).unwrap_or_else(|e| e.into_inner());
                    }
                    *n += 1;
                }
                let store = store.clone();
                let active = active.clone();
                std::thread::spawn(move || {
                    let _ = handle(conn, &store);
                    let (lock, cvar) = &*active;
                    let mut n = lock.lock().unwrap_or_else(|e| e.into_inner());
                    *n = n.saturating_sub(1);
                    cvar.notify_one();
                });
            }
        })
        .ok();
}

pub struct Req {
    method: String,
    path: String,
    query: Vec<(String, String)>,
    origin: Option<String>,
    host: String,
    body: Vec<u8>,
}

impl Req {
    /// A request built in-process (the MCP server's local mode).
    pub fn new(method: &str, path: &str, qs: &str, body: Vec<u8>) -> Req {
        Req {
            method: method.to_string(),
            path: path.to_string(),
            query: parse_query(qs),
            origin: None,
            host: "127.0.0.1".into(),
            body,
        }
    }

    fn q(&self, k: &str) -> Option<&str> {
        self.query.iter().find(|(a, _)| a == k).map(|(_, v)| v.as_str())
    }
}

fn allowed_origin(origin: Option<&str>) -> bool {
    match origin {
        None => true,
        Some(o) => ["chrome-extension://", "moz-extension://", "edge-extension://", "safari-web-extension://"]
            .iter()
            .any(|p| o.starts_with(p)),
    }
}

fn allowed_host(host: &str) -> bool {
    if host.is_empty() || host == "[::1]" || host.starts_with("[::1]:") {
        return true;
    }
    let h = host.rsplit_once(':').map(|(h, _)| h).unwrap_or(host);
    h == "127.0.0.1" || h == "localhost"
}

fn read_req(stream: &mut TcpStream) -> Result<Req, String> {
    stream.set_read_timeout(Some(Duration::from_secs(60))).ok();
    let mut r = BufReader::new(stream.try_clone().map_err(|e| e.to_string())?);
    let mut line = String::new();
    r.read_line(&mut line).map_err(|e| e.to_string())?;
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let target = parts.next().unwrap_or("/").to_string();
    let mut len = 0usize;
    let mut origin = None;
    let mut host = String::new();
    loop {
        let mut h = String::new();
        if r.read_line(&mut h).map_err(|e| e.to_string())? == 0 {
            break;
        }
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            let v = v.trim();
            match k.trim().to_ascii_lowercase().as_str() {
                "content-length" => len = v.parse().unwrap_or(0),
                "origin" => origin = Some(v.to_string()).filter(|o| o != "null"),
                "host" => host = v.to_string(),
                _ => {}
            }
        }
    }
    if len > MAX_BODY {
        return Err("body too large".into());
    }
    let mut body = vec![0; len];
    r.read_exact(&mut body).map_err(|e| e.to_string())?;
    let (path, qs) = target.split_once('?').unwrap_or((&target, ""));
    Ok(Req { method, path: path.to_string(), query: parse_query(qs), origin, host, body })
}

fn parse_query(qs: &str) -> Vec<(String, String)> {
    qs.split('&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            (url_decode(k), url_decode(v))
        })
        .collect()
}

/// Answer a request in-process, as JSON.
pub fn route_json(req: &Req, store: &Store) -> Result<Value, String> {
    match route(req, store) {
        Ok(Reply::Json(v)) => Ok(v),
        Ok(Reply::Bytes(..)) => Ok(json!({ "ok": true })),
        Err((_, e)) => Err(e),
    }
}

fn url_decode(s: &str) -> String {
    let s = s.replace('+', " ");
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16)
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn respond(stream: &mut TcpStream, status: u16, ctype: &str, body: &[u8], origin: Option<&str>) {
    let reason = match status {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        _ => "Error",
    };
    let mut head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n",
        body.len()
    );
    if let Some(o) = origin {
        head.push_str(&format!(
            "Access-Control-Allow-Origin: {o}\r\nVary: Origin\r\nAccess-Control-Allow-Methods: GET,POST,PATCH,DELETE,OPTIONS\r\nAccess-Control-Allow-Headers: Content-Type\r\nAccess-Control-Max-Age: 600\r\n"
        ));
    }
    head.push_str("\r\n");
    if body.len() <= 256 * 1024 {
        let mut buf = Vec::with_capacity(head.len() + body.len());
        buf.extend_from_slice(head.as_bytes());
        buf.extend_from_slice(body);
        let _ = stream.write_all(&buf);
    } else {
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(body);
    }
    let _ = stream.flush();
}

fn send_json(stream: &mut TcpStream, status: u16, v: &Value, origin: Option<&str>) {
    let body = serde_json::to_vec(v).unwrap_or_default();
    respond(stream, status, "application/json; charset=utf-8", &body, origin);
}

fn handle(mut stream: TcpStream, store: &Store) -> Result<(), String> {
    let _ = stream.set_nodelay(true);
    let req = read_req(&mut stream)?;
    let origin = req.origin.clone();
    if !allowed_origin(origin.as_deref()) || !allowed_host(&req.host) {
        send_json(&mut stream, 403, &json!({ "error": "Origin not allowed" }), None);
        return Ok(());
    }
    if req.method == "OPTIONS" {
        respond(&mut stream, 204, "text/plain", b"", Some(origin.as_deref().unwrap_or("*")));
        return Ok(());
    }
    let o = origin.as_deref();
    match route(&req, store) {
        Ok(Reply::Json(v)) => send_json(&mut stream, 200, &v, o),
        Ok(Reply::Bytes(ctype, b)) => respond(&mut stream, 200, &ctype, &b, o),
        Err((code, msg)) => send_json(&mut stream, code, &json!({ "error": msg }), o),
    }
    Ok(())
}

enum Reply {
    Json(Value),
    Bytes(String, Vec<u8>),
}

type R = Result<Reply, (u16, String)>;

fn bad(msg: impl Into<String>) -> (u16, String) {
    (400, msg.into())
}

fn route(req: &Req, store: &Store) -> R {
    let parts: Vec<&str> = req.path.split('/').filter(|p| !p.is_empty()).collect();
    if parts.first() != Some(&"api") {
        return Err((404, "Not found".into()));
    }
    let m = req.method.as_str();
    match (m, &parts[1..]) {
        ("GET", ["ping"]) => {
            let lib = store.lock();
            Ok(Reply::Json(json!({
                "app": "Kept",
                "version": env!("CARGO_PKG_VERSION"),
                "library": lib.data.name,
                "libraryPath": lib.root.to_string_lossy(),
                "items": lib.data.items.iter().filter(|i| i.is_live()).count(),
                "port": port(),
            })))
        }
        ("GET", ["stats"]) => {
            let lib = store.lock();
            let c = filter::counts(&lib);
            let top_tags: Vec<Value> = lib
                .tag_counts()
                .into_iter()
                .take(25)
                .map(|(t, n)| json!({ "tag": t, "count": n }))
                .collect();
            let by_type = json!({
                "image": c.kinds[0],
                "video": c.kinds[1],
                "audio": c.kinds[2],
                "link": c.kinds[3],
                "note": c.kinds[4],
                "file": c.kinds[5],
            });
            Ok(Reply::Json(json!({
                "library": lib.data.name,
                "libraryPath": lib.root.to_string_lossy(),
                "items": c.all,
                "inbox": c.uncategorized,
                "untagged": c.untagged,
                "recent": c.recent,
                "liked": c.liked,
                "trash": c.trash,
                "duplicates": c.duplicates,
                "folders": lib.data.folders.len(),
                "smartFolders": lib.data.smart_folders.len(),
                "tags": c.tags,
                "sizeBytes": c.size,
                "byType": by_type,
                "topTags": top_tags,
            })))
        }
        ("GET", ["context"]) => {
            let ctx = store.ui_context();
            let lib = store.lock();
            let selected: Vec<Value> = ctx
                .selection
                .iter()
                .take(50)
                .filter_map(|id| lib.get(id))
                .map(|it| lib.public_item(it))
                .collect();
            Ok(Reply::Json(json!({
                "library": lib.data.name,
                "libraryPath": lib.root.to_string_lossy(),
                "windowOpen": ctx.window_open,
                "view": ctx.view,
                "viewLabel": ctx.view_label,
                "search": ctx.search,
                "selectionCount": ctx.selection.len(),
                "selectedItems": selected,
            })))
        }
        ("GET", ["folders"]) => Ok(Reply::Json(store.lock().public_folders())),
        // The 0.1 extension asked for "collections".
        ("GET", ["collections"]) => {
            let lib = store.lock();
            let v = lib.public_folders();
            let list: Vec<Value> = v
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .map(|f| json!({ "id": f["id"], "name": f["path"], "count": f["count"] }))
                .collect();
            Ok(Reply::Json(Value::Array(list)))
        }
        ("POST", ["folders"]) => {
            let b = body_json(req)?;
            let name = b["name"].as_str().unwrap_or("").trim().to_string();
            if name.is_empty() {
                return Err(bad("name is required"));
            }
            let parent = b["parent"].as_str().map(str::to_string);
            let id = store.edit(|lib| {
                let parent = parent.and_then(|p| lib.resolve_folders(&[p]).into_iter().next());
                lib.create_folder(&name, parent.as_deref())
            });
            if let Some(tags) = b["autoTags"].as_array() {
                let tags: Vec<String> = tags.iter().filter_map(|t| t.as_str().map(str::to_string)).collect();
                store.edit(|lib| {
                    if let Some(f) = lib.folder_mut(&id) {
                        f.auto_tags = crate::library::clean_tags(tags);
                    }
                });
            }
            if let Some(d) = b["description"].as_str() {
                store.edit(|lib| {
                    if let Some(f) = lib.folder_mut(&id) {
                        f.description = d.trim().to_string();
                    }
                });
            }
            Ok(Reply::Json(json!({ "ok": true, "id": id })))
        }
        ("PATCH", ["folders", id]) => {
            let b = body_json(req)?;
            let found = store.edit(|lib| {
                let target = lib
                    .data
                    .folders
                    .iter()
                    .find(|f| f.id == *id || f.name.eq_ignore_ascii_case(id))
                    .map(|f| f.id.clone());
                let Some(fid) = target else { return None };
                if let Some(parent_v) = b.get("parent") {
                    let parent_id = parent_v
                        .as_str()
                        .filter(|p| !p.is_empty())
                        .and_then(|p| lib.resolve_folders(&[p.to_string()]).into_iter().next());
                    lib.move_folder(&fid, parent_id.as_deref());
                }
                if let Some(f) = lib.folder_mut(&fid) {
                    if let Some(name) = b["name"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                        f.name = name.to_string();
                    }
                    if let Some(desc) = b["description"].as_str() {
                        f.description = desc.trim().to_string();
                    }
                    if let Some(tags) = b["autoTags"].as_array() {
                        let tags: Vec<String> = tags.iter().filter_map(|t| t.as_str().map(str::to_string)).collect();
                        f.auto_tags = crate::library::clean_tags(tags);
                    }
                    if let Some(color) = b["color"].as_str() {
                        f.color = color.trim().to_string();
                    }
                    if let Some(icon) = b["icon"].as_str() {
                        f.icon = icon.trim().to_string();
                    }
                }
                Some(fid)
            });
            let Some(fid) = found else {
                return Err((404, "No such folder".into()));
            };
            Ok(Reply::Json(json!({ "ok": true, "id": fid })))
        }
        ("GET", ["smart-folders"]) => {
            let lib = store.lock();
            let c = filter::counts(&lib);
            Ok(Reply::Json(Value::Array(
                lib.data
                    .smart_folders
                    .iter()
                    .map(|s| json!({ "id": s.id, "name": s.name, "matchAll": s.match_all, "rules": s.rules, "count": c.smart.get(&s.id) }))
                    .collect(),
            )))
        }
        ("GET", ["tags"]) => {
            let lib = store.lock();
            Ok(Reply::Json(Value::Array(
                lib.tag_counts().into_iter().map(|(t, n)| json!({ "tag": t, "count": n })).collect(),
            )))
        }
        ("GET", ["items"]) => Ok(Reply::Json(search(store, req))),
        ("GET", ["items", id]) => {
            let lib = store.lock();
            let it = lib.get(id).ok_or((404, "No such item".to_string()))?;
            Ok(Reply::Json(lib.public_item(it)))
        }
        ("GET", ["items", id, "thumbnail"]) => {
            let path = {
                let lib = store.lock();
                let it = lib.get(id).ok_or((404, "No such item".to_string()))?;
                lib.thumb_path(it).or_else(|| lib.file_path(it).filter(|_| it.kind == Kind::Image))
            };
            let path = path.ok_or((404, "No preview".to_string()))?;
            let bytes = std::fs::read(&path).map_err(|e| (404, e.to_string()))?;
            let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            let ctype = match ext.as_str() {
                "png" => "image/png",
                "gif" => "image/gif",
                "webp" => "image/webp",
                "svg" => "image/svg+xml",
                _ => "image/jpeg",
            };
            Ok(Reply::Bytes(ctype.into(), bytes))
        }
        ("POST", ["items", "batch"]) => {
            let b = body_json(req)?;
            let ids = str_list(&b["ids"]);
            if ids.is_empty() {
                return Err(bad("ids is required"));
            }
            let updated = store.edit(|lib| {
                let patch = patch_from_json(lib, &b);
                let mut n = 0usize;
                for id in &ids {
                    if lib.update(id, &patch) {
                        n += 1;
                    }
                }
                n
            });
            Ok(Reply::Json(json!({ "ok": true, "updated": updated })))
        }
        ("PATCH", ["items", id]) => {
            let b = body_json(req)?;
            let ok = store.edit(|lib| {
                let patch = patch_from_json(lib, &b);
                lib.update(id, &patch)
            });
            if !ok {
                return Err((404, "No such item".into()));
            }
            let lib = store.lock();
            Ok(Reply::Json(lib.get(id).map(|it| lib.public_item(it)).unwrap_or(Value::Null)))
        }
        ("POST", ["items", id, "comments"]) => {
            let b = body_json(req)?;
            let text = b["text"].as_str().or(b["comment"].as_str()).unwrap_or("").trim().to_string();
            if text.is_empty() {
                return Err(bad("text is required"));
            }
            let f = |k: &str| b[k].as_f64().unwrap_or(0.0).clamp(0.0, 1.0) as f32;
            let a = crate::model::Annotation { id: crate::library::new_id(), x: f("x"), y: f("y"), w: f("w"), h: f("h"), text, added: crate::library::now_ms(), time: b["time"].as_f64().filter(|t| *t >= 0.0) };
            let ok = store.edit(|lib| match lib.get_mut(id) {
                Some(it) => {
                    it.annotations.push(a);
                    true
                }
                None => false,
            });
            if !ok {
                return Err((404, "No such item".into()));
            }
            let lib = store.lock();
            Ok(Reply::Json(lib.get(id).map(|it| lib.public_item(it)).unwrap_or(Value::Null)))
        }
        ("DELETE", ["items", id, "comments", cid]) => {
            store.edit(|lib| {
                if let Some(it) = lib.get_mut(id) {
                    it.annotations.retain(|a| a.id != *cid);
                }
            });
            Ok(Reply::Json(json!({ "ok": true })))
        }
        ("POST", ["items", id, "restore"]) => {
            let exists = store.edit(|lib| {
                if lib.get(id).is_none() {
                    return false;
                }
                lib.restore(&[id.to_string()]);
                true
            });
            if !exists {
                return Err((404, "No such item".into()));
            }
            let lib = store.lock();
            Ok(Reply::Json(lib.get(id).map(|it| lib.public_item(it)).unwrap_or(Value::Null)))
        }
        ("DELETE", ["items", id]) => {
            store.edit(|lib| lib.trash(&[id.to_string()]));
            Ok(Reply::Json(json!({ "ok": true })))
        }
        ("POST", ["save"]) => save(store, req),
        ("POST", ["import"]) => {
            let b = body_json(req)?;
            let paths: Vec<std::path::PathBuf> = match &b["paths"] {
                Value::Array(a) => a.iter().filter_map(|p| p.as_str().map(Into::into)).collect(),
                _ => b["path"].as_str().map(|p| vec![p.into()]).unwrap_or_default(),
            };
            if paths.is_empty() {
                return Err(bad("paths is required"));
            }
            let opts = opts_from_json(store, &b, "agent");
            let ids = ops::import_paths(store, &paths, &opts);
            let lib = store.lock();
            let items: Vec<Value> = ids.iter().filter_map(|id| lib.get(id)).map(|it| lib.public_item(it)).collect();
            Ok(Reply::Json(json!({ "ok": true, "count": items.len(), "items": items })))
        }
        _ => Err((404, "Not found".into())),
    }
}

fn body_json(req: &Req) -> Result<Value, (u16, String)> {
    if req.body.is_empty() {
        return Ok(json!({}));
    }
    serde_json::from_slice(&req.body).map_err(|_| bad("Invalid JSON"))
}

fn str_list(v: &Value) -> Vec<String> {
    match v {
        Value::Array(a) => a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
        Value::String(s) => s.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect(),
        _ => Vec::new(),
    }
}

fn opts_from_json(store: &Store, b: &Value, default_origin: &str) -> AddOpts {
    let mut folders = str_list(&b["folders"]);
    folders.extend(str_list(&b["collections"]));
    if let Some(f) = b["folder"].as_str() {
        folders.push(f.to_string());
    }
    let folders = store.edit(|lib| lib.resolve_folders(&folders));
    let s = |k: &str| b[k].as_str().unwrap_or("").to_string();
    let name = b["name"].as_str().or(b["title"].as_str()).map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
    AddOpts {
        name,
        description: s("description"),
        note: if b["notes"].is_string() { s("notes") } else { s("note") },
        tags: str_list(&b["tags"]),
        folders,
        url: if b["pageUrl"].is_string() { s("pageUrl") } else { s("url") },
        source_url: s("srcUrl"),
        origin: b["origin"].as_str().unwrap_or(default_origin).to_string(),
        rating: b["rating"].as_u64().unwrap_or(0).min(5) as u8,
        allow_duplicate: b["allowDuplicate"].as_bool().unwrap_or(false),
    }
}

fn patch_from_json(lib: &mut crate::library::Library, b: &Value) -> Patch {
    let s = |k: &str| b[k].as_str().map(str::to_string);
    let list = |k: &str| (!b[k].is_null()).then(|| str_list(&b[k]));
    let mut p = Patch {
        name: s("name").or(s("title")),
        description: s("description"),
        note: s("notes").or(s("note")),
        content: s("content"),
        url: s("url"),
        rating: b["rating"].as_u64().map(|r| r.min(5) as u8),
        liked: b["liked"].as_bool(),
        tags: list("tags"),
        add_tags: str_list(&b["addTags"]),
        remove_tags: str_list(&b["removeTags"]),
        ..Default::default()
    };
    if let Some(f) = list("folders").or(list("collections")) {
        p.folders = Some(lib.resolve_folders(&f));
    }
    let mut add = str_list(&b["addFolders"]);
    add.extend(str_list(&b["addCollections"]));
    p.add_folders = lib.resolve_folders(&add);
    let rm = str_list(&b["removeFolders"]);
    p.remove_folders = rm
        .iter()
        .filter_map(|n| lib.data.folders.iter().find(|f| &f.id == n || f.name.eq_ignore_ascii_case(n)).map(|f| f.id.clone()))
        .collect();
    p
}

fn normalize_url_for_match(u: &str) -> String {
    let mut s = u.trim().to_string();
    if let Some((before, _)) = s.split_once('#') {
        s = before.to_string();
    }
    while s.ends_with('/') && s.len() > 8 {
        s.pop();
    }
    s
}

fn search(store: &Store, req: &Req) -> Value {
    let lib = store.lock();
    // Exact URL lookup (ignoring hash fragment & trailing slash), used by the browser extension
    // to detect whether the active tab is already saved in Kept.
    if let Some(want_url) = req.q("url").filter(|u| !u.trim().is_empty()) {
        let want = normalize_url_for_match(want_url);
        let hits: Vec<Value> = lib
            .data
            .items
            .iter()
            .filter(|it| {
                it.is_live()
                    && ((!it.url.is_empty() && normalize_url_for_match(&it.url).eq_ignore_ascii_case(&want))
                        || (!it.source_url.is_empty() && normalize_url_for_match(&it.source_url).eq_ignore_ascii_case(&want)))
            })
            .take(20)
            .map(|it| lib.public_item(it))
            .collect();
        return json!({ "count": hits.len(), "total": hits.len(), "items": hits });
    }
    let mut f = Filters { query: req.q("q").unwrap_or("").to_string(), ..Default::default() };
    if let Some(k) = req.q("type").and_then(Kind::parse) {
        f.kinds.push(k);
    }
    if let Some(t) = req.q("tag").filter(|t| !t.is_empty()) {
        f.tags = t.split(',').map(crate::library::clean_tag).collect();
    }
    if let Some(r) = req.q("rating").and_then(|r| r.parse().ok()) {
        f.min_rating = r;
    }
    if let Some(c) = req.q("color").filter(|c| !c.is_empty()) {
        f.color = Some(c.to_string());
    }
    let flag = |k: &str| req.q(k).is_some_and(|v| v == "1" || v == "true");
    f.liked_only = flag("liked");
    f.untagged_only = flag("untagged");
    f.uncategorized_only = flag("uncategorized");
    f.has_notes = flag("hasNotes");
    f.has_url = flag("hasUrl");
    let view = match req.q("folder").or(req.q("collection")).filter(|s| !s.is_empty()) {
        Some(name) => match lib.data.folders.iter().find(|x| x.id == name || x.name.eq_ignore_ascii_case(name)) {
            Some(fd) => View::Folder(fd.id.clone()),
            None => return json!({ "count": 0, "total": 0, "items": [] }),
        },
        None if req.q("similar").is_some_and(|s| !s.is_empty()) => View::Similar(req.q("similar").unwrap_or("").to_string()),
        None if req.q("duplicates").is_some_and(|d| d == "1" || d == "true") => View::Duplicates,
        None => match req.q("smart") {
            Some(s) => lib
                .data
                .smart_folders
                .iter()
                .find(|x| x.id == s || x.name.eq_ignore_ascii_case(s))
                .map(|x| View::Smart(x.id.clone()))
                .unwrap_or(View::All),
            None => View::All,
        },
    };
    let sort = Sort {
        key: req.q("sort").and_then(SortKey::from_id).unwrap_or(SortKey::Added),
        desc: req.q("order") != Some("asc"),
        seed: 7,
    };
    let limit = req.q("limit").and_then(|l| l.parse().ok()).unwrap_or(50usize).min(1000);
    let offset = req.q("offset").and_then(|l| l.parse().ok()).unwrap_or(0usize);
    let idx = filter::query(&lib, &view, &f, sort);
    let total = idx.len();
    let items: Vec<Value> = idx.into_iter().skip(offset).take(limit).map(|i| lib.public_item(&lib.data.items[i])).collect();
    json!({ "count": items.len(), "total": total, "items": items })
}

fn save(store: &Store, req: &Req) -> R {
    let b = body_json(req)?;
    let from_ext = req.origin.is_some();
    let opts = opts_from_json(store, &b, if from_ext { "extension" } else { "agent" });
    let kind = b["kind"].as_str().unwrap_or("link");
    let inline = !store.has_media_workers();
    let dup_before = store.lock().dup_hits;
    let id = match kind {
        // A video with no file of its own (it streams): yt-dlp gets it from the page.
        "video" if b["page"].as_bool() == Some(true) => {
            let page = b["url"].as_str().or(b["pageUrl"].as_str()).unwrap_or("").trim().to_string();
            if !(page.starts_with("http://") || page.starts_with("https://")) {
                return Err(bad("an http(s) page url is required"));
            }
            let cookies = b["cookies"].as_array().cloned().unwrap_or_default();
            let frame = b["frame"].as_str().and_then(b64_decode);
            let index = b["index"].as_u64().filter(|&n| n > 0).map(|n| n as u32);
            ops::save_page_video(store, &page, index, cookies, frame, &opts);
            return Ok(Reply::Json(json!({ "ok": true, "pending": true, "item": Value::Null })));
        }
        "image" | "video" | "file" => {
            if let Some(data) = b["data"].as_str().filter(|d| !d.is_empty()) {
                let bytes = b64_decode(data).ok_or_else(|| bad("bad base64 data"))?;
                let filename = b["filename"].as_str();
                let mime = b["mime"].as_str();
                let id = store.add_bytes(&bytes, filename, mime, &opts).map_err(|e| (500, e.to_string()))?;
                if inline {
                    crate::media::process(store, &id);
                } else {
                    store.process(&id);
                }
                id
            } else if let Some(src) = b["srcUrl"].as_str().filter(|s| !s.is_empty()) {
                // A video from the extension can take minutes to download: answer at once and
                // let it land in the library when it's done.
                if kind == "video" && from_ext && !inline && b["wait"].as_bool() != Some(true) {
                    let (store, src, opts) = (store.clone(), src.to_string(), opts.clone());
                    std::thread::spawn(move || {
                        if let Err(e) = ops::save_url(&store, &src, Some(&opts.url), &opts) {
                            eprintln!("kept: couldn't download the video {src}: {e}");
                        }
                    });
                    return Ok(Reply::Json(json!({ "ok": true, "pending": true, "item": Value::Null })));
                }
                let id = ops::save_url(store, src, Some(&opts.url), &opts).map_err(bad)?;
                if inline {
                    crate::media::process(store, &id);
                }
                id
            } else if let Some(path) = b["path"].as_str() {
                let id = ops::import_paths(store, &[path.into()], &opts).into_iter().next().ok_or_else(|| bad("could not import that path"))?;
                if inline && store.lock().get(&id).is_some_and(|it| it.thumb.is_none() && !it.thumb_failed) {
                    crate::media::process(store, &id);
                }
                id
            } else {
                return Err(bad("data, srcUrl or path is required"));
            }
        }
        "page" | "link" | "bookmark" => {
            let target = b["url"].as_str().or(b["pageUrl"].as_str()).unwrap_or("").trim().to_string();
            if !(target.starts_with("http://") || target.starts_with("https://")) {
                return Err(bad("an http(s) url is required"));
            }
            let mut o = opts.clone();
            if b["pageUrl"].is_string() && b["url"].is_string() {
                o.url = target.clone();
            }
            let id = store.edit(|lib| lib.add_link(&target, &o));
            let shot = b["screenshot"].as_str().and_then(b64_decode);
            if inline {
                ops::enrich_link_sync(store, &id, shot, true);
            } else {
                ops::enrich_link(store, &id, shot);
            }
            id
        }
        "note" => {
            let text = b["text"].as_str().or(b["content"].as_str()).unwrap_or("").to_string();
            if text.trim().is_empty() {
                return Err(bad("text is required"));
            }
            store.edit(|lib| lib.add_note(&text, &opts))
        }
        _ => return Err(bad("Unknown kind (use image, video, file, page, link or note)")),
    };
    let lib = store.lock();
    let reused = lib.dup_hits > dup_before;
    let item = lib.get(&id).map(|it| lib.public_item(it)).unwrap_or(Value::Null);
    Ok(Reply::Json(json!({ "ok": true, "reused": reused, "item": item })))
}

/// Decode standard or URL-safe base64, ignoring a `data:...;base64,` prefix and whitespace.
pub fn b64_decode(s: &str) -> Option<Vec<u8>> {
    let s = match s.find("base64,") {
        Some(i) => &s[i + 7..],
        None => s,
    };
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let mut acc = 0u32;
    let mut bits = 0;
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => return None,
        };
        acc = (acc << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_round_trip() {
        assert_eq!(b64_decode("aGVsbG8gd29ybGQ=").unwrap(), b"hello world");
        assert_eq!(b64_decode("data:image/png;base64,AAEC").unwrap(), vec![0, 1, 2]);
    }

    #[test]
    fn origins() {
        assert!(allowed_origin(None));
        assert!(allowed_origin(Some("chrome-extension://abc")));
        assert!(!allowed_origin(Some("https://evil.example")));
        assert!(allowed_host("127.0.0.1:47821"));
        assert!(allowed_host("[::1]"));
        assert!(allowed_host("[::1]:47821"));
        assert!(!allowed_host("evil.example:47821"));
    }

    #[test]
    fn context_batch_and_filters() {
        let dir = std::env::temp_dir().join(format!("kept-srv-test-{}", crate::library::new_id()));
        let lib = crate::library::Library::open(&dir).unwrap();
        let store = Store::new(lib);
        let id1 = store.edit(|l| l.add_note("First note", &AddOpts::default()));
        let id2 = store.edit(|l| l.add_note("Second note", &AddOpts::default()));
        store.set_ui_context(crate::library::UiContext {
            view: "all".into(),
            view_label: "Test".into(),
            search: "note".into(),
            selection: vec![id1.clone()],
            window_open: true,
        });

        // GET /api/context reflects live selection
        let ctx = route_json(&Req::new("GET", "/api/context", "", Vec::new()), &store).unwrap();
        assert_eq!(ctx["selectionCount"], 1);
        assert_eq!(ctx["selectedItems"][0]["id"], id1);

        // POST /api/items/batch updates multiple items atomically
        let body = serde_json::to_vec(&json!({ "ids": [id1, id2], "addTags": ["hero"], "liked": true, "rating": 5 })).unwrap();
        let res = route_json(&Req::new("POST", "/api/items/batch", "", body), &store).unwrap();
        assert_eq!(res["updated"], 2);

        // GET /api/items?liked=1 finds both
        let liked = route_json(&Req::new("GET", "/api/items", "liked=1", Vec::new()), &store).unwrap();
        assert_eq!(liked["total"], 2);

        // GET /api/stats summarizes the library
        let stats = route_json(&Req::new("GET", "/api/stats", "", Vec::new()), &store).unwrap();
        assert_eq!(stats["liked"], 2);
        assert!(stats["items"].as_u64().unwrap() >= 2);

        // Exact URL check ignores trailing slash & hash fragment
        let link_id = store.edit(|l| l.add_link("https://example.com/design/", &AddOpts::default()));
        let by_url = route_json(&Req::new("GET", "/api/items", "url=https%3A%2F%2Fexample.com%2Fdesign%23hero", Vec::new()), &store).unwrap();
        assert_eq!(by_url["total"], 1);
        assert_eq!(by_url["items"][0]["id"], link_id);

        // PATCH /api/folders/:id updates folder name, description & autoTags
        let fid = store.edit(|l| l.create_folder("Temp", None));
        let fbody = serde_json::to_vec(&json!({ "name": "Renamed", "description": "UI shots", "autoTags": ["ui"] })).unwrap();
        route_json(&Req::new("PATCH", &format!("/api/folders/{fid}"), "", fbody), &store).unwrap();
        assert_eq!(store.lock().folder(&fid).unwrap().name, "Renamed");
        assert_eq!(store.lock().folder(&fid).unwrap().description, "UI shots");

        // Trash + POST /api/items/:id/restore round-trip
        route_json(&Req::new("DELETE", &format!("/api/items/{id2}"), "", Vec::new()), &store).unwrap();
        assert!(store.lock().get(&id2).unwrap().deleted.is_some());
        route_json(&Req::new("POST", &format!("/api/items/{id2}/restore"), "", Vec::new()), &store).unwrap();
        assert!(store.lock().get(&id2).unwrap().is_live());

        // Compact save + reopen round-trips all fields losslessly
        store.save_now();
        let reopened = crate::library::Library::open(&dir).unwrap();
        let it = reopened.get(&id1).unwrap();
        assert!(it.liked);
        assert_eq!(it.rating, 5);
        assert!(it.has_tag("hero"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
