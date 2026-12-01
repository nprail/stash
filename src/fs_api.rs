//! File service: browse, content (range), thumbnails, upload (resumable), file ops, trash, zip.

use crate::app::*;
use crate::db::now;
use crate::extract;
use crate::scan::{reconcile_dirs, set_noai};
use axum::body::Body;
use axum::extract::{Path as AxPath, Query, RawQuery, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use base64::Engine;
use futures_util::StreamExt;
use rusqlite::{params, params_from_iter, types::Value as SqlV};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};

pub async fn blocking<T: Send + 'static>(f: impl FnOnce() -> R<T> + Send + 'static) -> R<T> {
    tokio::task::spawn_blocking(f).await.map_err(|e| ApiError::internal(format!("join: {e}")))?
}

pub fn need(p: &Principal, root: &RootInfo, rel: &str, lvl: Level) -> R<()> {
    let l = p.level(root, rel);
    if l >= lvl { return Ok(()); }
    if l == Level::None && !p.can_traverse(root, rel) { return Err(ApiError::not_found("not found")); }
    Err(ApiError::forbidden(if lvl == Level::Write { "you do not have write access here" } else { "you do not have access here" }))
}

// ───────────────────────── listing ─────────────────────────

#[derive(Deserialize)]
pub struct ListQ {
    pub path: Option<String>,
    pub sort: Option<String>,
    pub order: Option<String>,
    pub cursor: Option<String>,
    pub limit: Option<usize>,
    pub q: Option<String>,
    #[serde(rename = "type")]
    pub kind: Option<String>,
}

pub fn drive_entries(app: &App, p: &Principal) -> Vec<Value> {
    app.roots
        .read()
        .iter()
        .filter(|r| p.visible(r, "/"))
        .map(|r| {
            json!({"id": 0, "name": r.name, "path": format!("/{}", r.name), "is_dir": true, "size": 0, "mtime": 0,
                   "mime": null, "ext": null, "access": p.level(r, "/"), "read_only": r.read_only, "drive": true})
        })
        .collect()
}

pub async fn list(State(app): State<App>, Auth(p): Auth, Query(q): Query<ListQ>) -> R<Json<Value>> {
    let vp = q.path.clone().unwrap_or_else(|| "/".into());
    let Some((root, rel)) = split_vpath(&app, &vp)? else {
        let items = drive_entries(&app, &p);
        return Ok(Json(json!({"path": "/", "name": "Drives", "access": "read", "read_only": true, "items": items, "next_cursor": null, "total": items.len()})));
    };
    let access = p.level(&root, &rel);
    if access == Level::None && !p.can_traverse(&root, &rel) { return Err(ApiError::not_found("not found")); }
    let a2 = app.clone();
    let p2 = p.clone();
    let root2 = root.clone();
    let rel2 = rel.clone();
    app.rd(move |c| {
        let app = a2;
        let dir: (i64, String) = c
            .query_row("SELECT id,name FROM files WHERE root_id=? AND path=? AND is_dir=1", params![root2.id, rel2], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(|_| ApiError::not_found("folder not found"))?;
        let limit = q.limit.unwrap_or(500).clamp(1, 2000);
        let (sort_col, is_name) = match q.sort.as_deref() { Some("mtime") => ("f.mtime", false), Some("size") => ("f.size", false), _ => ("f.name_lc", true) };
        let desc = q.order.as_deref() == Some("desc");
        let (cmp, ord) = if desc { ("<", "DESC") } else { (">", "ASC") };
        let mut conds = vec!["f.parent_id=?".to_string()];
        let mut args: Vec<SqlV> = vec![SqlV::Integer(dir.0)];
        if let Some(s) = q.q.as_deref().filter(|s| !s.trim().is_empty()) {
            conds.push("f.name_lc LIKE ? ESCAPE '\\'".into());
            let esc = s.to_lowercase().replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
            args.push(SqlV::Text(format!("%{esc}%")));
        }
        if let Some(k) = q.kind.as_deref().filter(|k| !k.is_empty() && *k != "all") {
            if k == "folder" { conds.push("f.is_dir=1".into()); }
            else if let Some(t) = crate::search::type_sql(k) { conds.push(format!("(f.is_dir=1 OR {t})")); }
        }
        if let Some(cur) = q.cursor.as_deref() {
            let raw = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(cur).map_err(|_| ApiError::bad("bad cursor"))?;
            let v: Value = serde_json::from_slice(&raw).map_err(|_| ApiError::bad("bad cursor"))?;
            let d = v[0].as_i64().unwrap_or(0);
            let id = v[2].as_i64().unwrap_or(0);
            let keyv = if is_name { SqlV::Text(v[1].as_str().unwrap_or("").to_string()) } else { SqlV::Integer(v[1].as_i64().unwrap_or(0)) };
            conds.push(format!("(f.is_dir < ? OR (f.is_dir = ? AND ({sort_col} {cmp} ? OR ({sort_col} = ? AND f.id {cmp} ?))))"));
            args.extend([SqlV::Integer(d), SqlV::Integer(d), keyv.clone(), keyv, SqlV::Integer(id)]);
        }
        let sql = format!(
            "SELECT {FILE_COLS}, {sort_col} FROM files f WHERE {} ORDER BY f.is_dir DESC, {sort_col} {ord}, f.id {ord} LIMIT {}",
            conds.join(" AND "), limit + 1
        );
        let mut st = c.prepare_cached(&sql)?;
        let mut it = st.query(params_from_iter(args.iter()))?;
        let mut items: Vec<Entry> = vec![];
        let mut last_key: Option<Value> = None;
        let mut more = false;
        let mut count = 0usize;
        while let Some(r) = it.next()? {
            count += 1;
            if count > limit { more = true; break; }
            let key_v: Value = if is_name { Value::String(r.get::<_, String>(9)?) } else { Value::from(r.get::<_, i64>(9)?) };
            let is_dir: i64 = r.get(4)?;
            let id: i64 = r.get(0)?;
            last_key = Some(json!([is_dir, key_v, id]));
            if let Some(e) = entry_from_row(&app, &p2, r)? { items.push(e); }
        }
        let next = if more { last_key.map(|k| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(k.to_string())) } else { None };
        let total: i64 = if q.cursor.is_none() {
            c.query_row("SELECT COUNT(*) FROM files WHERE parent_id=?", [dir.0], |r| r.get(0)).unwrap_or(0)
        } else { -1 };
        let (name, path) = (if rel2 == "/" { root2.name.clone() } else { dir.1.clone() }, vpath(&root2, &rel2));
        Ok(Json(json!({
            "path": path, "name": name, "access": access, "read_only": root2.read_only,
            "traverse_only": access == Level::None, "items": items, "next_cursor": next, "total": total,
        })))
    })
    .await
}

pub async fn drives(State(app): State<App>, Auth(p): Auth) -> R<Json<Value>> {
    let items: Vec<Value> = app.roots.read().iter().filter(|r| p.visible(r, "/")).map(|r| {
        json!({"name": r.name, "path": format!("/{}", r.name), "fs_path": if p.is_admin() { Some(r.path.to_string_lossy().to_string()) } else { None },
               "read_only": r.read_only, "access": p.level(r, "/")})
    }).collect();
    Ok(Json(json!({"drives": items})))
}

#[derive(Deserialize)]
pub struct PathQ {
    pub path: String,
    #[serde(default, deserialize_with = "flex_bool")] pub hash: Option<bool>,
    #[serde(default, deserialize_with = "flex_bool")] pub download: Option<bool>,
    pub w: Option<u32>,
    #[serde(default, deserialize_with = "flex_bool")] pub overwrite: Option<bool>,
    #[serde(default, deserialize_with = "flex_bool")] pub mkdirs: Option<bool>,
}

/// Accept `true|false|1|0|yes|no` in query strings.
pub fn flex_bool<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<bool>, D::Error> {
    let s: Option<String> = Option::deserialize(d)?;
    Ok(s.map(|v| matches!(v.to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on")))
}

pub async fn info(State(app): State<App>, Auth(p): Auth, Query(q): Query<PathQ>) -> R<Json<Value>> {
    let (root, rel) = split_vpath_req(&app, &q.path)?;
    need(&p, &root, &rel, Level::Read)?;
    let want_hash = q.hash.unwrap_or(false);
    let a2 = app.clone();
    let (r2, rel2, p2) = (root.clone(), rel.clone(), p.clone());
    let mut entry = app.rd(move |c| {
        c.query_row(&format!("SELECT {FILE_COLS},f.hash,f.indexed_at,(SELECT COUNT(*) FROM chunks WHERE file_id=f.id) FROM files f WHERE f.root_id=? AND f.path=?"), params![r2.id, rel2], |r| {
            let e = entry_from_row(&a2, &p2, r)?;
            Ok((e, r.get::<_, Option<String>>(9)?, r.get::<_, Option<i64>>(10)?, r.get::<_, i64>(11)?))
        }).map_err(|_| ApiError::not_found("not found"))
    }).await?;
    let e = entry.0.take().ok_or_else(|| ApiError::not_found("not found"))?;
    let mut hash = entry.1.clone();
    if want_hash && hash.is_none() && !e.is_dir {
        let real = real_path(&root, &rel, true)?;
        let (rid, rel3) = (root.id, rel.clone());
        let h = blocking(move || {
            let mut f = std::fs::File::open(&real)?;
            let mut hasher = Sha256::new();
            let mut buf = vec![0u8; 256 * 1024];
            loop { let n = f.read(&mut buf)?; if n == 0 { break; } hasher.update(&buf[..n]); }
            Ok(hex::encode(hasher.finalize()))
        }).await?;
        let h2 = h.clone();
        app.wr(move |c| { c.execute("UPDATE files SET hash=? WHERE root_id=? AND path=?", params![h2, rid, rel3])?; Ok(()) }).await?;
        hash = Some(h);
    }
    let mut v = serde_json::to_value(&e).unwrap_or(Value::Null);
    v["hash"] = json!(hash);
    v["indexed_at"] = json!(entry.2);
    v["chunks"] = json!(entry.3);
    Ok(Json(v))
}

// ───────────────────────── content ─────────────────────────

pub fn mime_for(name: &str) -> String {
    let m = mime_guess::from_path(name).first_raw().unwrap_or("application/octet-stream");
    if m.starts_with("text/") || m == "application/json" || m == "application/xml" || m == "application/javascript" {
        format!("{m}; charset=utf-8")
    } else { m.to_string() }
}

fn parse_range(h: &str, size: u64) -> Option<(u64, u64)> {
    let spec = h.strip_prefix("bytes=")?;
    if spec.contains(',') { return None; }
    let (a, b) = spec.split_once('-')?;
    if a.is_empty() {
        let n: u64 = b.parse().ok()?;
        if n == 0 { return None; }
        let n = n.min(size);
        return Some((size - n, size - 1));
    }
    let start: u64 = a.parse().ok()?;
    let end: u64 = if b.is_empty() { size.saturating_sub(1) } else { b.parse().ok()? };
    if start >= size || start > end { return None; }
    Some((start, end.min(size - 1)))
}

pub fn content_disposition(name: &str, attachment: bool) -> String {
    let enc = urlencoding::encode(name);
    let ascii: String = name.chars().map(|c| if c.is_ascii() && c != '"' && c != '\\' && !c.is_control() { c } else { '_' }).collect();
    format!("{}; filename=\"{}\"; filename*=UTF-8''{}", if attachment { "attachment" } else { "inline" }, ascii, enc)
}

/// Stream a file with Range/ETag support. Returns the response and whether it was a "full" fetch (offset 0).
pub async fn serve_file(real: PathBuf, name: &str, headers: &HeaderMap, download: bool) -> R<(Response, bool)> {
    let meta = tokio::fs::metadata(&real).await?;
    if !meta.is_file() { return Err(ApiError::bad("not a file")); }
    let size = meta.len();
    let mtime = meta.modified().ok().and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
    let etag = format!("\"{:x}-{:x}\"", size, mtime);
    if headers.get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok()) == Some(etag.as_str()) && headers.get(header::RANGE).is_none() {
        return Ok((Response::builder().status(StatusCode::NOT_MODIFIED).header(header::ETAG, etag).body(Body::empty()).unwrap(), false));
    }
    let mime = mime_for(name);
    let base = mime.split(';').next().unwrap_or("");
    let mut b = Response::builder()
        .header(header::CONTENT_TYPE, &mime)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::ETAG, &etag)
        .header(header::CACHE_CONTROL, "private, no-cache")
        .header(header::CONTENT_DISPOSITION, content_disposition(name, download));
    // Anything a browser could run as a document (HTML, SVG, and every other XML flavour: .rss, .atom, .mathml, ...)
    // is served from this origin, so it must not get to act as the signed-in user. Only plain media and text are
    // exempt from the sandbox; everything else, including types we have never heard of, gets it.
    let inline_safe = (base.starts_with("image/") && base != "image/svg+xml")
        || base.starts_with("video/") || base.starts_with("audio/") || base.starts_with("font/")
        || matches!(base, "application/pdf" | "text/plain" | "text/csv" | "text/markdown" | "application/json");
    b = b.header(header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    if !inline_safe {
        b = b.header("content-security-policy", "sandbox; default-src 'none'; style-src 'unsafe-inline'; img-src data:");
    }
    let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok()).and_then(|h| parse_range(h, size));
    if headers.get(header::RANGE).is_some() && range.is_none() && size > 0 {
        return Ok((Response::builder().status(StatusCode::RANGE_NOT_SATISFIABLE).header(header::CONTENT_RANGE, format!("bytes */{size}")).body(Body::empty()).unwrap(), false));
    }
    let mut f = tokio::fs::File::open(&real).await?;
    let (status, start, len) = match range {
        Some((s, e)) => {
            f.seek(SeekFrom::Start(s)).await?;
            b = b.header(header::CONTENT_RANGE, format!("bytes {s}-{e}/{size}"));
            (StatusCode::PARTIAL_CONTENT, s, e - s + 1)
        }
        None => (StatusCode::OK, 0, size),
    };
    let stream = tokio_util::io::ReaderStream::with_capacity(f.take(len), 128 * 1024);
    let resp = b.status(status).header(header::CONTENT_LENGTH, len).body(Body::from_stream(stream)).unwrap();
    Ok((resp, start == 0))
}

pub async fn content(State(app): State<App>, Auth(p): Auth, Query(q): Query<PathQ>, headers: HeaderMap) -> R<Response> {
    let (root, rel) = split_vpath_req(&app, &q.path)?;
    need(&p, &root, &rel, Level::Read)?;
    let real = real_path(&root, &rel, true)?;
    let (resp, _) = serve_file(real, rel_name(&rel), &headers, q.download.unwrap_or(false)).await?;
    Ok(resp)
}

pub async fn put_content(State(app): State<App>, Auth(p): Auth, Query(q): Query<PathQ>, body: Body) -> R<Json<Value>> {
    let (root, rel) = split_vpath_req(&app, &q.path)?;
    need(&p, &root, &rel, Level::Write)?;
    valid_name(rel_name(&rel))?;
    if rel == "/" { return Err(ApiError::bad("invalid path")); }
    let parent_rel = rel_parent(&rel);
    let created_dirs = if q.mkdirs.unwrap_or(false) { Some(ensure_dirs(&root, &parent_rel)?) } else { None };
    let real = real_path(&root, &rel, false)?;
    if real.is_dir() { return Err(ApiError::conflict("a folder with that name exists")); }
    if real.exists() && !q.overwrite.unwrap_or(true) { return Err(ApiError::conflict("file exists")); }
    let dir = real.parent().ok_or_else(|| ApiError::bad("invalid path"))?.to_path_buf();
    let tmp = dir.join(format!(".stash-tmp-{}", rand_token(6)));
    let mut f = tokio::fs::File::create(&tmp).await?;
    let mut stream = body.into_data_stream();
    let mut total = 0u64;
    let res: R<()> = async {
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| ApiError::bad(format!("upload interrupted: {e}")))?;
            total += chunk.len() as u64;
            f.write_all(&chunk).await?;
        }
        f.flush().await?;
        Ok(())
    }.await;
    drop(f);
    if let Err(e) = res { let _ = tokio::fs::remove_file(&tmp).await; return Err(e); }
    tokio::fs::rename(&tmp, &real).await?;
    let (a2, r2) = (app.clone(), root.clone());
    let reconcile_from = created_dirs.flatten().unwrap_or(parent_rel);
    blocking(move || { reconcile_dirs(&a2, &r2, &[reconcile_from]); Ok(()) }).await?;
    app.audit(&p.name, "file.write", &vpath(&root, &rel), &p.ip, &format!("{total} bytes"));
    Ok(Json(json!({"path": vpath(&root, &rel), "size": total})))
}

/// mkdir -p inside a root, jail-checked per component. Returns the top-most *parent that already existed*
/// when something was created (so the caller can reconcile from there), else None.
pub fn ensure_dirs(root: &RootInfo, rel_dir: &str) -> R<Option<String>> {
    let mut cur = root.path.clone();
    let mut cur_rel = String::from("/");
    let mut first_created: Option<String> = None;
    for c in rel_dir.split('/').filter(|c| !c.is_empty()) {
        valid_name(c)?;
        cur.push(c);
        let next_rel = rel_join(&cur_rel, c);
        if !cur.exists() {
            std::fs::create_dir(&cur)?;
            if first_created.is_none() { first_created = Some(cur_rel.clone()); }
        }
        let canon = std::fs::canonicalize(&cur)?;
        if !canon.starts_with(&root.path) { return Err(ApiError::forbidden("path escapes root")); }
        cur = canon;
        cur_rel = next_rel;
    }
    Ok(first_created)
}

// ───────────────────────── thumbnails ─────────────────────────

pub async fn thumb(State(app): State<App>, Auth(p): Auth, Query(q): Query<PathQ>) -> R<Response> {
    let (root, rel) = split_vpath_req(&app, &q.path)?;
    need(&p, &root, &rel, Level::Read)?;
    let real = real_path(&root, &rel, true)?;
    let w = q.w.unwrap_or(256).clamp(32, 1024);
    thumb_for(&app, real, w).await
}

pub async fn thumb_for(app: &App, real: PathBuf, w: u32) -> R<Response> {
    static SEM: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
    let ext = real.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let is_img = matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "gif" | "webp");
    let is_vid = matches!(ext.as_str(), "mp4" | "mov" | "m4v" | "mkv" | "webm" | "avi");
    if !is_img && !is_vid { return Err(ApiError::not_found("no thumbnail")); }
    let meta = tokio::fs::metadata(&real).await?;
    let mtime = meta.modified().ok().and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
    let key = hex::encode(&Sha256::digest(format!("{}|{}|{}|{}", real.display(), mtime, meta.len(), w).as_bytes())[..12]);
    let dir = app.config_dir.join("thumbs").join(&key[..2]);
    for e in ["jpg", "png"] {
        let f = dir.join(format!("{key}.{e}"));
        if f.exists() {
            let bytes = tokio::fs::read(&f).await?;
            if let Ok(h) = std::fs::OpenOptions::new().write(true).open(&f) { let _ = h.set_modified(std::time::SystemTime::now()); }
            return Ok(thumb_resp(bytes, e));
        }
    }
    let _permit = SEM.acquire().await.map_err(|_| ApiError::internal("busy"))?;
    let (dir2, key2) = (dir.clone(), key.clone());
    let cache_root = app.config_dir.join("thumbs");
    let (bytes, e) = blocking(move || {
        let (bytes, e) = if is_img {
            if meta.len() > 80 * 1024 * 1024 { return Err(ApiError::not_found("too large")); }
            make_image_thumb(&real, w).map_err(|e| ApiError::not_found(format!("thumbnail failed: {e}")))?
        } else {
            make_video_thumb(&real, w).ok_or_else(|| ApiError::not_found("no thumbnail"))?
        };
        std::fs::create_dir_all(&dir2)?;
        std::fs::write(dir2.join(format!("{key2}.{e}")), &bytes)?;
        prune_thumbs(&cache_root, 256 * 1024 * 1024);
        Ok((bytes, e))
    }).await?;
    Ok(thumb_resp(bytes, e))
}

fn thumb_resp(bytes: Vec<u8>, ext: &str) -> Response {
    Response::builder()
        .header(header::CONTENT_TYPE, if ext == "png" { "image/png" } else { "image/jpeg" })
        .header(header::CACHE_CONTROL, "private, max-age=86400")
        .body(Body::from(bytes)).unwrap()
}

fn make_image_thumb(path: &Path, w: u32) -> anyhow::Result<(Vec<u8>, &'static str)> {
    use image::{ImageDecoder, ImageReader};
    let mut dec = ImageReader::open(path)?.with_guessed_format()?.into_decoder()?;
    let orient = dec.orientation().ok();
    let mut img = image::DynamicImage::from_decoder(dec)?;
    if let Some(o) = orient { img.apply_orientation(o); }
    let t = img.thumbnail(w, w);
    let mut out = std::io::Cursor::new(Vec::new());
    if t.color().has_alpha() {
        t.write_to(&mut out, image::ImageFormat::Png)?;
        Ok((out.into_inner(), "png"))
    } else {
        let rgb = t.to_rgb8();
        let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 80);
        enc.encode_image(&rgb)?;
        Ok((out.into_inner(), "jpg"))
    }
}

fn make_video_thumb(path: &Path, w: u32) -> Option<(Vec<u8>, &'static str)> {
    let out = std::process::Command::new("ffmpeg")
        .args(["-v", "error", "-ss", "1", "-i"]).arg(path)
        .args(["-frames:v", "1", "-vf", &format!("scale='min({w},iw)':-2"), "-f", "image2pipe", "-vcodec", "mjpeg", "-"])
        .stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).output().ok()?;
    if out.status.success() && !out.stdout.is_empty() { Some((out.stdout, "jpg")) } else { None }
}

fn prune_thumbs(root: &Path, cap: u64) {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    if N.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % 40 != 0 { return; }
    let mut files: Vec<(std::time::SystemTime, u64, PathBuf)> = vec![];
    if let Ok(rd) = std::fs::read_dir(root) {
        for d in rd.flatten() {
            if let Ok(rd2) = std::fs::read_dir(d.path()) {
                for f in rd2.flatten() {
                    if let Ok(m) = f.metadata() { files.push((m.modified().unwrap_or(std::time::UNIX_EPOCH), m.len(), f.path())); }
                }
            }
        }
    }
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    if total <= cap { return; }
    files.sort_by_key(|f| f.0);
    for (_, len, p) in files {
        if total <= cap * 3 / 4 { break; }
        if std::fs::remove_file(p).is_ok() { total -= len; }
    }
}

// ───────────────────────── text preview of office/pdf ─────────────────────────

pub async fn text_preview(State(app): State<App>, Auth(p): Auth, Query(q): Query<PathQ>) -> R<Json<Value>> {
    let (root, rel) = split_vpath_req(&app, &q.path)?;
    need(&p, &root, &rel, Level::Read)?;
    let real = real_path(&root, &rel, true)?;
    let ext = rel_name(&rel).rsplit('.').next().unwrap_or("").to_lowercase();
    if !extract::can_extract(&ext) { return Err(ApiError::bad("no text preview for this file type")); }
    let (mut t, mb) = (std::time::Duration::from_secs(app.cfg.index.extract_timeout_secs), app.cfg.index.max_extract_mb);
    if extract::ocr_enabled() && (extract::is_image_ext(&ext) || ext == "pdf") { t = t.max(std::time::Duration::from_secs(app.cfg.index.ocr_timeout_secs)); }
    let segs = blocking(move || extract::extract_sandboxed(&real, &ext, t, 2048).map_err(|e| ApiError::bad(format!("could not extract text: {e}")))).await?;
    let _ = mb;
    let mut total = 0usize;
    let mut out = vec![];
    for s in segs {
        if total > 400_000 { break; }
        total += s.text.len();
        out.push(json!({"loc": s.loc, "text": s.text}));
    }
    Ok(Json(json!({"segments": out, "truncated": total > 400_000})))
}

// ───────────────────────── file operations ─────────────────────────

#[derive(Deserialize)]
pub struct MoveBody { pub paths: Vec<String>, pub dest: String }
#[derive(Deserialize)]
pub struct RenameBody { pub path: String, pub name: String }
#[derive(Deserialize)]
pub struct DeleteBody { pub paths: Vec<String> }
#[derive(Deserialize)]
pub struct MkdirBody { pub path: String }

pub fn unique_name(dir: &Path, name: &str, suffix: &str) -> String {
    if !dir.join(name).exists() { return name.to_string(); }
    let (stem, ext) = match name.rfind('.') { Some(i) if i > 0 => (&name[..i], &name[i..]), _ => (name, "") };
    for n in 1..10_000 {
        let cand = if n == 1 && !suffix.is_empty() { format!("{stem} ({suffix}){ext}") } else if suffix.is_empty() { format!("{stem} ({n}){ext}") } else { format!("{stem} ({suffix} {n}){ext}") };
        if !dir.join(&cand).exists() { return cand; }
    }
    format!("{stem}-{}{ext}", rand_token(3))
}

/// Admits only the paths `p` may read, so a `none` grant on a subfolder still holds inside bulk operations
/// (zip, copy, move, shares) that walk a folder the user can otherwise read.
pub type Gate = std::sync::Arc<dyn Fn(&Path) -> bool + Send + Sync>;

pub fn read_gate(p: Principal, root: RootInfo) -> Gate {
    std::sync::Arc::new(move |path: &Path| match path.strip_prefix(&root.path) {
        Ok(r) => {
            let rel = if r.as_os_str().is_empty() { "/".to_string() } else { format!("/{}", r.to_string_lossy()) };
            p.level(&root, &rel) >= Level::Read
        }
        Err(_) => false,
    })
}

/// What `copy_recursive` actually copied, so a cross-drive move deletes exactly that and nothing else.
#[derive(Default)]
struct Copied { files: Vec<PathBuf>, dirs: Vec<PathBuf> }

/// Copy `src` to `dst`. Skips ignored names, links that leave `root` and anything `gate` refuses. Copied entries are
/// recorded in `out` (symlinks are recorded as the link itself, never their target's contents) when `record` is set.
fn copy_recursive(src: &Path, dst: &Path, root: &Path, gate: Option<&Gate>, out: &mut Copied, record: bool) -> std::io::Result<()> {
    if gate.map_or(false, |g| !g(src)) { return Ok(()); }
    let is_link = std::fs::symlink_metadata(src)?.file_type().is_symlink();
    if is_link {
        let t = std::fs::canonicalize(src)?;
        if !t.starts_with(root) || gate.map_or(false, |g| !g(&t)) { return Ok(()); }
    }
    let rec = record && !is_link;
    let m = std::fs::metadata(src)?;
    if m.is_dir() {
        std::fs::create_dir(dst)?;
        if rec { out.dirs.push(src.to_path_buf()); }
        for e in std::fs::read_dir(src)? {
            let e = e?;
            let n = e.file_name();
            if crate::scan::default_ignored(&n.to_string_lossy()) { continue; }
            copy_recursive(&e.path(), &dst.join(&n), root, gate, out, rec)?;
        }
    } else {
        let tmp = dst.with_file_name(format!(".stash-tmp-{}", rand_token(5)));
        std::fs::copy(src, &tmp)?;
        std::fs::rename(&tmp, dst)?;
        if rec { out.files.push(src.to_path_buf()); }
    }
    if record && is_link { out.files.push(src.to_path_buf()); }
    Ok(())
}

fn db_move(app: &App, root: &RootInfo, old: &str, new: &str) -> bool {
    let res = app.db.write(|c| -> rusqlite::Result<bool> {
        let tx = c.transaction()?;
        let row: Option<(i64, bool)> = tx.query_row("SELECT id,is_dir FROM files WHERE root_id=? AND path=?", params![root.id, old], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? != 0))).ok();
        let Some((id, is_dir)) = row else { return Ok(false) };
        let pid: Option<i64> = tx.query_row("SELECT id FROM files WHERE root_id=? AND path=?", params![root.id, rel_parent(new)], |r| r.get(0)).ok();
        let Some(pid) = pid else { return Ok(false) };
        let name = rel_name(new).to_string();
        let ext = if is_dir { None } else { Path::new(&name).extension().map(|e| e.to_string_lossy().to_lowercase()) };
        let mime = if is_dir { None } else { mime_guess::from_path(&name).first_raw().map(|s| s.to_string()) };
        if is_dir {
            // substr() counts characters, so the cut point must too (not bytes)
            let (lo, hi) = below(old);
            let cut = old.chars().count() as i64 + 1;
            tx.execute("UPDATE files SET path=?1 || substr(path, ?2) WHERE root_id=?3 AND path>=?4 AND path<?5", params![new, cut, root.id, lo, hi])?;
            tx.execute("UPDATE shares SET path=?1 || substr(path, ?2) WHERE root_name=?3 AND path>=?4 AND path<?5", params![new, cut, root.name, lo, hi])?;
        }
        tx.execute("UPDATE files SET path=?,name=?,name_lc=?,parent_id=?,ext=?,mime=? WHERE id=?", params![new, name, name.to_lowercase(), pid, ext, mime, id])?;
        tx.execute("UPDATE shares SET path=? WHERE root_name=? AND path=?", params![new, root.name, old])?;
        tx.commit()?;
        Ok(true)
    });
    res.unwrap_or(false)
}

fn guard_not_into_self(src_rel: &str, dst_rel: &str) -> R<()> {
    if within(src_rel, dst_rel) { return Err(ApiError::bad("cannot move or copy a folder into itself")); }
    Ok(())
}

pub async fn move_items(State(app): State<App>, Auth(p): Auth, Json(b): Json<MoveBody>) -> R<Json<Value>> {
    transfer(app, p, b, false).await
}
pub async fn copy_items(State(app): State<App>, Auth(p): Auth, Json(b): Json<MoveBody>) -> R<Json<Value>> {
    transfer(app, p, b, true).await
}

async fn transfer(app: App, p: Principal, b: MoveBody, copy: bool) -> R<Json<Value>> {
    let (droot, drel) = split_vpath_req(&app, &b.dest)?;
    need(&p, &droot, &drel, Level::Write)?;
    let ddir = real_path(&droot, &drel, true)?;
    if !ddir.is_dir() { return Err(ApiError::bad("destination is not a folder")); }
    let a2 = app.clone();
    blocking(move || {
        let app = a2;
        let mut done = vec![];
        let mut errors = vec![];
        let mut dirty: std::collections::HashMap<i64, (RootInfo, Vec<String>)> = Default::default();
        for sp in &b.paths {
            let r: R<String> = (|| {
                let (sroot, srel) = split_vpath_req(&app, sp)?;
                if srel == "/" { return Err(ApiError::bad("cannot move a drive")); }
                need(&p, &sroot, &srel, if copy { Level::Read } else { Level::Write })?;
                // a move acts on the entry itself (a symlink is moved, not its target); a copy follows links
                let src = if copy { real_path(&sroot, &srel, true)? } else { real_leaf(&sroot, &srel)? };
                let gate = read_gate(p.clone(), sroot.clone());
                if sroot.id == droot.id { guard_not_into_self(&srel, &drel)?; }
                else if src.is_dir() && ddir.starts_with(&src) { return Err(ApiError::bad("cannot move or copy a folder into itself")); }
                let name = rel_name(&srel).to_string();
                let final_name = if copy { unique_name(&ddir, &name, "copy") } else {
                    if ddir.join(&name).exists() && !(sroot.id == droot.id && rel_parent(&srel) == drel) { return Err(ApiError::conflict(format!("“{name}” already exists in the destination"))); }
                    name.clone()
                };
                let dst = ddir.join(&final_name);
                let new_rel = rel_join(&drel, &final_name);
                if copy {
                    copy_recursive(&src, &dst, &sroot.path, Some(&gate), &mut Copied::default(), false)?;
                    dirty.entry(droot.id).or_insert((droot.clone(), vec![])).1.push(drel.clone());
                } else if sroot.id == droot.id {
                    if srel == new_rel { return Ok(vpath(&droot, &new_rel)); }
                    std::fs::rename(&src, &dst)?;
                    if !db_move(&app, &droot, &srel, &new_rel) {
                        dirty.entry(sroot.id).or_insert((sroot.clone(), vec![])).1.push(rel_parent(&srel));
                        dirty.entry(droot.id).or_insert((droot.clone(), vec![])).1.push(drel.clone());
                    } else {
                        let mut ev = Event::file("file.moved", &droot.name, &vpath(&droot, &new_rel), dst.is_dir(), 0);
                        ev.old_path = Some(vpath(&sroot, &srel));
                        app.emit(ev);
                    }
                } else {
                    // Delete only what was really copied. Ignored names, out-of-drive links and anything this user
                    // may not read stay where they are instead of being destroyed with the source folder.
                    let mut copied = Copied::default();
                    copy_recursive(&src, &dst, &sroot.path, Some(&gate), &mut copied, true)?;
                    for f in &copied.files { std::fs::remove_file(f)?; }
                    for d in copied.dirs.iter().rev() { let _ = std::fs::remove_dir(d); } // non-empty (left-overs): stays
                    dirty.entry(sroot.id).or_insert((sroot.clone(), vec![])).1.push(rel_parent(&srel));
                    dirty.entry(droot.id).or_insert((droot.clone(), vec![])).1.push(drel.clone());
                }
                app.audit(&p.name, if copy { "file.copy" } else { "file.move" }, sp, &p.ip, &vpath(&droot, &new_rel));
                Ok(vpath(&droot, &new_rel))
            })();
            match r { Ok(v) => done.push(v), Err(e) => errors.push(json!({"path": sp, "error": e.2})) }
        }
        for (_, (r, dirs)) in dirty { reconcile_dirs(&app, &r, &dirs); }
        Ok(Json(json!({"done": done, "errors": errors})))
    }).await
}

pub async fn rename(State(app): State<App>, Auth(p): Auth, Json(b): Json<RenameBody>) -> R<Json<Value>> {
    valid_name(&b.name)?;
    let (root, rel) = split_vpath_req(&app, &b.path)?;
    if rel == "/" { return Err(ApiError::bad("cannot rename a drive")); }
    need(&p, &root, &rel, Level::Write)?;
    let a2 = app.clone();
    blocking(move || {
        let app = a2;
        let src = real_leaf(&root, &rel)?;
        let new_rel = rel_join(&rel_parent(&rel), &b.name);
        let dst = src.parent().ok_or_else(|| ApiError::bad("bad path"))?.join(&b.name);
        if dst.exists() && dst != src { return Err(ApiError::conflict(format!("“{}” already exists", b.name))); }
        let is_dir = src.is_dir();
        std::fs::rename(&src, &dst)?;
        if !db_move(&app, &root, &rel, &new_rel) { reconcile_dirs(&app, &root, &[rel_parent(&rel)]); }
        else {
            let mut ev = Event::file("file.moved", &root.name, &vpath(&root, &new_rel), is_dir, 0);
            ev.old_path = Some(vpath(&root, &rel));
            app.emit(ev);
        }
        app.audit(&p.name, "file.rename", &b.path, &p.ip, &b.name);
        Ok(Json(json!({"path": vpath(&root, &new_rel)})))
    }).await
}

pub async fn mkdir(State(app): State<App>, Auth(p): Auth, Json(b): Json<MkdirBody>) -> R<Json<Value>> {
    let (root, rel) = split_vpath_req(&app, &b.path)?;
    if rel == "/" { return Err(ApiError::bad("invalid path")); }
    valid_name(rel_name(&rel))?;
    need(&p, &root, &rel, Level::Write)?;
    let a2 = app.clone();
    blocking(move || {
        let parent_real = real_path(&root, &rel_parent(&rel), true)?;
        let dst = parent_real.join(rel_name(&rel));
        if dst.exists() { return Err(ApiError::conflict("already exists")); }
        std::fs::create_dir(&dst)?;
        reconcile_dirs(&a2, &root, &[rel_parent(&rel)]);
        a2.audit(&p.name, "file.mkdir", &b.path, &p.ip, "");
        Ok(Json(json!({"path": vpath(&root, &rel)})))
    }).await
}

fn dir_size(app: &App, root: &RootInfo, rel: &str) -> i64 {
    let (lo, hi) = below(rel);
    app.db.read(|c| -> rusqlite::Result<i64> {
        c.query_row("SELECT COALESCE(SUM(size),0) FROM files WHERE root_id=? AND is_dir=0 AND path>=? AND path<?", params![root.id, lo, hi], |r| r.get(0))
    }).unwrap_or(0)
}

pub async fn delete_items(State(app): State<App>, Auth(p): Auth, Json(b): Json<DeleteBody>) -> R<Json<Value>> {
    let a2 = app.clone();
    blocking(move || {
        let app = a2;
        let mut done = vec![];
        let mut errors = vec![];
        let mut dirty: std::collections::HashMap<i64, (RootInfo, Vec<String>)> = Default::default();
        for sp in &b.paths {
            let r: R<()> = (|| {
                let (root, rel) = split_vpath_req(&app, sp)?;
                if rel == "/" { return Err(ApiError::bad("cannot delete a drive")); }
                need(&p, &root, &rel, Level::Write)?;
                let src = real_leaf(&root, &rel)?; // a symlink is trashed itself, never its target
                let lm = std::fs::symlink_metadata(&src)?;
                let is_dir = lm.is_dir();
                let size = if is_dir { dir_size(&app, &root, &rel) } else { lm.len() as i64 };
                let tid = format!("{}-{}", now(), rand_token(4));
                let tdir = root.path.join(".stash-trash").join(&tid);
                std::fs::create_dir_all(&tdir)?;
                let name = rel_name(&rel).to_string();
                std::fs::rename(&src, tdir.join(&name))?;
                let (rid, rname, relc, uid) = (root.id, root.name.clone(), rel.clone(), p.user_id);
                app.db.write(|c| -> rusqlite::Result<()> {
                    c.execute("INSERT INTO trash(root_id,root_name,orig_path,trash_rel,name,is_dir,size,trashed_at,trashed_by) VALUES(?,?,?,?,?,?,?,?,?)",
                        params![rid, rname, relc, tid, name, is_dir as i64, size, now(), uid])?;
                    Ok(())
                })?;
                dirty.entry(root.id).or_insert((root.clone(), vec![])).1.push(rel_parent(&rel));
                app.audit(&p.name, "file.delete", sp, &p.ip, "moved to trash");
                Ok(())
            })();
            match r { Ok(_) => done.push(sp.clone()), Err(e) => errors.push(json!({"path": sp, "error": e.2})) }
        }
        for (_, (r, dirs)) in dirty { reconcile_dirs(&app, &r, &dirs); }
        Ok(Json(json!({"done": done, "errors": errors})))
    }).await
}

// ───────────────────────── trash ─────────────────────────

fn trash_visible(p: &Principal, app: &App, root_name: &str, orig: &str, by: Option<i64>) -> Option<RootInfo> {
    let root = app.root_by_name(root_name)?;
    if p.is_admin() || p.level(&root, orig) >= Level::Write || by == Some(p.user_id) { Some(root) } else { None }
}

pub async fn trash_list(State(app): State<App>, Auth(p): Auth) -> R<Json<Value>> {
    let a2 = app.clone();
    app.rd(move |c| {
        let mut st = c.prepare("SELECT t.id,t.root_name,t.orig_path,t.name,t.is_dir,t.size,t.trashed_at,t.trashed_by,u.name FROM trash t LEFT JOIN users u ON u.id=t.trashed_by ORDER BY t.trashed_at DESC LIMIT 2000")?;
        let rows = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, i64>(4)?, r.get::<_, i64>(5)?, r.get::<_, i64>(6)?, r.get::<_, Option<i64>>(7)?, r.get::<_, Option<String>>(8)?)))?;
        let mut items = vec![];
        for r in rows {
            let r = r?;
            if let Some(root) = trash_visible(&p, &a2, &r.1, &r.2, r.7) {
                items.push(json!({"id": r.0, "name": r.3, "original_path": vpath(&root, &r.2), "is_dir": r.4 != 0, "size": r.5, "trashed_at": r.6, "trashed_by": r.8,
                    "ext": Path::new(&r.3).extension().map(|e| e.to_string_lossy().to_lowercase())}));
            }
        }
        Ok(Json(json!({"items": items, "retention_days": a2.cfg.server.trash_retention_days})))
    }).await
}

#[derive(Deserialize)]
pub struct IdsBody { pub ids: Vec<i64> }

struct TrashRow { id: i64, root_name: String, orig: String, trash_rel: String, name: String, by: Option<i64> }

fn load_trash(c: &rusqlite::Connection, id: i64) -> rusqlite::Result<TrashRow> {
    c.query_row("SELECT id,root_name,orig_path,trash_rel,name,trashed_by FROM trash WHERE id=?", [id], |r| Ok(TrashRow { id: r.get(0)?, root_name: r.get(1)?, orig: r.get(2)?, trash_rel: r.get(3)?, name: r.get(4)?, by: r.get(5)? }))
}

pub async fn trash_restore(State(app): State<App>, Auth(p): Auth, Json(b): Json<IdsBody>) -> R<Json<Value>> {
    let a2 = app.clone();
    blocking(move || {
        let app = a2;
        let mut restored = vec![];
        let mut errors = vec![];
        for id in b.ids {
            let r: R<String> = (|| {
                let t = app.db.read(|c| load_trash(c, id))?;
                let root = trash_visible(&p, &app, &t.root_name, &t.orig, t.by).ok_or_else(|| ApiError::forbidden("not allowed"))?;
                need(&p, &root, &t.orig, Level::Write)?;
                let src = root.path.join(".stash-trash").join(&t.trash_rel).join(&t.name);
                if !src.exists() { return Err(ApiError::not_found("trashed item is gone")); }
                let parent_rel = rel_parent(&t.orig);
                let from = ensure_dirs(&root, &parent_rel)?;
                let pdir = real_path(&root, &parent_rel, true)?;
                let name = unique_name(&pdir, &t.name, "restored");
                std::fs::rename(&src, pdir.join(&name))?;
                let _ = std::fs::remove_dir(root.path.join(".stash-trash").join(&t.trash_rel));
                app.db.write(|c| -> rusqlite::Result<()> { c.execute("DELETE FROM trash WHERE id=?", [t.id])?; Ok(()) })?;
                reconcile_dirs(&app, &root, &[from.unwrap_or(parent_rel.clone())]);
                app.audit(&p.name, "file.restore", &vpath(&root, &t.orig), &p.ip, "");
                Ok(vpath(&root, &rel_join(&parent_rel, &name)))
            })();
            match r { Ok(v) => restored.push(v), Err(e) => errors.push(json!({"id": id, "error": e.2})) }
        }
        Ok(Json(json!({"restored": restored, "errors": errors})))
    }).await
}

fn purge_one(app: &App, t: &TrashRow) {
    if let Some(root) = app.root_by_name(&t.root_name) {
        let _ = std::fs::remove_dir_all(root.path.join(".stash-trash").join(&t.trash_rel));
    }
    let id = t.id;
    let _ = app.db.write(|c| -> rusqlite::Result<()> { c.execute("DELETE FROM trash WHERE id=?", [id])?; Ok(()) });
}

pub async fn trash_delete(State(app): State<App>, Auth(p): Auth, AxPath(id): AxPath<i64>) -> R<Json<Value>> {
    let a2 = app.clone();
    blocking(move || {
        let t = a2.db.read(|c| load_trash(c, id))?;
        trash_visible(&p, &a2, &t.root_name, &t.orig, t.by).ok_or_else(|| ApiError::forbidden("not allowed"))?;
        purge_one(&a2, &t);
        a2.audit(&p.name, "trash.purge", &t.orig, &p.ip, "permanent");
        Ok(Json(json!({"ok": true})))
    }).await
}

pub async fn trash_empty(State(app): State<App>, Auth(p): Auth) -> R<Json<Value>> {
    let a2 = app.clone();
    blocking(move || {
        let ids: Vec<i64> = a2.db.read(|c| -> rusqlite::Result<Vec<i64>> { c.prepare("SELECT id FROM trash")?.query_map([], |r| r.get(0))?.collect() })?;
        let mut n = 0;
        for id in ids {
            if let Ok(t) = a2.db.read(|c| load_trash(c, id)) {
                if trash_visible(&p, &a2, &t.root_name, &t.orig, t.by).is_some() { purge_one(&a2, &t); n += 1; }
            }
        }
        a2.audit(&p.name, "trash.empty", "", &p.ip, &format!("{n} items"));
        Ok(Json(json!({"purged": n})))
    }).await
}

pub fn purge_expired_trash(app: &App) {
    let cutoff = now() - app.cfg.server.trash_retention_days as i64 * 86400;
    let ids: Vec<i64> = app.db.read(|c| -> rusqlite::Result<Vec<i64>> {
        c.prepare("SELECT id FROM trash WHERE trashed_at<?")?.query_map([cutoff], |r| r.get(0))?.collect()
    }).unwrap_or_default();
    for id in ids { if let Ok(t) = app.db.read(|c| load_trash(c, id)) { purge_one(app, &t); } }
}

// ───────────────────────── recent ─────────────────────────

pub async fn recent(State(app): State<App>, Auth(p): Auth, Query(q): Query<ListQ>) -> R<Json<Value>> {
    let limit = q.limit.unwrap_or(100).clamp(1, 500);
    let a2 = app.clone();
    app.rd(move |c| {
        let mut out: Vec<Entry> = vec![];
        let mut offset = 0;
        for _ in 0..8 {
            let mut st = c.prepare_cached(&format!("SELECT {FILE_COLS} FROM files f WHERE f.is_dir=0 ORDER BY f.mtime DESC LIMIT 400 OFFSET ?"))?;
            let mut it = st.query([offset])?;
            let mut n = 0;
            while let Some(r) = it.next()? {
                n += 1;
                if let Some(e) = entry_from_row(&a2, &p, r)? { if e.access >= Level::Read { out.push(e); } }
                if out.len() >= limit { break; }
            }
            if out.len() >= limit || n < 400 { break; }
            offset += 400;
        }
        Ok(Json(json!({"items": out})))
    }).await
}

// ───────────────────────── zip download ─────────────────────────

struct ChanWriter { tx: tokio::sync::mpsc::Sender<std::io::Result<bytes::Bytes>>, buf: Vec<u8> }
impl Write for ChanWriter {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.buf.extend_from_slice(b);
        if self.buf.len() >= 64 * 1024 { self.flush()?; }
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        if self.buf.is_empty() { return Ok(()); }
        let out = bytes::Bytes::from(std::mem::take(&mut self.buf));
        self.tx.blocking_send(Ok(out)).map_err(|_| std::io::Error::new(std::io::ErrorKind::BrokenPipe, "client went away"))
    }
}

fn collect_zip_entries(real: &Path, arc: &str, root: &Path, gate: Option<&Gate>, out: &mut Vec<(PathBuf, String, bool)>) {
    if gate.map_or(false, |g| !g(real)) { return; }
    let Ok(lm) = std::fs::symlink_metadata(real) else { return };
    if lm.file_type().is_symlink() {
        match std::fs::canonicalize(real) { Ok(t) if t.starts_with(root) && gate.map_or(true, |g| g(&t)) => {} _ => return }
    }
    let Ok(m) = std::fs::metadata(real) else { return };
    if m.is_dir() {
        out.push((real.to_path_buf(), format!("{arc}/"), true));
        if let Ok(rd) = std::fs::read_dir(real) {
            let mut v: Vec<_> = rd.flatten().collect();
            v.sort_by_key(|e| e.file_name());
            for e in v {
                let n = e.file_name().to_string_lossy().into_owned();
                if crate::scan::default_ignored(&n) { continue; }
                collect_zip_entries(&e.path(), &format!("{arc}/{n}"), root, gate, out);
            }
        }
    } else if m.is_file() {
        out.push((real.to_path_buf(), arc.to_string(), false));
    }
}

/// Stream a ZIP of the given (real path, archive name, root, read filter) items.
pub fn zip_response(items: Vec<(PathBuf, String, PathBuf, Option<Gate>)>, filename: String) -> Response {
    let (tx, mut rx) = tokio::sync::mpsc::channel::<std::io::Result<bytes::Bytes>>(8);
    std::thread::spawn(move || {
        let mut entries = vec![];
        for (real, arc, root, gate) in &items { collect_zip_entries(real, arc, root, gate.as_ref(), &mut entries); }
        let w = ChanWriter { tx: tx.clone(), buf: Vec::new() };
        let mut zw = crate::zipstream::StreamZip::new(w);
        for (real, arc, is_dir) in entries {
            let mtime = std::fs::metadata(&real).ok().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
            if is_dir {
                if zw.add_dir(&arc, mtime).is_err() { return; }
                continue;
            }
            let ext = real.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            let stored = matches!(ext.as_str(), "zip" | "jpg" | "jpeg" | "png" | "gif" | "webp" | "mp4" | "mov" | "mkv" | "mp3" | "m4a" | "gz" | "7z" | "rar" | "pdf" | "heic" | "webm" | "dmg" | "xz" | "docx" | "xlsx" | "pptx");
            let Ok(f) = std::fs::File::open(&real) else { continue };
            if zw.add_file(&arc, f, mtime, !stored).is_err() { return; }
        }
        let _ = zw.finish();
    });
    let stream = async_stream::stream! { while let Some(b) = rx.recv().await { yield b; } };
    Response::builder()
        .header(header::CONTENT_TYPE, "application/zip")
        .header(header::CONTENT_DISPOSITION, content_disposition(&filename, true))
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::from_stream(stream)).unwrap()
}

pub fn query_paths(raw: &Option<String>) -> Vec<String> {
    raw.as_deref().unwrap_or("").split('&').filter_map(|kv| {
        let (k, v) = kv.split_once('=')?;
        if k != "path" { return None; }
        urlencoding::decode(&v.replace('+', " ")).ok().map(|s| s.into_owned())
    }).collect()
}

pub async fn zip_download(State(app): State<App>, Auth(p): Auth, RawQuery(raw): RawQuery) -> R<Response> {
    let paths = query_paths(&raw);
    if paths.is_empty() { return Err(ApiError::bad("path required")); }
    let mut items = vec![];
    let mut single_name = None;
    for vp in &paths {
        let (root, rel) = split_vpath_req(&app, vp)?;
        need(&p, &root, &rel, Level::Read)?;
        let real = real_path(&root, &rel, true)?;
        let name = if rel == "/" { root.name.clone() } else { rel_name(&rel).to_string() };
        single_name = Some(name.clone());
        let gate = read_gate(p.clone(), root.clone());
        items.push((real, name, root.path.clone(), Some(gate)));
    }
    let fname = if items.len() == 1 { format!("{}.zip", single_name.unwrap_or_default()) } else { "stash-download.zip".into() };
    app.audit(&p.name, "file.download", &paths.join(", "), &p.ip, "zip");
    Ok(zip_response(items, fname))
}

// ───────────────────────── resumable uploads (tus-style) ─────────────────────────

pub const CHUNK_SIZE: u64 = 8 * 1024 * 1024;

#[derive(Deserialize)]
pub struct NewUpload { pub path: String, pub size: u64, pub overwrite: Option<bool> }

pub async fn upload_create(State(app): State<App>, Auth(p): Auth, Json(b): Json<NewUpload>) -> R<Json<Value>> {
    let (root, rel) = split_vpath_req(&app, &b.path)?;
    if rel == "/" { return Err(ApiError::bad("invalid path")); }
    valid_name(rel_name(&rel))?;
    for c in rel.split('/').filter(|c| !c.is_empty()) { valid_name(c)?; }
    need(&p, &root, &rel, Level::Write)?;
    let id = rand_token(12);
    let part = app.config_dir.join("uploads");
    tokio::fs::create_dir_all(&part).await?;
    tokio::fs::File::create(part.join(format!("{id}.part"))).await?;
    let (id2, uid, rid, size, ow) = (id.clone(), p.user_id, root.id, b.size as i64, b.overwrite.unwrap_or(false));
    app.wr(move |c| {
        c.execute("INSERT INTO uploads(id,user_id,root_id,path,size,offset,overwrite,created_at,updated_at) VALUES(?,?,?,?,?,0,?,?,?)", params![id2, uid, rid, rel, size, ow as i64, now(), now()])?;
        Ok(())
    }).await?;
    if b.size == 0 {
        let r = finalize_upload(&app, &p, &id).await?;
        return Ok(Json(json!({"id": id, "offset": 0, "size": 0, "done": true, "path": r, "chunk_size": CHUNK_SIZE})));
    }
    Ok(Json(json!({"id": id, "offset": 0, "size": b.size, "done": false, "chunk_size": CHUNK_SIZE})))
}

struct UpRow { user_id: i64, root_id: i64, path: String, size: i64, offset: i64, overwrite: bool }
fn load_upload(c: &rusqlite::Connection, id: &str) -> rusqlite::Result<UpRow> {
    c.query_row("SELECT user_id,root_id,path,size,offset,overwrite FROM uploads WHERE id=?", [id], |r| Ok(UpRow { user_id: r.get(0)?, root_id: r.get(1)?, path: r.get(2)?, size: r.get(3)?, offset: r.get(4)?, overwrite: r.get::<_, i64>(5)? != 0 }))
}

fn own_upload(app: &App, p: &Principal, id: &str) -> R<UpRow> {
    if !id.chars().all(|c| c.is_ascii_hexdigit()) { return Err(ApiError::bad("bad id")); }
    let u = app.db.read(|c| load_upload(c, id)).map_err(|_| ApiError::not_found("upload not found"))?;
    if u.user_id != p.user_id { return Err(ApiError::forbidden("not your upload")); }
    Ok(u)
}

pub async fn upload_status(State(app): State<App>, Auth(p): Auth, AxPath(id): AxPath<String>) -> R<Json<Value>> {
    let u = own_upload(&app, &p, &id)?;
    Ok(Json(json!({"id": id, "offset": u.offset, "size": u.size, "done": false})))
}

pub async fn upload_cancel(State(app): State<App>, Auth(p): Auth, AxPath(id): AxPath<String>) -> R<Json<Value>> {
    own_upload(&app, &p, &id)?;
    let _ = tokio::fs::remove_file(app.config_dir.join("uploads").join(format!("{id}.part"))).await;
    let id2 = id.clone();
    app.wr(move |c| { c.execute("DELETE FROM uploads WHERE id=?", [id2])?; Ok(()) }).await?;
    Ok(Json(json!({"ok": true})))
}

pub async fn upload_patch(State(app): State<App>, Auth(p): Auth, AxPath(id): AxPath<String>, headers: HeaderMap, body: Body) -> R<Response> {
    let u = own_upload(&app, &p, &id)?;
    let off: i64 = headers.get("upload-offset").and_then(|v| v.to_str().ok()).and_then(|s| s.parse().ok()).ok_or_else(|| ApiError::bad("Upload-Offset header required"))?;
    if off != u.offset {
        return Ok((StatusCode::CONFLICT, Json(json!({"error": "offset_mismatch", "message": "offset mismatch", "offset": u.offset}))).into_response());
    }
    let part = app.config_dir.join("uploads").join(format!("{id}.part"));
    let mut f = tokio::fs::OpenOptions::new().write(true).open(&part).await?;
    f.seek(SeekFrom::Start(off as u64)).await?;
    let mut stream = body.into_data_stream();
    let mut written = 0i64;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| ApiError::bad(format!("interrupted: {e}")))?;
        if off + written + chunk.len() as i64 > u.size { return Err(ApiError::bad("too much data")); }
        f.write_all(&chunk).await?;
        written += chunk.len() as i64;
    }
    f.flush().await?;
    drop(f);
    let new_off = off + written;
    let id2 = id.clone();
    app.wr(move |c| { c.execute("UPDATE uploads SET offset=?, updated_at=? WHERE id=?", params![new_off, now(), id2])?; Ok(()) }).await?;
    if new_off == u.size {
        let path = finalize_upload(&app, &p, &id).await?;
        return Ok(Json(json!({"id": id, "offset": new_off, "size": u.size, "done": true, "path": path})).into_response());
    }
    Ok(Json(json!({"id": id, "offset": new_off, "size": u.size, "done": false})).into_response())
}

async fn finalize_upload(app: &App, p: &Principal, id: &str) -> R<String> {
    let u = own_upload(app, p, id)?;
    let root = app.root_by_id(u.root_id).ok_or_else(|| ApiError::not_found("drive gone"))?;
    need(p, &root, &u.path, Level::Write)?;
    let part = app.config_dir.join("uploads").join(format!("{id}.part"));
    let (a2, id2, name_ip, uname) = (app.clone(), id.to_string(), p.ip.clone(), p.name.clone());
    let out = blocking(move || {
        let app = a2;
        let parent_rel = rel_parent(&u.path);
        let created_from = ensure_dirs(&root, &parent_rel)?;
        let pdir = real_path(&root, &parent_rel, true)?;
        let name = rel_name(&u.path).to_string();
        let final_name = if u.overwrite { name.clone() } else { unique_name(&pdir, &name, "") };
        let dst = pdir.join(&final_name);
        if dst.is_dir() { return Err(ApiError::conflict("a folder with that name exists")); }
        if std::fs::rename(&part, &dst).is_err() {
            let tmp = pdir.join(format!(".stash-tmp-{}", rand_token(6)));
            std::fs::copy(&part, &tmp)?;
            std::fs::rename(&tmp, &dst)?;
            let _ = std::fs::remove_file(&part);
        }
        let final_rel = rel_join(&parent_rel, &final_name);
        reconcile_dirs(&app, &root, &[created_from.unwrap_or(parent_rel)]);
        app.audit(&uname, "file.upload", &vpath(&root, &final_rel), &name_ip, &format!("{} bytes", u.size));
        let _ = app.db.write(|c| -> rusqlite::Result<()> { c.execute("DELETE FROM uploads WHERE id=?", [&id2])?; Ok(()) });
        Ok(vpath(&root, &final_rel))
    }).await?;
    Ok(out)
}

pub fn cleanup_stale_uploads(app: &App) {
    let cutoff = now() - 86400;
    let ids: Vec<String> = app.db.read(|c| -> rusqlite::Result<Vec<String>> {
        c.prepare("SELECT id FROM uploads WHERE updated_at<?")?.query_map([cutoff], |r| r.get(0))?.collect()
    }).unwrap_or_default();
    for id in ids {
        let _ = std::fs::remove_file(app.config_dir.join("uploads").join(format!("{id}.part")));
        let i2 = id.clone();
        let _ = app.db.write(|c| -> rusqlite::Result<()> { c.execute("DELETE FROM uploads WHERE id=?", [i2])?; Ok(()) });
    }
}

// ───────────────────────── .stash-noai toggle helper (used by admin tools) ─────────────────────────
#[allow(dead_code)]
pub fn apply_noai(app: &App, root: &RootInfo, rel: &str, on: bool) { set_noai(app, root, rel, on) }

// referenced to keep header constant imports honest
#[allow(dead_code)]
fn _unused(_: HeaderValue) {}

#[cfg(test)]
mod move_tests {
    use super::*;

    /// A cross-drive move deletes only what it copied: ignored names and links leaving the drive must survive.
    #[test]
    fn cross_drive_move_keeps_what_it_did_not_copy() {
        let base = std::env::temp_dir().join(format!("stash-move-test-{}", rand_token(6)));
        let (src, dst) = (base.join("a/Photos"), base.join("b/Photos"));
        std::fs::create_dir_all(src.join("sub")).unwrap();
        std::fs::create_dir_all(src.join("#recycle")).unwrap();
        std::fs::write(src.join("one.txt"), "1").unwrap();
        std::fs::write(src.join("sub/two.txt"), "2").unwrap();
        std::fs::write(src.join("#recycle/old.txt"), "old").unwrap();
        std::fs::write(src.join(".DS_Store"), "junk").unwrap();
        std::fs::write(base.join("outside.txt"), "out").unwrap();
        std::os::unix::fs::symlink(base.join("outside.txt"), src.join("escape")).unwrap();
        std::fs::create_dir_all(base.join("b")).unwrap();
        let root = std::fs::canonicalize(base.join("a")).unwrap();
        let src = root.join("Photos");
        let dst = std::fs::canonicalize(base.join("b")).unwrap().join("Photos");

        let mut copied = Copied::default();
        copy_recursive(&src, &dst, &root, None, &mut copied, true).unwrap();
        for f in &copied.files { std::fs::remove_file(f).unwrap(); }
        for d in copied.dirs.iter().rev() { let _ = std::fs::remove_dir(d); }

        assert!(dst.join("one.txt").exists() && dst.join("sub/two.txt").exists(), "copied");
        assert!(!src.join("one.txt").exists() && !src.join("sub").exists(), "what was copied is gone from the source");
        assert!(src.join("#recycle/old.txt").exists() && src.join(".DS_Store").exists(), "ignored names are not destroyed");
        assert!(std::fs::symlink_metadata(src.join("escape")).is_ok() && base.join("outside.txt").exists(), "out-of-drive link untouched");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// A gate (a `none` grant) keeps a subtree out of a copy, and a cross-drive move then leaves it in place.
    #[test]
    fn gate_keeps_denied_subtree_out_of_copy_and_out_of_the_delete() {
        let base = std::env::temp_dir().join(format!("stash-gate-test-{}", rand_token(6)));
        std::fs::create_dir_all(base.join("a/Shared/Open")).unwrap();
        std::fs::create_dir_all(base.join("a/Shared/Secret")).unwrap();
        std::fs::write(base.join("a/Shared/Open/x.txt"), "x").unwrap();
        std::fs::write(base.join("a/Shared/Secret/s.txt"), "s").unwrap();
        let root = std::fs::canonicalize(base.join("a")).unwrap();
        let gate: Gate = std::sync::Arc::new(|p: &Path| !p.to_string_lossy().contains("Secret"));
        let mut copied = Copied::default();
        copy_recursive(&root.join("Shared"), &base.join("Shared-copy"), &root, Some(&gate), &mut copied, true).unwrap();
        for f in &copied.files { std::fs::remove_file(f).unwrap(); }
        for d in copied.dirs.iter().rev() { let _ = std::fs::remove_dir(d); }
        assert!(base.join("Shared-copy/Open/x.txt").exists() && !base.join("Shared-copy/Secret").exists());
        assert!(root.join("Shared/Secret/s.txt").exists(), "the denied subtree is not deleted from the source");
        let _ = std::fs::remove_dir_all(&base);
    }
}
