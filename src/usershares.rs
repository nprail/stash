//! Sharing with other people on the same server: pick a file or folder, pick a person, pick read or write.
//! A share is a path-based grant like the ones admins assign (so search, listings, downloads, MCP and every other
//! check respect it automatically), with two extra rules: you can only share what you have yourself, and a share
//! stops working the moment the sharer loses that access or is disabled.

use crate::app::*;
use crate::db::now;
use crate::fs_api::need;
use crate::shares::SessionOrToken;
use axum::extract::{Path as AxPath, State};
use axum::Json;
use rusqlite::params;
use serde::Deserialize;
use serde_json::{json, Value};

/// Everyone active, so a person can be picked by name. Only names and ids: this is a shared server.
pub async fn directory(State(app): State<App>, Auth(p): Auth) -> R<Json<Value>> {
    let me = p.user_id;
    app.rd(move |c| {
        let users: Vec<Value> = c.prepare("SELECT id,name FROM users WHERE disabled=0 AND id<>? ORDER BY name COLLATE NOCASE")?
            .query_map([me], |r| Ok(json!({"id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)?})))?.flatten().collect();
        Ok(Json(json!({"users": users})))
    }).await
}

struct Row { id: i64, owner_id: i64, owner: String, grantee_id: i64, grantee: String, root: String, path: String, level: String, at: i64, is_dir: Option<i64>, size: Option<i64>, mtime: Option<i64>, mime: Option<String>, ext: Option<String> }

fn item(app: &App, r: &Row, effective: Level) -> Value {
    let root = app.root_by_name(&r.root);
    let vp = root.as_ref().map(|ro| vpath(ro, &r.path)).unwrap_or_else(|| format!("/{}{}", r.root, r.path));
    let name = if r.path == "/" { r.root.clone() } else { r.path.rsplit('/').next().unwrap_or("").to_string() };
    json!({
        "id": r.id, "path": vp, "name": name, "is_dir": r.is_dir.unwrap_or(1) != 0, "size": r.size.unwrap_or(0), "mtime": r.mtime.unwrap_or(0),
        "mime": r.mime, "ext": r.ext, "level": r.level, "effective": effective.as_str(), "created_at": r.at,
        "owner": {"id": r.owner_id, "name": r.owner}, "user": {"id": r.grantee_id, "name": r.grantee},
    })
}

const SELECT: &str = "SELECT s.id,s.owner_id,o.name,s.grantee_id,g.name,s.root_name,s.path,s.level,s.created_at,f.is_dir,f.size,f.mtime,f.mime,f.ext \
    FROM user_shares s JOIN users o ON o.id=s.owner_id JOIN users g ON g.id=s.grantee_id \
    LEFT JOIN roots r ON r.name=s.root_name LEFT JOIN files f ON f.root_id=r.id AND f.path=s.path";

fn rows(c: &rusqlite::Connection, filter: &str, arg: i64) -> rusqlite::Result<Vec<Row>> {
    let mut st = c.prepare(&format!("{SELECT} WHERE {filter} ORDER BY s.created_at DESC"))?;
    let v = st.query_map([arg], |r| Ok(Row { id: r.get(0)?, owner_id: r.get(1)?, owner: r.get(2)?, grantee_id: r.get(3)?, grantee: r.get(4)?, root: r.get(5)?, path: r.get(6)?, level: r.get(7)?, at: r.get(8)?, is_dir: r.get(9)?, size: r.get(10)?, mtime: r.get(11)?, mime: r.get(12)?, ext: r.get(13)? }))?.flatten().collect();
    Ok(v)
}

pub async fn list(State(app): State<App>, Auth(p): Auth) -> R<Json<Value>> {
    let uid = p.user_id;
    let a2 = app.clone();
    app.rd(move |c| {
        // with_me: only what still works (the sharer must still hold the access they gave), and only if the item still exists
        let with_me: Vec<Value> = rows(c, "s.grantee_id=?", uid)?.iter().filter(|r| r.is_dir.is_some() || r.path == "/").filter_map(|r| {
            let eff = Level::parse(&r.level).min(owner_level(c, r.owner_id, &r.root, &r.path));
            (eff > Level::None).then(|| item(&a2, r, eff))
        }).collect();
        let by_me: Vec<Value> = rows(c, "s.owner_id=?", uid)?.iter().map(|r| item(&a2, r, Level::parse(&r.level))).collect();
        Ok(Json(json!({"with_me": with_me, "by_me": by_me})))
    }).await
}

#[derive(Deserialize)]
pub struct NewUserShare { pub path: String, pub user_id: Option<i64>, pub user: Option<String>, pub level: String }

fn parse_level(s: &str) -> R<Level> {
    match s { "read" => Ok(Level::Read), "write" => Ok(Level::Write), _ => Err(ApiError::bad("level must be read or write")) }
}

pub async fn create(State(app): State<App>, SessionOrToken(p): SessionOrToken, Json(b): Json<NewUserShare>) -> R<Json<Value>> {
    if let Some(t) = &p.token { if !t.write { return Err(ApiError::forbidden("token lacks write scope")); } }
    let level = parse_level(&b.level)?;
    let (root, rel) = split_vpath_req(&app, &b.path)?;
    // what the sharer can reach right now (honours an API token's scope), and what they hold in their own right
    need(&p, &root, &rel, level)?;
    real_path(&root, &rel, true)?;
    let (uid, rn, rl) = (p.user_id, root.name.clone(), rel.clone());
    if app.rd(move |c| Ok(owner_level(c, uid, &rn, &rl))).await? < level {
        return Err(ApiError::forbidden("you can only share what you have yourself, not something that was shared with you"));
    }
    let (who, who_id) = (b.user.clone(), b.user_id);
    let target: (i64, String, String) = app.rd(move |c| {
        let r = match (who_id, who) {
            (Some(id), _) => c.query_row("SELECT id,name,role FROM users WHERE id=? AND disabled=0", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))),
            (None, Some(n)) => c.query_row("SELECT id,name,role FROM users WHERE name=? AND disabled=0", [n], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))),
            _ => return Err(ApiError::bad("say who to share with")),
        };
        r.map_err(|_| ApiError::not_found("no such user"))
    }).await?;
    if target.0 == p.user_id { return Err(ApiError::bad("that's you")); }
    if target.2 == "admin" { return Err(ApiError::bad(format!("{} is an administrator and can already see everything", target.1))); }
    let (rn, rl, lv, gid, uid) = (root.name.clone(), rel.clone(), level.as_str().to_string(), target.0, p.user_id);
    let id = app.wr(move |c| {
        c.execute("INSERT INTO user_shares(owner_id,grantee_id,root_name,path,level,created_at) VALUES(?,?,?,?,?,?)
                   ON CONFLICT(grantee_id,root_name,path) DO UPDATE SET level=excluded.level, owner_id=excluded.owner_id", params![uid, gid, rn, rl, lv, now()])?;
        Ok(c.query_row("SELECT id FROM user_shares WHERE grantee_id=? AND root_name=? AND path=?", params![gid, rn, rl], |r| r.get::<_, i64>(0))?)
    }).await?;
    app.audit(&p.name, "share.user", &b.path, &p.ip, &format!("{} -> {}", level.as_str(), target.1));
    Ok(Json(json!({"id": id, "user": {"id": target.0, "name": target.1}, "level": level.as_str()})))
}

#[derive(Deserialize)]
pub struct UserSharePatch { pub level: String }

pub async fn patch(State(app): State<App>, SessionOrToken(p): SessionOrToken, AxPath(id): AxPath<i64>, Json(b): Json<UserSharePatch>) -> R<Json<Value>> {
    if let Some(t) = &p.token { if !t.write { return Err(ApiError::forbidden("token lacks write scope")); } }
    let level = parse_level(&b.level)?;
    let (uid, admin) = (p.user_id, p.is_admin());
    let a2 = app.clone();
    app.wr(move |c| {
        let (owner, root, path): (i64, String, String) = c.query_row("SELECT owner_id,root_name,path FROM user_shares WHERE id=?", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map_err(|_| ApiError::not_found("share not found"))?;
        if owner != uid && !admin { return Err(ApiError::not_found("share not found")); }
        if level > owner_level(c, owner, &root, &path) { return Err(ApiError::forbidden("the sharer does not have that level of access themselves")); }
        let _ = &a2;
        c.execute("UPDATE user_shares SET level=? WHERE id=?", params![level.as_str(), id])?;
        Ok(())
    }).await?;
    app.audit(&p.name, "share.user.update", &id.to_string(), &p.ip, level.as_str());
    Ok(Json(json!({"ok": true})))
}

/// The owner (or an admin) stops sharing; the person it was shared with can also leave.
pub async fn remove(State(app): State<App>, SessionOrToken(p): SessionOrToken, AxPath(id): AxPath<i64>) -> R<Json<Value>> {
    if let Some(t) = &p.token { if !t.write { return Err(ApiError::forbidden("token lacks write scope")); } }
    let (uid, admin) = (p.user_id, p.is_admin());
    let n = app.wr(move |c| Ok(c.execute("DELETE FROM user_shares WHERE id=?1 AND (?2 OR owner_id=?3 OR grantee_id=?3)", params![id, admin, uid])?)).await?;
    if n == 0 { return Err(ApiError::not_found("share not found")); }
    app.audit(&p.name, "share.user.remove", &id.to_string(), &p.ip, "");
    Ok(Json(json!({"ok": true})))
}
