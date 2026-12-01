//! MCP server (streamable HTTP at POST /mcp). Token-scoped: `read` / `write` + path restrictions,
//! enforced through the same `Principal` ACL as the REST API.

use crate::app::*;
use crate::search::{self, Filters};
use axum::extract::State;
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};

const PROTOCOL: &str = "2025-03-26";

fn tools() -> Value {
    json!([
        {"name": "search_files", "description": "Search files by name, content, or meaning (hybrid keyword + semantic ranking). Returns matching files with snippets.",
         "inputSchema": {"type": "object", "properties": {
            "query": {"type": "string", "description": "What to look for"},
            "mode": {"type": "string", "enum": ["hybrid", "content", "names"], "default": "hybrid"},
            "folder": {"type": "string", "description": "Restrict to a folder, e.g. /NAS/Documents"},
            "type": {"type": "string", "description": "pdf, image, document, spreadsheet, markdown, code…"},
            "limit": {"type": "integer", "default": 10}}, "required": ["query"]}},
        {"name": "ask", "description": "Ask a natural-language question answered from the user's files, with citations (requires an AI provider configured in Stash).",
         "inputSchema": {"type": "object", "properties": {"question": {"type": "string"}, "scope": {"type": "string", "description": "Folder to restrict retrieval to"}}, "required": ["question"]}},
        {"name": "list_directory", "description": "List the files and folders in a directory. Use \"/\" to list drives.",
         "inputSchema": {"type": "object", "properties": {"path": {"type": "string", "default": "/"}, "limit": {"type": "integer", "default": 200}}}},
        {"name": "read_file", "description": "Read a file's text. PDF/Office files are converted to text. Output is size-capped; use offset to page.",
         "inputSchema": {"type": "object", "properties": {"path": {"type": "string"}, "offset": {"type": "integer", "default": 0}, "max_chars": {"type": "integer", "default": 20000}}, "required": ["path"]}},
        {"name": "get_file_info", "description": "Get metadata for a file or folder (size, modified time, type, indexed status).",
         "inputSchema": {"type": "object", "properties": {"path": {"type": "string"}}, "required": ["path"]}},
        {"name": "create_share_link", "description": "Create a public share link for a file or folder (requires a write-scoped token).",
         "inputSchema": {"type": "object", "properties": {"path": {"type": "string"}, "mode": {"type": "string", "enum": ["view", "upload"]},
            "expires_in_days": {"type": "integer"}, "password": {"type": "string"}}, "required": ["path"]}}
    ])
}

fn text_result(t: impl Into<String>) -> Value { json!({"content": [{"type": "text", "text": t.into()}], "isError": false}) }
fn err_result(t: impl Into<String>) -> Value { json!({"content": [{"type": "text", "text": t.into()}], "isError": true}) }

fn uri_for(vp: &str) -> String { format!("stash://{}", vp.trim_start_matches('/')) }
fn path_from_uri(u: &str) -> Option<String> { u.strip_prefix("stash://").map(|r| format!("/{}", urlencoding::decode(r).map(|c| c.into_owned()).unwrap_or_else(|_| r.to_string()))) }

async fn list_children(app: &App, p: &Principal, vp: &str, limit: usize) -> R<Vec<Entry>> {
    let Some((root, rel)) = split_vpath(app, vp)? else {
        return Ok(app.roots.read().iter().filter(|r| p.visible(r, "/")).map(|r| Entry { id: 0, name: r.name.clone(), path: format!("/{}", r.name), is_dir: true, size: 0, mtime: 0, mime: None, ext: None, access: p.level(r, "/") }).collect());
    };
    crate::fs_api::need(p, &root, &rel, Level::None).ok();
    if p.level(&root, &rel) == Level::None && !p.can_traverse(&root, &rel) { return Err(ApiError::not_found("not found")); }
    let (a2, p2) = (app.clone(), p.clone());
    app.rd(move |c| {
        let dir: i64 = c.query_row("SELECT id FROM files WHERE root_id=? AND path=? AND is_dir=1", rusqlite::params![root.id, rel], |r| r.get(0)).map_err(|_| ApiError::not_found("folder not found"))?;
        let mut st = c.prepare(&format!("SELECT {FILE_COLS} FROM files f WHERE f.parent_id=? ORDER BY f.is_dir DESC, f.name_lc LIMIT ?"))?;
        let mut it = st.query(rusqlite::params![dir, limit as i64])?;
        let mut out = vec![];
        while let Some(r) = it.next()? { if let Some(e) = entry_from_row(&a2, &p2, r)? { out.push(e); } }
        Ok(out)
    }).await
}

async fn tool_call(app: &App, p: &Principal, name: &str, a: &Value) -> R<Value> {
    let s = |k: &str| a[k].as_str().map(|s| s.to_string());
    match name {
        "search_files" => {
            let q = s("query").ok_or_else(|| ApiError::bad("query required"))?;
            let mode = s("mode").unwrap_or_else(|| "hybrid".into());
            let f = Filters { folder: s("folder"), types: s("type").into_iter().collect(), ..Default::default() };
            let limit = a["limit"].as_u64().unwrap_or(10).clamp(1, 50) as usize;
            let (a2, p2) = (app.clone(), p.clone());
            let res = app.rd(move |c| search::run(&a2, c, &p2, &q, &mode, &f, limit)).await?;
            let items: Vec<Value> = res.hits.iter().map(|h| json!({
                "path": h.entry.path, "name": h.entry.name, "size": h.entry.size, "modified": h.entry.mtime, "match": h.kind, "location": h.loc,
                "snippet": h.snippet.as_ref().map(|s| s.iter().map(|x| if x.h { format!("**{}**", x.t) } else { x.t.clone() }).collect::<String>()),
            })).collect();
            Ok(text_result(serde_json::to_string_pretty(&json!({"results": items})).unwrap()))
        }
        "ask" => {
            let q = s("question").ok_or_else(|| ApiError::bad("question required"))?;
            let (ans, src) = crate::ask::ask_collect(app, p, &q, s("scope")).await?;
            let cites: Vec<String> = src.iter().map(|x| format!("[{}] {}", x["n"], x["path"].as_str().unwrap_or(""))).collect();
            Ok(text_result(format!("{ans}\n\nSources:\n{}", cites.join("\n"))))
        }
        "list_directory" => {
            let path = s("path").unwrap_or_else(|| "/".into());
            let limit = a["limit"].as_u64().unwrap_or(200).clamp(1, 1000) as usize;
            let items = list_children(app, p, &path, limit).await?;
            let out: Vec<Value> = items.iter().map(|e| json!({"name": e.name, "path": e.path, "type": if e.is_dir { "folder" } else { "file" }, "size": e.size, "modified": e.mtime})).collect();
            Ok(text_result(serde_json::to_string_pretty(&json!({"path": path, "entries": out})).unwrap()))
        }
        "read_file" => {
            let path = s("path").ok_or_else(|| ApiError::bad("path required"))?;
            let (root, rel) = split_vpath_req(app, &path)?;
            crate::fs_api::need(p, &root, &rel, Level::Read)?;
            let real = real_path(&root, &rel, true)?;
            let off = a["offset"].as_u64().unwrap_or(0) as usize;
            let max = a["max_chars"].as_u64().unwrap_or(20000).clamp(100, 200_000) as usize;
            let ext = rel_name(&rel).rsplit('.').next().unwrap_or("").to_lowercase();
            let (t, mb) = (std::time::Duration::from_secs(app.cfg.index.extract_timeout_secs), app.cfg.index.max_extract_mb);
            let text = crate::fs_api::blocking(move || {
                let _ = mb;
                if crate::extract::is_text_ext(&ext) || ext.is_empty() {
                    let b = std::fs::read(&real)?;
                    let b = &b[..b.len().min(crate::extract::MAX_TEXT_BYTES)];
                    if b.contains(&0) { return Err(ApiError::bad("binary file; cannot read as text")); }
                    Ok(String::from_utf8_lossy(b).into_owned())
                } else if crate::extract::can_extract(&ext) {
                    let segs = crate::extract::extract_sandboxed(&real, &ext, t, 1024).map_err(|e| ApiError::bad(format!("extract failed: {e}")))?;
                    Ok(segs.iter().map(|s| format!("— {} —\n{}", s.loc, s.text)).collect::<Vec<_>>().join("\n\n"))
                } else { Err(ApiError::bad("no text representation for this file type")) }
            }).await?;
            let chars: Vec<char> = text.chars().collect();
            let slice: String = chars.iter().skip(off).take(max).collect();
            let more = off + max < chars.len();
            Ok(text_result(format!("{slice}{}", if more { format!("\n\n[truncated — {} more characters; call again with offset={}]", chars.len() - off - max, off + max) } else { String::new() })))
        }
        "get_file_info" => {
            let path = s("path").ok_or_else(|| ApiError::bad("path required"))?;
            let (root, rel) = split_vpath_req(app, &path)?;
            crate::fs_api::need(p, &root, &rel, Level::Read)?;
            let (a2, p2) = (app.clone(), p.clone());
            let v = app.rd(move |c| {
                c.query_row(&format!("SELECT {FILE_COLS},f.indexed_at,(SELECT COUNT(*) FROM chunks WHERE file_id=f.id) FROM files f WHERE f.root_id=? AND f.path=?"), rusqlite::params![root.id, rel], |r| {
                    let e = entry_from_row(&a2, &p2, r)?;
                    Ok(json!({"entry": e, "indexed_at": r.get::<_, Option<i64>>(9)?, "chunks": r.get::<_, i64>(10)?}))
                }).map_err(|_| ApiError::not_found("not found"))
            }).await?;
            Ok(text_result(serde_json::to_string_pretty(&v).unwrap()))
        }
        "create_share_link" => {
            let path = s("path").ok_or_else(|| ApiError::bad("path required"))?;
            let r = crate::shares::create_share(app, p, crate::shares::NewShare { path, mode: s("mode"), password: s("password"), expires_at: None, expires_in_days: a["expires_in_days"].as_i64(), max_downloads: None }).await?;
            let base = app.cfg.server.base_url.clone().unwrap_or_default();
            Ok(text_result(format!("{}{}", base.trim_end_matches('/'), r["url_path"].as_str().unwrap_or(""))))
        }
        _ => Err(ApiError::bad(format!("unknown tool {name}"))),
    }
}

pub async fn handle(app: &App, p: &Principal, req: Value) -> Option<Value> {
    let id = req.get("id").cloned();
    let method = req["method"].as_str().unwrap_or("");
    let params = &req["params"];
    let ok = |result: Value| id.clone().map(|id| json!({"jsonrpc": "2.0", "id": id, "result": result}));
    let fail = |code: i64, msg: String| id.clone().map(|id| json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": msg}}));
    match method {
        "initialize" => ok(json!({"protocolVersion": PROTOCOL, "capabilities": {"tools": {}, "resources": {}},
            "serverInfo": {"name": "stash", "version": env!("CARGO_PKG_VERSION")},
            "instructions": "Stash gives read access to the user's files. Prefer search_files, then read_file on promising hits."})),
        "ping" => ok(json!({})),
        "tools/list" => ok(json!({"tools": tools()})),
        "tools/call" => {
            let name = params["name"].as_str().unwrap_or("");
            match tool_call(app, p, name, &params["arguments"]).await {
                Ok(v) => ok(v),
                Err(e) => ok(err_result(e.2)),
            }
        }
        "resources/templates/list" => ok(json!({"resourceTemplates": [{"uriTemplate": "stash://{path}", "name": "Stash file", "description": "Any readable file, e.g. stash://NAS/Documents/notes.md"}]})),
        "resources/list" => {
            let (a2, p2) = (app.clone(), p.clone());
            let r = app.rd(move |c| {
                let mut st = c.prepare(&format!("SELECT {FILE_COLS} FROM files f WHERE f.is_dir=0 ORDER BY f.mtime DESC LIMIT 300"))?;
                let mut it = st.query([])?;
                let mut out = vec![];
                while let Some(r) = it.next()? {
                    if let Some(e) = entry_from_row(&a2, &p2, r)? { if e.access >= Level::Read { out.push(json!({"uri": uri_for(&e.path), "name": e.name, "mimeType": e.mime})); } }
                    if out.len() >= 50 { break; }
                }
                Ok(out)
            }).await;
            match r { Ok(v) => ok(json!({"resources": v})), Err(e) => fail(-32000, e.2) }
        }
        "resources/read" => {
            let uri = params["uri"].as_str().unwrap_or("");
            let Some(path) = path_from_uri(uri) else { return fail(-32602, "uri must start with stash://".into()) };
            match tool_call(app, p, "read_file", &json!({"path": path})).await {
                Ok(v) => ok(json!({"contents": [{"uri": uri, "mimeType": "text/plain", "text": v["content"][0]["text"]}]})),
                Err(e) => fail(-32002, e.2),
            }
        }
        m if m.starts_with("notifications/") => None,
        _ => fail(-32601, format!("method not found: {method}")),
    }
}

pub async fn http(State(app): State<App>, Auth(p): Auth, Json(body): Json<Value>) -> R<Response> {
    if p.token.is_none() { return Err(ApiError::unauthorized("the MCP endpoint requires an API token (Authorization: Bearer …)")); }
    if let Some(arr) = body.as_array() {
        let mut out = vec![];
        for r in arr { if let Some(v) = handle(&app, &p, r.clone()).await { out.push(v); } }
        if out.is_empty() { return Ok(StatusCode::ACCEPTED.into_response()); }
        return Ok(Json(Value::Array(out)).into_response());
    }
    match handle(&app, &p, body).await {
        Some(v) => Ok(Json(v).into_response()),
        None => Ok(StatusCode::ACCEPTED.into_response()),
    }
}

pub async fn http_get() -> Response {
    (StatusCode::METHOD_NOT_ALLOWED, [(header::ALLOW, "POST")], "Stash MCP: use POST (streamable HTTP, JSON responses)").into_response()
}
