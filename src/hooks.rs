//! Webhooks: event fan-out → persisted deliveries → HMAC-signed POST with retries/backoff.

use crate::app::*;
use crate::db::now;
use axum::extract::{Path as AxPath, Query, State};
use axum::Json;
use hmac::{Hmac, Mac};
use rusqlite::params;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::Sha256;
use tokio::sync::mpsc;

pub static HOOKS_VER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
fn bump() { HOOKS_VER.fetch_add(1, std::sync::atomic::Ordering::Relaxed); }

const BACKOFF: [i64; 5] = [5, 30, 120, 600, 3600];

struct Hook { id: i64, events: Vec<String>, prefix: Option<String>, glob: Option<globset::GlobMatcher> }

fn load_hooks(app: &App) -> Vec<Hook> {
    app.db.read(|c| -> rusqlite::Result<Vec<Hook>> {
        let mut st = c.prepare("SELECT id,events,path_prefix,glob FROM webhooks WHERE enabled=1")?;
        let rows = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?, r.get::<_, Option<String>>(3)?)))?;
        Ok(rows.flatten().map(|(id, ev, prefix, glob)| Hook {
            id, events: serde_json::from_str(&ev).unwrap_or_default(),
            prefix: prefix.filter(|p| !p.is_empty()),
            glob: glob.filter(|g| !g.is_empty()).and_then(|g| globset::Glob::new(&g).ok()).map(|g| g.compile_matcher()),
        }).collect())
    }).unwrap_or_default()
}

fn matches(h: &Hook, ev: &Event) -> bool {
    if !h.events.is_empty() && !h.events.iter().any(|e| e == "*" || e == &ev.kind) { return false; }
    let paths: Vec<&str> = std::iter::once(ev.path.as_str()).chain(ev.old_path.as_deref()).filter(|p| !p.is_empty()).collect();
    if let Some(pf) = &h.prefix {
        if !paths.iter().any(|p| within(pf.trim_end_matches('/'), p)) { return false; }
    }
    if let Some(g) = &h.glob {
        if !paths.iter().any(|p| g.is_match(p) || g.is_match(p.trim_start_matches('/'))) { return false; }
    }
    true
}

pub fn payload(ev: &Event) -> Value {
    json!({
        "id": rand_token(8), "event": ev.kind, "at": now(), "drive": ev.root, "path": ev.path, "old_path": ev.old_path,
        "is_dir": ev.is_dir, "size": ev.size, "data": ev.data,
    })
}

pub fn spawn(app: App, mut rx: mpsc::UnboundedReceiver<Event>) {
    let a1 = app.clone();
    tokio::spawn(async move {
        let mut cache: (u64, std::sync::Arc<Vec<Hook>>) = (0, std::sync::Arc::new(vec![]));
        while let Some(first) = rx.recv().await {
            let mut batch = vec![first];
            while batch.len() < 500 { match rx.try_recv() { Ok(e) => batch.push(e), Err(_) => break } }
            let ver = HOOKS_VER.load(std::sync::atomic::Ordering::Relaxed);
            if cache.0 != ver {
                let a = a1.clone();
                let hooks = tokio::task::spawn_blocking(move || load_hooks(&a)).await.unwrap_or_default();
                cache = (ver, std::sync::Arc::new(hooks));
            }
            let hooks = cache.1.clone();
            if hooks.is_empty() { continue; }
            let a = a1.clone();
            let _ = tokio::task::spawn_blocking(move || {
                let _ = a.db.write(|c| -> rusqlite::Result<()> {
                    let tx = c.transaction()?;
                    for ev in &batch {
                        for h in hooks.iter().filter(|h| matches(h, ev)) {
                            let body = payload(ev).to_string();
                            tx.execute("INSERT INTO deliveries(webhook_id,event,payload,status,attempts,at,next_at) VALUES(?,?,?,'pending',0,?,?)", params![h.id, ev.kind, body, now(), now()])?;
                        }
                    }
                    tx.commit()?;
                    Ok(())
                });
            }).await;
        }
    });
    let a2 = app.clone();
    tokio::spawn(async move {
        let mut tick = 0u64;
        loop {
            tokio::time::sleep(std::time::Duration::from_millis(800)).await;
            tick += 1;
            if tick % 4500 == 0 {
                let _ = a2.db.write(|c| -> rusqlite::Result<()> { c.execute("DELETE FROM deliveries WHERE at<?", [now() - 14 * 86400])?; Ok(()) });
            }
            let a = a2.clone();
            let due: Vec<(i64, i64, String, String, i64, String, String)> = tokio::task::spawn_blocking(move || {
                a.db.write(|c| -> rusqlite::Result<Vec<_>> {
                    let rows: Vec<_> = {
                        let mut st = c.prepare("SELECT d.id,d.webhook_id,d.event,d.payload,d.attempts,w.url,w.secret FROM deliveries d JOIN webhooks w ON w.id=d.webhook_id WHERE d.status='pending' AND d.next_at<=? ORDER BY d.id LIMIT 20")?;
                        let r = st.query_map([now()], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)))?;
                        r.flatten().collect()
                    };
                    for r in &rows { c.execute("UPDATE deliveries SET next_at=? WHERE id=?", params![now() + 60, r.0])?; }
                    Ok(rows)
                })
            }).await.ok().and_then(|r| r.ok()).unwrap_or_default();
            for (id, _wid, event, body, attempts, url, secret) in due {
                let a = a2.clone();
                tokio::spawn(async move {
                    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(secret.as_bytes()).expect("key");
                    mac.update(body.as_bytes());
                    let sig = format!("sha256={}", hex::encode(mac.finalize().into_bytes()));
                    let res = a.http.post(&url)
                        .header("content-type", "application/json").header("user-agent", "Stash-Webhook/1")
                        .header("x-stash-event", &event).header("x-stash-delivery", id.to_string())
                        .header("x-stash-signature", sig).header("x-stash-timestamp", now().to_string())
                        .timeout(std::time::Duration::from_secs(10)).body(body).send().await;
                    let (ok, code, err) = match res {
                        Ok(r) => { let c = r.status().as_u16() as i64; (r.status().is_success(), Some(c), if r.status().is_success() { None } else { Some(format!("HTTP {c}")) }) }
                        Err(e) => (false, None, Some(e.to_string().chars().take(200).collect::<String>())),
                    };
                    let n = attempts + 1;
                    let _ = tokio::task::spawn_blocking(move || {
                        let _ = a.db.write(|c| -> rusqlite::Result<()> {
                            if ok {
                                c.execute("UPDATE deliveries SET status='delivered',attempts=?,response_code=?,last_error=NULL,at=? WHERE id=?", params![n, code, now(), id])?;
                            } else if n as usize >= BACKOFF.len() + 1 {
                                c.execute("UPDATE deliveries SET status='failed',attempts=?,response_code=?,last_error=?,at=? WHERE id=?", params![n, code, err, now(), id])?;
                            } else {
                                c.execute("UPDATE deliveries SET attempts=?,response_code=?,last_error=?,next_at=?,at=? WHERE id=?", params![n, code, err, now() + BACKOFF[(n - 1) as usize], now(), id])?;
                            }
                            Ok(())
                        });
                    }).await;
                });
            }
        }
    });
}

fn admin(p: &Principal) -> R<()> { if p.is_admin() { Ok(()) } else { Err(ApiError::forbidden("admin only")) } }

fn valid_url(u: &str) -> R<()> {
    if !(u.starts_with("http://") || u.starts_with("https://")) || u.len() > 2000 { return Err(ApiError::bad("webhook URL must start with http:// or https://")); }
    Ok(())
}

pub async fn list(State(app): State<App>, Auth(p): Auth) -> R<Json<Value>> {
    admin(&p)?;
    app.rd(|c| {
        let mut st = c.prepare("SELECT id,url,events,path_prefix,glob,enabled,created_at FROM webhooks ORDER BY id")?;
        let hooks: Vec<(i64, Value)> = st.query_map([], |r| {
            let id: i64 = r.get(0)?;
            Ok((id, json!({"id": id, "url": r.get::<_, String>(1)?, "events": serde_json::from_str::<Value>(&r.get::<_, String>(2)?).unwrap_or(json!([])),
                "path_prefix": r.get::<_, Option<String>>(3)?, "glob": r.get::<_, Option<String>>(4)?, "enabled": r.get::<_, i64>(5)? != 0, "created_at": r.get::<_, i64>(6)?})))
        })?.flatten().collect();
        let mut out = vec![];
        for (id, mut h) in hooks {
            let last: Option<(String, i64, i64, i64, Option<String>)> = c.query_row("SELECT status,at,attempts,COALESCE(response_code,0),last_error FROM deliveries WHERE webhook_id=? AND status!='pending' ORDER BY at DESC, id DESC LIMIT 1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))).ok();
            let pending: i64 = c.query_row("SELECT COUNT(*) FROM deliveries WHERE webhook_id=? AND status='pending'", [id], |r| r.get(0)).unwrap_or(0);
            let retrying: i64 = c.query_row("SELECT COUNT(*) FROM deliveries WHERE webhook_id=? AND status='pending' AND attempts>0", [id], |r| r.get(0)).unwrap_or(0);
            let failed_recent: i64 = c.query_row("SELECT COUNT(*) FROM deliveries WHERE webhook_id=? AND status='failed' AND at>?", params![id, now() - 86400], |r| r.get(0)).unwrap_or(0);
            let status = match &last { _ if retrying > 0 => "failing", None if pending > 0 => "pending", None => "none", Some((s, ..)) if s == "failed" => "failing", _ => "healthy" };
            h["status"] = json!(status);
            h["last_delivery_at"] = json!(last.as_ref().map(|l| l.1));
            h["last_error"] = json!(last.as_ref().and_then(|l| l.4.clone()));
            h["failed_24h"] = json!(failed_recent + retrying);
            h["pending"] = json!(pending);
            out.push(h);
        }
        Ok(Json(json!({"items": out})))
    }).await
}

#[derive(Deserialize)]
pub struct NewHook { pub url: String, pub events: Option<Vec<String>>, pub path_prefix: Option<String>, pub glob: Option<String> }

pub async fn create(State(app): State<App>, SessionAuth(p, _): SessionAuth, Json(b): Json<NewHook>) -> R<Json<Value>> {
    admin(&p)?;
    valid_url(&b.url)?;
    let secret = format!("whsec_{}", rand_token(20));
    let (url, ev, pf, gl, s2) = (b.url.clone(), serde_json::to_string(&b.events.unwrap_or_default()).unwrap(), b.path_prefix.clone(), b.glob.clone(), secret.clone());
    if let Some(g) = &gl { if !g.is_empty() { globset::Glob::new(g).map_err(|e| ApiError::bad(format!("invalid glob: {e}")))?; } }
    let id = app.wr(move |c| { c.execute("INSERT INTO webhooks(url,secret,events,path_prefix,glob,created_at) VALUES(?,?,?,?,?,?)", params![url, s2, ev, pf, gl, now()])?; Ok(c.last_insert_rowid()) }).await?;
    bump();
    app.audit(&p.name, "webhook.create", &b.url, &p.ip, "");
    Ok(Json(json!({"id": id, "secret": secret})))
}

#[derive(Deserialize)]
pub struct HookPatch { pub url: Option<String>, pub events: Option<Vec<String>>, pub path_prefix: Option<String>, pub glob: Option<String>, pub enabled: Option<bool> }

pub async fn patch(State(app): State<App>, SessionAuth(p, _): SessionAuth, AxPath(id): AxPath<i64>, Json(b): Json<HookPatch>) -> R<Json<Value>> {
    admin(&p)?;
    if let Some(u) = &b.url { valid_url(u)?; }
    app.wr(move |c| {
        if let Some(u) = b.url { c.execute("UPDATE webhooks SET url=? WHERE id=?", params![u, id])?; }
        if let Some(e) = b.events { c.execute("UPDATE webhooks SET events=? WHERE id=?", params![serde_json::to_string(&e).unwrap(), id])?; }
        if let Some(pf) = b.path_prefix { c.execute("UPDATE webhooks SET path_prefix=? WHERE id=?", params![pf, id])?; }
        if let Some(g) = b.glob { c.execute("UPDATE webhooks SET glob=? WHERE id=?", params![g, id])?; }
        if let Some(en) = b.enabled { c.execute("UPDATE webhooks SET enabled=? WHERE id=?", params![en as i64, id])?; }
        Ok(())
    }).await?;
    bump();
    Ok(Json(json!({"ok": true})))
}

pub async fn delete(State(app): State<App>, SessionAuth(p, _): SessionAuth, AxPath(id): AxPath<i64>) -> R<Json<Value>> {
    admin(&p)?;
    app.wr(move |c| { c.execute("DELETE FROM webhooks WHERE id=?", [id])?; Ok(()) }).await?;
    bump();
    app.audit(&p.name, "webhook.delete", &id.to_string(), &p.ip, "");
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
pub struct DelQ { pub limit: Option<i64> }

pub async fn deliveries(State(app): State<App>, Auth(p): Auth, AxPath(id): AxPath<i64>, Query(q): Query<DelQ>) -> R<Json<Value>> {
    admin(&p)?;
    let limit = q.limit.unwrap_or(50).clamp(1, 500);
    app.rd(move |c| {
        let mut st = c.prepare("SELECT id,event,status,attempts,last_error,response_code,at,next_at,payload FROM deliveries WHERE webhook_id=? ORDER BY id DESC LIMIT ?")?;
        let items: Vec<Value> = st.query_map(params![id, limit], |r| Ok(json!({
            "id": r.get::<_, i64>(0)?, "event": r.get::<_, String>(1)?, "status": r.get::<_, String>(2)?, "attempts": r.get::<_, i64>(3)?,
            "last_error": r.get::<_, Option<String>>(4)?, "response_code": r.get::<_, Option<i64>>(5)?, "at": r.get::<_, i64>(6)?, "next_at": r.get::<_, i64>(7)?,
            "payload": serde_json::from_str::<Value>(&r.get::<_, String>(8)?).unwrap_or(Value::Null),
        })))?.flatten().collect();
        Ok(Json(json!({"items": items})))
    }).await
}

pub async fn test(State(app): State<App>, SessionAuth(p, _): SessionAuth, AxPath(id): AxPath<i64>) -> R<Json<Value>> {
    admin(&p)?;
    let ev = Event { kind: "ping".into(), root: String::new(), path: String::new(), old_path: None, is_dir: false, size: 0, data: json!({"message": "Hello from Stash"}) };
    let body = payload(&ev).to_string();
    app.wr(move |c| {
        c.query_row("SELECT id FROM webhooks WHERE id=?", [id], |r| r.get::<_, i64>(0)).map_err(|_| ApiError::not_found("webhook not found"))?;
        c.execute("INSERT INTO deliveries(webhook_id,event,payload,status,attempts,at,next_at) VALUES(?,?,?,'pending',0,?,?)", params![id, "ping", body, now(), now()])?;
        Ok(())
    }).await?;
    Ok(Json(json!({"ok": true})))
}

pub async fn retry(State(app): State<App>, SessionAuth(p, _): SessionAuth, AxPath(did): AxPath<i64>) -> R<Json<Value>> {
    admin(&p)?;
    app.wr(move |c| { c.execute("UPDATE deliveries SET status='pending',attempts=0,next_at=? WHERE id=?", params![now(), did])?; Ok(()) }).await?;
    Ok(Json(json!({"ok": true})))
}
