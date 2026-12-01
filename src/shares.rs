//! Share links: per file/folder, view or upload-only ("dropbox"), optional password / expiry / download limit.

use crate::app::*;
use crate::auth::{hash_password, verify_password, ClientIp};
use crate::db::now;
use crate::fs_api::{blocking, need, read_gate, serve_file, thumb_for, unique_name, zip_response, Gate, PathQ};
use axum::body::Body;
use axum::extract::{Path as AxPath, Query, State};
use axum::http::{header, HeaderMap};
use axum::response::{IntoResponse, Response};
use axum::Json;
use futures_util::StreamExt;
use hmac::{Hmac, Mac};
use rusqlite::params;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::Sha256;
use std::path::PathBuf;
use tokio::io::AsyncWriteExt;

// ───────────── authenticated management ─────────────

#[derive(Deserialize)]
pub struct ShareListQ { pub path: Option<String>, #[serde(default, deserialize_with = "crate::fs_api::flex_bool")] pub all: Option<bool> }

fn share_json(app: &App, r: &rusqlite::Row) -> rusqlite::Result<Value> {
    let (root_name, path): (String, String) = (r.get(1)?, r.get(2)?);
    let vp = if path == "/" { format!("/{root_name}") } else { format!("/{root_name}{path}") };
    let token: String = r.get(3)?;
    let _ = app;
    Ok(json!({
        "id": r.get::<_, i64>(0)?, "path": vp, "name": if path == "/" { root_name.clone() } else { rel_name(&path).to_string() },
        "token": token, "url_path": format!("/s/{token}"), "mode": r.get::<_, String>(4)?,
        "has_password": r.get::<_, Option<String>>(5)?.is_some(), "expires_at": r.get::<_, Option<i64>>(6)?,
        "max_downloads": r.get::<_, Option<i64>>(7)?, "downloads": r.get::<_, i64>(8)?, "views": r.get::<_, i64>(9)?,
        "last_viewed_at": r.get::<_, Option<i64>>(10)?, "created_at": r.get::<_, i64>(11)?, "created_by": r.get::<_, String>(12)?,
        "created_by_id": r.get::<_, i64>(13)?,
    }))
}
const SHARE_COLS: &str = "s.id,s.root_name,s.path,s.token,s.mode,s.pw_hash,s.expires_at,s.max_downloads,s.downloads,s.views,s.last_viewed_at,s.created_at,COALESCE(u.name,'(deleted user)'),s.created_by";

pub async fn list(State(app): State<App>, Auth(p): Auth, Query(q): Query<ShareListQ>) -> R<Json<Value>> {
    let want = match &q.path {
        Some(vp) => { let (r, rel) = split_vpath_req(&app, vp)?; need(&p, &r, &rel, Level::Read)?; Some((r.name, rel)) }
        None => None,
    };
    let all = q.all.unwrap_or(false) && p.is_admin();
    let (uid, a2, p2) = (p.user_id, app.clone(), p.clone());
    app.rd(move |c| {
        let mut st = c.prepare(&format!("SELECT {SHARE_COLS} FROM shares s LEFT JOIN users u ON u.id=s.created_by ORDER BY s.created_at DESC"))?;
        let rows = st.query_map([], |r| share_json(&a2, r))?;
        let mut items = vec![];
        for v in rows.flatten() {
            let mine = v["created_by_id"].as_i64() == Some(uid);
            // A link's token is its only credential, so a per-path query still lists only your own links
            // (an admin sees everyone's). Having read access to a folder does not entitle you to others' links.
            let path_ok = want.as_ref().map_or(true, |(rn, rel)| {
                let vp = v["path"].as_str().unwrap_or("");
                vp == format!("/{rn}{}", if rel == "/" { "".to_string() } else { rel.clone() })
            });
            let visible = if want.is_some() { path_ok && (mine || p2.is_admin()) } else { mine || all };
            if !visible { continue; }
            items.push(v);
        }
        Ok(Json(json!({"items": items})))
    }).await
}

#[derive(Deserialize)]
pub struct NewShare {
    pub path: String,
    pub mode: Option<String>,
    pub password: Option<String>,
    pub expires_at: Option<i64>,
    pub expires_in_days: Option<i64>,
    pub max_downloads: Option<i64>,
}

pub async fn create(State(app): State<App>, SessionOrToken(p): SessionOrToken, Json(b): Json<NewShare>) -> R<Json<Value>> {
    create_share(&app, &p, b).await.map(Json)
}

pub async fn create_share(app: &App, p: &Principal, b: NewShare) -> R<Value> {
    let (root, rel) = split_vpath_req(app, &b.path)?;
    if let Some(t) = &p.token { if !t.write { return Err(ApiError::forbidden("token lacks write scope")); } }
    let mode = match b.mode.as_deref() { Some("upload") => "upload", _ => "view" };
    need(p, &root, &rel, if mode == "upload" { Level::Write } else { Level::Read })?;
    let real = real_path(&root, &rel, true)?;
    if mode == "upload" && !real.is_dir() { return Err(ApiError::bad("upload-only links must point to a folder")); }
    let pw_hash = match b.password.as_deref().filter(|s| !s.is_empty()) {
        Some(pw) => { let pw = pw.to_string(); Some(blocking(move || hash_password(&pw)).await?) }
        None => None,
    };
    let expires = b.expires_at.or(b.expires_in_days.filter(|d| *d > 0).map(|d| now() + d * 86400));
    let token = rand_base62(22);
    let (rid, rn, relc, tok2, uid) = (root.id, root.name.clone(), rel.clone(), token.clone(), p.user_id);
    let md = b.max_downloads.filter(|m| *m > 0);
    app.wr(move |c| {
        c.execute("INSERT INTO shares(root_id,root_name,path,token,mode,pw_hash,expires_at,max_downloads,created_by,created_at) VALUES(?,?,?,?,?,?,?,?,?,?)",
            params![rid, rn, relc, tok2, mode, pw_hash, expires, md, uid, now()])?;
        Ok(())
    }).await?;
    app.audit(&p.name, "share.create", &b.path, &p.ip, mode);
    let mut ev = Event::file("share.created", &root.name, &vpath(&root, &rel), real.is_dir(), 0);
    ev.data = json!({"mode": mode, "token_prefix": &token[..6], "expires_at": expires});
    app.emit(ev);
    Ok(json!({"token": token, "url_path": format!("/s/{token}"), "mode": mode, "expires_at": expires}))
}

#[derive(Deserialize)]
pub struct SharePatch {
    pub mode: Option<String>,
    pub password: Option<String>,
    #[serde(default, deserialize_with = "double_opt")]
    pub expires_at: Option<Option<i64>>,
    #[serde(default, deserialize_with = "double_opt")]
    pub max_downloads: Option<Option<i64>>,
}
fn double_opt<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<i64>>, D::Error> {
    Ok(Some(Option::<i64>::deserialize(d)?))
}

pub async fn patch(State(app): State<App>, SessionAuth(p, _): SessionAuth, AxPath(id): AxPath<i64>, Json(b): Json<SharePatch>) -> R<Json<Value>> {
    let (uid, admin) = (p.user_id, p.is_admin());
    let (owner, root_name, spath): (i64, String, String) = app.rd(move |c| {
        Ok(c.query_row("SELECT created_by,root_name,path FROM shares WHERE id=?", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map_err(|_| ApiError::not_found("share not found"))?)
    }).await?;
    if owner != uid && !admin { return Err(ApiError::forbidden("not your share")); }
    let root = app.root_by_name(&root_name).ok_or_else(|| ApiError::not_found("the shared drive no longer exists"))?;
    let mode = b.mode.clone().filter(|m| m == "view" || m == "upload");
    // Editing a link needs the same access that creating it did: switching to an upload dropbox needs write access
    // to a folder, exactly as in `create_share`. Otherwise a read-only user could open their folder to anonymous uploads.
    need(&p, &root, &spath, if mode.as_deref() == Some("upload") { Level::Write } else { Level::Read })?;
    if mode.as_deref() == Some("upload") && !real_path(&root, &spath, true)?.is_dir() {
        return Err(ApiError::bad("upload-only links must point to a folder"));
    }
    let pw = match b.password.as_deref() {
        Some("") => Some(None),
        Some(pw) => { let pw = pw.to_string(); Some(Some(blocking(move || hash_password(&pw)).await?)) }
        None => None,
    };
    app.wr(move |c| {
        if let Some(m) = mode { c.execute("UPDATE shares SET mode=? WHERE id=?", params![m, id])?; }
        if let Some(pw) = pw { c.execute("UPDATE shares SET pw_hash=? WHERE id=?", params![pw, id])?; }
        if let Some(e) = b.expires_at { c.execute("UPDATE shares SET expires_at=? WHERE id=?", params![e, id])?; }
        if let Some(m) = b.max_downloads { c.execute("UPDATE shares SET max_downloads=?, downloads=0 WHERE id=?", params![m, id])?; }
        Ok(())
    }).await?;
    Ok(Json(json!({"ok": true})))
}

pub async fn revoke(State(app): State<App>, SessionOrToken(p): SessionOrToken, AxPath(id): AxPath<i64>) -> R<Json<Value>> {
    if let Some(t) = &p.token { if !t.write { return Err(ApiError::forbidden("token lacks write scope")); } }
    let (uid, admin) = (p.user_id, p.is_admin());
    let n = app.wr(move |c| Ok(c.execute("DELETE FROM shares WHERE id=?1 AND (?2 OR created_by=?3)", params![id, admin, uid])?)).await?;
    if n == 0 { return Err(ApiError::not_found("share not found")); }
    app.audit(&p.name, "share.revoke", &id.to_string(), &p.ip, "");
    Ok(Json(json!({"ok": true})))
}

/// Auth that accepts session cookie *or* bearer token (token + csrf rules handled in `authenticate`).
pub struct SessionOrToken(pub Principal);
#[axum::async_trait]
impl axum::extract::FromRequestParts<App> for SessionOrToken {
    type Rejection = ApiError;
    async fn from_request_parts(parts: &mut axum::http::request::Parts, app: &App) -> Result<Self, ApiError> {
        authenticate(parts, app).await.map(|(p, _)| SessionOrToken(p))
    }
}

// ───────────── public access ─────────────

struct Share { id: i64, owner: Principal, root: RootInfo, rel: String, mode: String, pw_hash: Option<String>, expires_at: Option<i64>, max_downloads: Option<i64>, downloads: i64, token: String }

async fn load_share(app: &App, token: &str) -> R<Share> {
    if token.len() > 64 || !token.chars().all(|c| c.is_ascii_alphanumeric()) { return Err(ApiError::not_found("link not found")); }
    let t = token.to_string();
    let row = app.rd(move |c| {
        let r = c.query_row("SELECT id,root_name,path,mode,pw_hash,expires_at,max_downloads,downloads,created_by FROM shares WHERE token=?", [&t], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, Option<String>>(4)?, r.get::<_, Option<i64>>(5)?, r.get::<_, Option<i64>>(6)?, r.get::<_, i64>(7)?, r.get::<_, i64>(8)?)))
            .map_err(|_| ApiError::not_found("link not found"))?;
        // A link carries its creator's access, never more: look them up so folders they may not read stay out of it.
        let u: Option<(String, String, i64)> = c.query_row("SELECT name,role,disabled FROM users WHERE id=?", [r.8], |x| Ok((x.get(0)?, x.get(1)?, x.get(2)?))).ok();
        let owner = match u {
            Some((name, role, 0)) => Some(Principal { user_id: r.8, name, role: Role::parse(&role), grants: std::sync::Arc::new(load_grants(c, r.8)?), token: None, ip: String::new() }),
            _ => None,
        };
        Ok((r, owner))
    }).await?;
    let (row, owner) = row;
    let owner = owner.ok_or_else(|| ApiError::not_found("link not found"))?; // creator deleted or disabled: the link is dead
    let root = app.root_by_name(&row.1).ok_or_else(|| ApiError::not_found("link not found"))?;
    if row.5.map_or(false, |e| e < now()) { return Err(ApiError::gone("this link has expired")); }
    // ...and the creator must still have the access the link was made with
    if owner.level(&root, &row.2) < if row.3 == "upload" { Level::Write } else { Level::Read } { return Err(ApiError::not_found("link not found")); }
    Ok(Share { id: row.0, owner, root, rel: row.2, mode: row.3, pw_hash: row.4, expires_at: row.5, max_downloads: row.6, downloads: row.7, token: token.to_string() })
}

fn sign(app: &App, token: &str, exp: i64) -> String {
    let mut m = <Hmac<Sha256> as Mac>::new_from_slice(&app.secret).expect("key");
    m.update(format!("share|{token}|{exp}").as_bytes());
    hex::encode(m.finalize().into_bytes())
}

fn authed(app: &App, s: &Share, headers: &HeaderMap) -> bool {
    if s.pw_hash.is_none() { return true; }
    let name = format!("stash_share_{}", s.token);
    let Some(c) = headers.get(header::COOKIE).and_then(|v| v.to_str().ok()) else { return false };
    for kv in c.split(';') {
        if let Some((k, v)) = kv.trim().split_once('=') {
            if k == name {
                if let Some((exp, sig)) = v.split_once('.') {
                    if let Ok(e) = exp.parse::<i64>() { return e > now() && sign(app, &s.token, e) == sig; }
                }
            }
        }
    }
    false
}

fn require_auth(app: &App, s: &Share, headers: &HeaderMap) -> R<()> {
    if authed(app, s, headers) { Ok(()) } else { Err(ApiError::unauthorized("password required")) }
}

fn share_real(s: &Share) -> R<PathBuf> { real_path(&s.root, &s.rel, true) }

/// Filter that keeps anything the link's creator may not read (for example a subfolder with a `none` grant) out of it.
fn creator_gate(s: &Share) -> Gate { read_gate(s.owner.clone(), s.root.clone()) }

/// A link with a download limit stops serving everything, previews and listings included, once it is used up.
fn check_limit(s: &Share) -> R<()> {
    if s.max_downloads.map_or(false, |m| s.downloads >= m) { return Err(ApiError::gone("the download limit for this link has been reached")); }
    Ok(())
}

/// Resolve `sub` (relative inside the shared folder) to a real path inside the share.
fn sub_real(s: &Share, sub: &str) -> R<PathBuf> {
    let base = share_real(s)?;
    if !base.is_dir() { return Ok(base); }
    let comps = normalize_vpath(sub)?;
    let mut p = base.clone();
    for c in &comps {
        if c.starts_with(".stash-trash") || c.starts_with(".stash-tmp") { return Err(ApiError::forbidden("reserved name")); }
        p.push(c);
    }
    let cp = std::fs::canonicalize(&p)?;
    if !cp.starts_with(&base) || !cp.starts_with(&s.root.path) { return Err(ApiError::forbidden("path escapes share")); }
    if !creator_gate(s)(&cp) { return Err(ApiError::not_found("not found")); }
    Ok(cp)
}

pub async fn info(State(app): State<App>, ip: ClientIp, AxPath(token): AxPath<String>, headers: HeaderMap) -> R<Json<Value>> {
    app.rate_limit(&format!("share-info:{}", ip.0), 120, 60)?;
    let s = load_share(&app, &token).await?;
    let ok = authed(&app, &s, &headers);
    if !ok {
        return Ok(Json(json!({"requires_password": true, "authed": false, "mode": s.mode})));
    }
    let real = share_real(&s).map_err(|_| ApiError::not_found("the shared item is no longer available"))?;
    let meta = std::fs::metadata(&real).map_err(|_| ApiError::not_found("the shared item is no longer available"))?;
    let sid = s.id;
    app.wr(move |c| { c.execute("UPDATE shares SET views=views+1, last_viewed_at=? WHERE id=?", params![now(), sid])?; Ok(()) }).await?;
    app.audit("(public)", "share.access", &vpath(&s.root, &s.rel), &ip.0, &s.mode);
    let mut ev = Event::file("share.accessed", &s.root.name, &vpath(&s.root, &s.rel), meta.is_dir(), 0);
    ev.data = json!({"mode": s.mode, "ip": ip.0});
    app.emit(ev);
    let name = if s.rel == "/" { s.root.name.clone() } else { rel_name(&s.rel).to_string() };
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_lowercase());
    Ok(Json(json!({
        "requires_password": s.pw_hash.is_some(), "authed": true, "name": name, "is_dir": meta.is_dir(), "size": meta.len(),
        "mode": s.mode, "expires_at": s.expires_at, "ext": ext, "mime": if meta.is_dir() { None } else { Some(crate::fs_api::mime_for(&name)) },
        "downloads_left": s.max_downloads.map(|m| (m - s.downloads).max(0)),
    })))
}

#[derive(Deserialize)]
pub struct PwBody { pub password: String }

pub async fn auth(State(app): State<App>, ip: ClientIp, AxPath(token): AxPath<String>, Json(b): Json<PwBody>) -> R<Response> {
    app.rate_limit(&format!("share-auth:{}:{}", ip.0, token), 8, 300)?;
    let s = load_share(&app, &token).await?;
    let Some(h) = s.pw_hash.clone() else { return Ok(Json(json!({"ok": true})).into_response()) };
    let pw = b.password.clone();
    let ok = blocking(move || Ok(verify_password(&pw, &h))).await?;
    if !ok { app.audit("(public)", "share.auth_failed", &vpath(&s.root, &s.rel), &ip.0, ""); return Err(ApiError::unauthorized("incorrect password")); }
    let exp = now() + 8 * 3600;
    let sig = sign(&app, &s.token, exp);
    let mut resp = Json(json!({"ok": true})).into_response();
    resp.headers_mut().insert(header::SET_COOKIE, format!("stash_share_{}={exp}.{sig}; HttpOnly; SameSite=Strict; Path=/; Max-Age=28800{}", s.token, app.secure_cookie_attr()).parse().unwrap());
    Ok(resp)
}

#[derive(Deserialize)]
pub struct SubQ { pub path: Option<String>, #[serde(default, deserialize_with = "crate::fs_api::flex_bool")] pub download: Option<bool>, pub w: Option<u32>, pub name: Option<String> }

pub async fn list_dir(State(app): State<App>, AxPath(token): AxPath<String>, headers: HeaderMap, Query(q): Query<SubQ>) -> R<Json<Value>> {
    let s = load_share(&app, &token).await?;
    require_auth(&app, &s, &headers)?;
    if s.mode != "view" { return Err(ApiError::forbidden("this link is upload-only")); }
    check_limit(&s)?;
    let sub = q.path.clone().unwrap_or_else(|| "/".into());
    blocking(move || {
        let gate = creator_gate(&s);
        let dir = sub_real(&s, &sub)?;
        if !dir.is_dir() { return Err(ApiError::bad("not a folder")); }
        let mut items = vec![];
        for e in std::fs::read_dir(&dir)?.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if crate::scan::default_ignored(&n) { continue; }
            let Ok(real) = std::fs::canonicalize(e.path()) else { continue };
            if !real.starts_with(&s.root.path) || !gate(&real) { continue; }
            let Ok(m) = std::fs::metadata(&real) else { continue };
            let mtime = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
            let comps = normalize_vpath(&sub)?;
            let rel = if comps.is_empty() { format!("/{n}") } else { format!("/{}/{n}", comps.join("/")) };
            items.push(json!({"name": n, "path": rel, "is_dir": m.is_dir(), "size": if m.is_dir() { 0 } else { m.len() }, "mtime": mtime,
                "ext": n.rsplit_once('.').map(|(_, e)| e.to_lowercase()), "mime": if m.is_dir() { None } else { Some(crate::fs_api::mime_for(&n)) }}));
        }
        items.sort_by(|a, b| {
            let (da, db) = (a["is_dir"].as_bool().unwrap_or(false), b["is_dir"].as_bool().unwrap_or(false));
            db.cmp(&da).then_with(|| a["name"].as_str().unwrap_or("").to_lowercase().cmp(&b["name"].as_str().unwrap_or("").to_lowercase()))
        });
        Ok(Json(json!({"items": items})))
    }).await
}

async fn bump_download(app: &App, s: &Share) -> R<()> {
    let sid = s.id;
    let max = s.max_downloads;
    let ok = app.wr(move |c| {
        let n = c.execute("UPDATE shares SET downloads=downloads+1 WHERE id=?1 AND (?2 IS NULL OR downloads<?2)", params![sid, max])?;
        Ok(n > 0)
    }).await?;
    if !ok { return Err(ApiError::gone("the download limit for this link has been reached")); }
    Ok(())
}

pub async fn content(State(app): State<App>, ip: ClientIp, AxPath(token): AxPath<String>, headers: HeaderMap, Query(q): Query<SubQ>) -> R<Response> {
    app.rate_limit(&format!("share-dl:{}", ip.0), 600, 60)?;
    let s = load_share(&app, &token).await?;
    require_auth(&app, &s, &headers)?;
    if s.mode != "view" { return Err(ApiError::forbidden("this link is upload-only")); }
    let real = sub_real(&s, q.path.as_deref().unwrap_or("/"))?;
    let download = q.download.unwrap_or(false);
    let start0 = headers.get(header::RANGE).and_then(|v| v.to_str().ok()).map_or(true, |r| r.starts_with("bytes=0-"));
    // With a limit, every request that serves the file counts, whatever `download` or `Range` the client sends
    // (those are the client's to choose). Without one, `downloads` is just a statistic of explicit downloads.
    if s.max_downloads.is_some() || (download && start0) { bump_download(&app, &s).await?; }
    let name = real.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "file".into());
    let (resp, _) = serve_file(real, &name, &headers, download).await?;
    Ok(resp)
}

pub async fn zip(State(app): State<App>, ip: ClientIp, AxPath(token): AxPath<String>, headers: HeaderMap, Query(q): Query<SubQ>) -> R<Response> {
    app.rate_limit(&format!("share-dl:{}", ip.0), 600, 60)?;
    let s = load_share(&app, &token).await?;
    require_auth(&app, &s, &headers)?;
    if s.mode != "view" { return Err(ApiError::forbidden("this link is upload-only")); }
    let real = sub_real(&s, q.path.as_deref().unwrap_or("/"))?;
    bump_download(&app, &s).await?;
    let name = real.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| s.root.name.clone());
    app.audit("(public)", "share.download", &vpath(&s.root, &s.rel), &ip.0, "zip");
    let gate = creator_gate(&s);
    Ok(zip_response(vec![(real, name.clone(), s.root.path.clone(), Some(gate))], format!("{name}.zip")))
}

pub async fn thumb(State(app): State<App>, AxPath(token): AxPath<String>, headers: HeaderMap, Query(q): Query<SubQ>) -> R<Response> {
    let s = load_share(&app, &token).await?;
    require_auth(&app, &s, &headers)?;
    if s.mode != "view" { return Err(ApiError::forbidden("this link is upload-only")); }
    check_limit(&s)?;
    let real = sub_real(&s, q.path.as_deref().unwrap_or("/"))?;
    thumb_for(&app, real, q.w.unwrap_or(256).clamp(32, 1024)).await
}

pub async fn upload(State(app): State<App>, ip: ClientIp, AxPath(token): AxPath<String>, headers: HeaderMap, Query(q): Query<SubQ>, body: Body) -> R<Json<Value>> {
    app.rate_limit(&format!("share-up:{}", ip.0), 120, 60)?;
    let s = load_share(&app, &token).await?;
    require_auth(&app, &s, &headers)?;
    if s.mode != "upload" { return Err(ApiError::forbidden("this link does not accept uploads")); }
    let name = q.name.clone().ok_or_else(|| ApiError::bad("name required"))?;
    valid_name(&name)?;
    let dir = share_real(&s)?;
    if !dir.is_dir() { return Err(ApiError::bad("shared item is not a folder")); }
    let final_name = unique_name(&dir, &name, "");
    let tmp = dir.join(format!(".stash-tmp-{}", rand_token(6)));
    let mut f = tokio::fs::File::create(&tmp).await?;
    let mut stream = body.into_data_stream();
    let mut total = 0u64;
    let res: R<()> = async {
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| ApiError::bad(format!("interrupted: {e}")))?;
            total += chunk.len() as u64;
            f.write_all(&chunk).await?;
        }
        f.flush().await?;
        Ok(())
    }.await;
    drop(f);
    if let Err(e) = res { let _ = tokio::fs::remove_file(&tmp).await; return Err(e); }
    tokio::fs::rename(&tmp, dir.join(&final_name)).await?;
    let (a2, r2, rel2) = (app.clone(), s.root.clone(), s.rel.clone());
    blocking(move || { crate::scan::reconcile_dirs(&a2, &r2, &[rel2]); Ok(()) }).await?;
    app.audit("(public)", "share.upload", &vpath(&s.root, &s.rel), &ip.0, &format!("{final_name} ({total} bytes)"));
    Ok(Json(json!({"ok": true, "name": final_name, "size": total})))
}

#[allow(dead_code)]
fn _t(_: PathQ) {}
