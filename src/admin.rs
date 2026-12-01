//! Admin endpoints: index control, runtime settings, audit log, search handler.

use crate::app::*;
use crate::db::now;
use crate::indexer;
use crate::search::{self, Filters};
use axum::extract::{Query, State};
use axum::Json;
use rusqlite::params;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::atomic::Ordering;

fn admin(p: &Principal) -> R<()> { if p.is_admin() { Ok(()) } else { Err(ApiError::forbidden("admin only")) } }

pub fn load_settings(cfg: &crate::config::Config, db: &crate::db::Db) -> Settings {
    let mut s = Settings {
        provider: cfg.ai.provider.clone(), endpoint: cfg.ai.endpoint.clone(), model: cfg.ai.model.clone(),
        local_only: cfg.ai.local_only, api_key: cfg.ai.api_key.clone(), semantic: cfg.index.semantic, load_threshold: cfg.index.load_threshold,
    };
    let saved: Option<String> = db.read(|c| -> rusqlite::Result<Option<String>> {
        Ok(c.query_row("SELECT value FROM settings WHERE key='runtime'", [], |r| r.get(0)).ok())
    }).unwrap_or(None);
    if let Some(v) = saved.and_then(|j| serde_json::from_str::<Settings>(&j).ok()) { s = v; }
    s
}

pub async fn index_status(State(app): State<App>, Auth(p): Auth) -> R<Json<Value>> {
    let a2 = app.clone();
    let mut v = crate::fs_api::blocking(move || Ok(indexer::status(&a2))).await?;
    if !p.is_admin() {
        if let Some(rs) = v["roots"].as_array_mut() { for r in rs { r.as_object_mut().map(|o| o.remove("path")); } }
        let o = v.as_object_mut().unwrap();
        for k in ["load", "load_threshold", "index_size_bytes", "failed"] { o.remove(k); }
    }
    Ok(Json(v))
}

pub async fn pause(State(app): State<App>, SessionAuth(p, _): SessionAuth) -> R<Json<Value>> {
    admin(&p)?;
    app.idx.paused.store(true, Ordering::Relaxed);
    app.audit(&p.name, "index.pause", "", &p.ip, "");
    Ok(Json(json!({"ok": true})))
}
pub async fn resume(State(app): State<App>, SessionAuth(p, _): SessionAuth) -> R<Json<Value>> {
    admin(&p)?;
    app.idx.paused.store(false, Ordering::Relaxed);
    app.audit(&p.name, "index.resume", "", &p.ip, "");
    Ok(Json(json!({"ok": true})))
}
pub async fn rescan(State(app): State<App>, SessionAuth(p, _): SessionAuth) -> R<Json<Value>> {
    admin(&p)?;
    if app.idx.scanning.load(Ordering::Relaxed) { return Err(ApiError::conflict("a scan is already running")); }
    let a2 = app.clone();
    std::thread::spawn(move || crate::scan::reconcile_all(&a2));
    app.audit(&p.name, "index.rescan", "", &p.ip, "");
    Ok(Json(json!({"ok": true})))
}
pub async fn reindex(State(app): State<App>, SessionAuth(p, _): SessionAuth) -> R<Json<Value>> {
    admin(&p)?;
    let n = app.wr(|c| {
        let tx = c.transaction()?;
        let ids: Vec<(i64, Option<String>)> = tx.prepare("SELECT id,ext FROM files WHERE is_dir=0 AND size>0")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.flatten().collect();
        let mut n = 0;
        for (id, ext) in ids {
            if ext.map_or(false, |e| crate::extract::can_extract(&e)) { crate::scan::enqueue_index(&tx, id)?; n += 1; }
        }
        tx.commit()?;
        Ok(n)
    }).await?;
    app.audit(&p.name, "index.reindex", "", &p.ip, &format!("{n} files"));
    Ok(Json(json!({"queued": n})))
}

pub async fn get_settings(State(app): State<App>, Auth(p): Auth) -> R<Json<Value>> {
    admin(&p)?;
    let s = app.settings.read().clone();
    Ok(Json(json!({
        "ai": {"provider": s.provider, "endpoint": s.endpoint, "model": s.model, "local_only": s.local_only, "has_api_key": s.api_key.as_deref().map_or(false, |k| !k.is_empty())},
        "semantic": s.semantic, "load_threshold": s.load_threshold, "threads": app.cfg.index.threads,
        "trash_retention_days": app.cfg.server.trash_retention_days, "base_url": app.cfg.server.base_url,
        "status": crate::ask::public_status(&app),
    })))
}

#[derive(Deserialize)]
pub struct SettingsPatch {
    pub provider: Option<String>, pub endpoint: Option<String>, pub model: Option<String>,
    pub local_only: Option<bool>, pub api_key: Option<String>, pub clear_api_key: Option<bool>,
    pub semantic: Option<bool>, pub load_threshold: Option<f64>,
}

pub async fn put_settings(State(app): State<App>, SessionAuth(p, _): SessionAuth, Json(b): Json<SettingsPatch>) -> R<Json<Value>> {
    admin(&p)?;
    let mut s = app.settings.read().clone();
    if let Some(v) = b.provider {
        if !["none", "ollama", "openai_compat", "anthropic"].contains(&v.as_str()) { return Err(ApiError::bad("provider must be none|ollama|openai_compat|anthropic")); }
        s.provider = v;
    }
    if let Some(v) = b.endpoint { s.endpoint = if v.trim().is_empty() { None } else { Some(v.trim().to_string()) }; }
    if let Some(v) = b.model { s.model = if v.trim().is_empty() { None } else { Some(v.trim().to_string()) }; }
    if let Some(v) = b.local_only { s.local_only = v; }
    if let Some(v) = b.api_key.filter(|k| !k.is_empty()) { s.api_key = Some(v); }
    if b.clear_api_key == Some(true) { s.api_key = None; }
    if let Some(v) = b.semantic { s.semantic = v; }
    if let Some(v) = b.load_threshold { s.load_threshold = v.clamp(0.0, 1000.0); }
    let json = serde_json::to_string(&s).unwrap();
    app.wr(move |c| { c.execute("INSERT INTO settings(key,value) VALUES('runtime',?) ON CONFLICT(key) DO UPDATE SET value=excluded.value", [json])?; Ok(()) }).await?;
    *app.settings.write() = s;
    app.audit(&p.name, "settings.update", "", &p.ip, "");
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
pub struct AuditQ { pub limit: Option<i64>, pub before: Option<i64>, pub action: Option<String> }

pub async fn audit(State(app): State<App>, Auth(p): Auth, Query(q): Query<AuditQ>) -> R<Json<Value>> {
    admin(&p)?;
    let limit = q.limit.unwrap_or(100).clamp(1, 500);
    app.rd(move |c| {
        let like = q.action.clone().map(|a| format!("{a}%")).unwrap_or_else(|| "%".into());
        let mut st = c.prepare("SELECT id,at,user,action,target,ip,detail FROM audit WHERE id<?1 AND action LIKE ?2 ORDER BY id DESC LIMIT ?3")?;
        let items: Vec<Value> = st.query_map(params![q.before.unwrap_or(i64::MAX), like, limit], |r| Ok(json!({
            "id": r.get::<_, i64>(0)?, "at": r.get::<_, i64>(1)?, "user": r.get::<_, Option<String>>(2)?, "action": r.get::<_, String>(3)?,
            "target": r.get::<_, Option<String>>(4)?, "ip": r.get::<_, Option<String>>(5)?, "detail": r.get::<_, Option<String>>(6)?,
        })))?.flatten().collect();
        Ok(Json(json!({"items": items})))
    }).await
}

// ───────────── search endpoint ─────────────

#[derive(Deserialize)]
pub struct SearchQ {
    pub q: String,
    pub mode: Option<String>,
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub ext: Option<String>,
    pub folder: Option<String>,
    pub after: Option<String>,
    pub before: Option<String>,
    pub min_size: Option<i64>,
    pub max_size: Option<i64>,
    pub limit: Option<usize>,
}

fn parse_date(s: &str, end_of_day: bool) -> Option<i64> {
    if let Ok(n) = s.parse::<i64>() { return Some(n); }
    let parts: Vec<i64> = s.split('-').filter_map(|x| x.parse().ok()).collect();
    if parts.len() != 3 { return None; }
    let (y, m, d) = (parts[0], parts[1], parts[2]);
    // days from civil
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some(days * 86400 + if end_of_day { 86399 } else { 0 })
}

pub async fn search(State(app): State<App>, Auth(p): Auth, Query(q): Query<SearchQ>) -> R<Json<Value>> {
    if q.q.trim().is_empty() { return Ok(Json(json!({"mode": q.mode.unwrap_or_else(|| "hybrid".into()), "hits": [], "keyword_ms": 0, "semantic_ms": 0}))); }
    let f = Filters {
        types: q.kind.as_deref().map(|k| k.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()).unwrap_or_default(),
        ext: q.ext.clone().filter(|e| !e.is_empty()), folder: q.folder.clone().filter(|e| !e.is_empty()),
        after: q.after.as_deref().and_then(|s| parse_date(s, false)), before: q.before.as_deref().and_then(|s| parse_date(s, true)),
        min_size: q.min_size, max_size: q.max_size, exclude_noai: false,
    };
    let mode = q.mode.clone().unwrap_or_else(|| "hybrid".into());
    let limit = q.limit.unwrap_or(25).clamp(1, 100);
    let (a2, p2, qs) = (app.clone(), p.clone(), q.q.clone());
    let res = app.rd(move |c| search::run(&a2, c, &p2, &qs, &mode, &f, limit)).await?;
    let _ = now();
    Ok(Json(serde_json::to_value(res).unwrap()))
}
