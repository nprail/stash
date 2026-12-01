//! Background indexing pipeline: job queue (persisted in SQLite) → sandboxed extractor → chunker →
//! embedder. A resource governor pauses work on high system load or low battery.

use crate::app::*;
use crate::db::now;
use crate::embedder;
use crate::extract;
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub fn load_avg() -> f64 {
    let mut a = [0f64; 3];
    unsafe { if libc::getloadavg(a.as_mut_ptr(), 3) < 1 { return 0.0; } }
    a[0]
}

#[cfg(target_os = "linux")]
fn battery_low() -> bool {
    let Ok(rd) = std::fs::read_dir("/sys/class/power_supply") else { return false };
    for e in rd.flatten() {
        let p = e.path();
        let status = std::fs::read_to_string(p.join("status")).unwrap_or_default();
        let cap: i32 = std::fs::read_to_string(p.join("capacity")).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(100);
        if status.trim() == "Discharging" && cap < 20 { return true; }
    }
    false
}
#[cfg(not(target_os = "linux"))]
fn battery_low() -> bool { false }

fn governor_blocks(app: &App) -> bool {
    if app.idx.paused.load(Ordering::Relaxed) { return true; }
    let thr = app.settings.read().load_threshold;
    let blocked = (thr > 0.0 && load_avg() > thr) || battery_low();
    app.idx.paused_by_load.store(blocked, Ordering::Relaxed);
    blocked
}

pub fn spawn_workers(app: App) {
    let n = app.cfg.index.threads.max(1);
    for i in 0..n {
        let a = app.clone();
        std::thread::Builder::new().name(format!("indexer-{i}")).spawn(move || worker_loop(a)).ok();
    }
}

fn claim(app: &App) -> Option<(i64, i64)> {
    app.db
        .write(|c| -> rusqlite::Result<Option<(i64, i64)>> {
            let row: Option<(i64, String)> = c
                .query_row(
                    "SELECT id,payload FROM jobs WHERE kind='index' AND state='pending' AND run_at<=? ORDER BY id LIMIT 1",
                    [now()],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .ok();
            if let Some((id, payload)) = row {
                c.execute("UPDATE jobs SET state='running' WHERE id=?", [id])?;
                return Ok(payload.parse::<i64>().ok().map(|f| (id, f)));
            }
            Ok(None)
        })
        .ok()
        .flatten()
}

fn worker_loop(app: App) {
    loop {
        if governor_blocks(&app) {
            std::thread::sleep(Duration::from_secs(2));
            continue;
        }
        match claim(&app) {
            None => {
                if app.idx.active_jobs.load(Ordering::Relaxed) == 0
                    && app.idx.processed.load(Ordering::Relaxed) > 0
                    && !app.idx.completed_flag.swap(true, Ordering::Relaxed)
                {
                    let mut ev = Event::file("index.completed", "", "", false, 0);
                    ev.data = json!({"processed": app.idx.processed.load(Ordering::Relaxed)});
                    app.emit(ev);
                }
                std::thread::sleep(Duration::from_millis(800));
            }
            Some((job_id, file_id)) => {
                app.idx.completed_flag.store(false, Ordering::Relaxed);
                app.idx.active_jobs.fetch_add(1, Ordering::Relaxed);
                let res = process_file(&app, file_id);
                app.idx.active_jobs.fetch_sub(1, Ordering::Relaxed);
                app.idx.processed.fetch_add(1, Ordering::Relaxed);
                let _ = app.db.write(|c| -> rusqlite::Result<()> {
                    match &res {
                        Ok(_) => { c.execute("DELETE FROM jobs WHERE id=? AND state='running'", [job_id])?; }
                        Err(e) => {
                            tracing::debug!("index job {job_id} (file {file_id}) failed: {e}");
                            app.idx.failed.fetch_add(1, Ordering::Relaxed);
                            // failed extraction: don't retry forever; mark done so progress completes
                            c.execute("DELETE FROM jobs WHERE id=? AND state='running'", [job_id])?;
                            c.execute("UPDATE files SET indexed_at=? WHERE id=?", params![now(), file_id])?;
                        }
                    }
                    Ok(())
                });
            }
        }
    }
}

fn chunk_hash(t: &str) -> String { hex::encode(&Sha256::digest(t.as_bytes())[..12]) }

fn process_file(app: &App, file_id: i64) -> anyhow::Result<()> {
    struct Row { root_id: i64, path: String, ext: String, size: i64, noai: bool }
    let row = app.db.read(|c: &Connection| -> rusqlite::Result<Option<Row>> {
        match c.query_row("SELECT root_id,path,ext,size,noai FROM files WHERE id=? AND is_dir=0", [file_id], |r| {
            Ok(Row { root_id: r.get(0)?, path: r.get(1)?, ext: r.get::<_, Option<String>>(2)?.unwrap_or_default(), size: r.get(3)?, noai: r.get::<_, i64>(4)? != 0 })
        }) {
            Ok(r) => Ok(Some(r)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e),
        }
    })?;
    let Some(row) = row else { return Ok(()) };
    let Some(root) = app.root_by_id(row.root_id) else { return Ok(()) };
    let abs = real_path(&root, &row.path, true).map_err(|e| anyhow::anyhow!("{:?}", e))?;
    let max = app.cfg.index.max_extract_mb * 1024 * 1024;
    let mut segs = vec![];
    let ocr_kind = extract::ocr_enabled() && (extract::is_image_ext(&row.ext) || row.ext.eq_ignore_ascii_case("pdf"));
    let too_small = extract::is_image_ext(&row.ext) && (row.size as u64) < extract::OCR_MIN_BYTES;
    if (row.size as u64) <= max && !row.ext.is_empty() && !too_small {
        let mut t = Duration::from_secs(app.cfg.index.extract_timeout_secs);
        if ocr_kind { t = t.max(Duration::from_secs(app.cfg.index.ocr_timeout_secs)); }
        segs = extract::extract_sandboxed(&abs, &row.ext, t, if ocr_kind { 2048 } else { 1024 })?;
    }
    let chunks = extract::chunk_segments(&segs);
    let embed_on = app.settings.read().semantic && !row.noai;

    // background content hash for small files (lazy for big ones)
    let hash = if row.size > 0 && row.size <= 16 * 1024 * 1024 {
        std::fs::read(&abs).ok().map(|b| hex::encode(Sha256::digest(&b)))
    } else { None };

    // existing chunks by content hash
    let existing: Vec<(i64, String, bool)> = app.db.read(|c: &Connection| -> rusqlite::Result<Vec<(i64, String, bool)>> {
        let mut st = c.prepare("SELECT ch.id, ch.content_hash, (SELECT 1 FROM embeddings e WHERE e.chunk_id=ch.id) FROM chunks ch WHERE ch.file_id=? ORDER BY ch.ord")?;
        let rows = st.query_map([file_id], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, Option<i64>>(2)?.is_some())))?;
        rows.collect()
    })?;
    let mut by_hash: HashMap<String, Vec<(i64, bool)>> = HashMap::new();
    for (id, h, emb) in existing { by_hash.entry(h).or_default().push((id, emb)); }

    // plan: reuse or create; compute vectors for new/un-embedded chunks outside the DB lock
    struct Plan { ord: usize, loc: String, text: String, hash: String, reuse: Option<(i64, bool)>, vec: Option<Vec<i8>> }
    let mut plans: Vec<Plan> = vec![];
    let mut todo: Vec<usize> = vec![];
    for (i, ch) in chunks.iter().enumerate() {
        let h = chunk_hash(&ch.text);
        let reuse = by_hash.get_mut(&h).and_then(|v| v.pop());
        let need_vec = embed_on && reuse.map_or(true, |(_, emb)| !emb);
        plans.push(Plan { ord: i, loc: ch.loc.clone(), text: ch.text.clone(), hash: h, reuse, vec: None });
        if need_vec { todo.push(i); }
    }
    if !todo.is_empty() {
        let texts: Vec<&str> = todo.iter().map(|&i| plans[i].text.as_str()).collect();
        let vecs = embedder::embed_batch(&texts);
        for (i, v) in todo.into_iter().zip(vecs) { plans[i].vec = Some(v); }
    }
    let stale: Vec<i64> = by_hash.into_values().flatten().map(|(id, _)| id).collect();

    let mut new_vecs: Vec<(i64, Vec<i8>)> = vec![];
    app.db.write(|c| -> rusqlite::Result<()> {
        let tx = c.transaction()?;
        for id in &stale { tx.execute("DELETE FROM chunks WHERE id=?", [id])?; }
        for p in &plans {
            let cid = match p.reuse {
                Some((id, _)) => {
                    tx.execute("UPDATE chunks SET ord=?, loc=? WHERE id=?", params![p.ord as i64, p.loc, id])?;
                    id
                }
                None => {
                    tx.execute(
                        "INSERT INTO chunks(file_id,ord,text,content_hash,loc) VALUES(?,?,?,?,?)",
                        params![file_id, p.ord as i64, p.text, p.hash, p.loc],
                    )?;
                    tx.last_insert_rowid()
                }
            };
            if let Some(v) = &p.vec {
                tx.execute("INSERT OR REPLACE INTO embeddings(chunk_id,vector) VALUES(?,?)", params![cid, embedder::to_blob(v)])?;
                new_vecs.push((cid, v.clone()));
            } else if embed_on {
                // reused + already embedded: make sure it's in the memory index
            }
        }
        tx.execute("UPDATE files SET indexed_at=?, hash=COALESCE(?,hash) WHERE id=?", params![now(), hash, file_id])?;
        tx.commit()?;
        Ok(())
    })?;
    {
        let mut v = app.vec.write();
        for id in stale { v.remove(id); }
        for (cid, vec) in &new_vecs { v.add(*cid, file_id, vec); }
    }
    let n = plans.len() as u32;
    let mut r = app.idx.recent.lock();
    r.push_back((Instant::now(), n.max(1)));
    while r.front().map_or(false, |(t, _)| t.elapsed().as_secs() > 60) { r.pop_front(); }
    Ok(())
}

/// If the embedding model changed since the index was built, drop vectors and re-queue everything.
pub fn ensure_model(app: &App) -> anyhow::Result<()> {
    let exts = crate::extract::all_exts().iter().map(|e| format!("'{e}'")).collect::<Vec<_>>().join(",");
    app.db.write(|c| -> rusqlite::Result<()> {
        let cur: Option<String> = c.query_row("SELECT value FROM meta WHERE key='embed_model'", [], |r| r.get(0)).ok();
        let name = embedder::model_name();
        if cur.as_deref() == Some(name.as_str()) { return Ok(()); }
        if cur.is_some() { tracing::info!("embedding model changed ({:?} → {}); re-embedding", cur, name); }
        c.execute("DELETE FROM embeddings", [])?;
        c.execute(&format!("INSERT INTO jobs(kind,payload,state,run_at) SELECT 'index', CAST(id AS TEXT), 'pending', 0 FROM files WHERE is_dir=0 AND size>0 AND ext IN ({exts}) ON CONFLICT(kind,payload) DO UPDATE SET state='pending'"), [])?;
        c.execute("INSERT INTO meta(key,value) VALUES('embed_model',?) ON CONFLICT(key) DO UPDATE SET value=excluded.value", [embedder::model_name()])?;
        Ok(())
    })?;
    Ok(())
}

/// When OCR is on and its set-up changed since the last start (first enabled, or new languages), queue every
/// image, and every PDF that yielded no text, to be read again.
pub fn ensure_ocr(app: &App) -> anyhow::Result<()> {
    let Some(sig) = extract::ocr_signature() else { return Ok(()) };
    let imgs = extract::IMAGE_EXTS.iter().map(|e| format!("'{e}'")).collect::<Vec<_>>().join(",");
    app.db.write(|c| -> rusqlite::Result<()> {
        let cur: Option<String> = c.query_row("SELECT value FROM meta WHERE key='ocr_sig'", [], |r| r.get(0)).ok();
        if cur.as_deref() == Some(sig.as_str()) { return Ok(()); }
        let n = c.execute(&format!(
            "INSERT INTO jobs(kind,payload,state,run_at) SELECT 'index', CAST(id AS TEXT), 'pending', 0 FROM files \
             WHERE is_dir=0 AND size>={} AND (ext IN ({imgs}) OR (ext='pdf' AND NOT EXISTS (SELECT 1 FROM chunks WHERE file_id=files.id))) \
             ON CONFLICT(kind,payload) DO UPDATE SET state='pending'", extract::OCR_MIN_BYTES), [])?;
        if n > 0 { tracing::info!("OCR is on: reading {n} images and scanned PDFs in the background"); }
        c.execute("INSERT INTO meta(key,value) VALUES('ocr_sig',?) ON CONFLICT(key) DO UPDATE SET value=excluded.value", [&sig])?;
        Ok(())
    })?;
    Ok(())
}

/// Load persisted embeddings into the in-memory vector index at startup.
pub fn load_vectors(app: &App) -> anyhow::Result<usize> {
    let mut count = 0;
    app.db.read(|c: &Connection| -> rusqlite::Result<()> {
        let mut st = c.prepare("SELECT e.chunk_id, ch.file_id, e.vector FROM embeddings e JOIN chunks ch ON ch.id=e.chunk_id")?;
        let mut rows = st.query([])?;
        let mut v = app.vec.write();
        v.reset(embedder::dim());
        while let Some(r) = rows.next()? {
            let blob: Vec<u8> = r.get(2)?;
            v.add(r.get(0)?, r.get(1)?, &embedder::from_blob(&blob));
            count += 1;
        }
        Ok(())
    })?;
    Ok(count)
}

fn statvfs(path: &std::path::Path) -> Option<(u64, u64)> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 { return None; }
    let total = s.f_blocks as u64 * s.f_frsize as u64;
    let free = s.f_bavail as u64 * s.f_frsize as u64;
    Some((total.saturating_sub(free), total))
}

static CACHE: OnceLock<Mutex<(Instant, Value)>> = OnceLock::new();

pub fn counts(app: &App) -> Value {
    let cell = CACHE.get_or_init(|| Mutex::new((Instant::now() - Duration::from_secs(60), Value::Null)));
    {
        let g = cell.lock().unwrap_or_else(|e| e.into_inner());
        if g.0.elapsed() < Duration::from_secs(3) && !g.1.is_null() { return g.1.clone(); }
    }
    let v = app
        .db
        .read(|c: &Connection| -> rusqlite::Result<Value> {
            let q = |sql: &str| c.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap_or(0);
            Ok(json!({
                "files": q("SELECT COUNT(*) FROM files WHERE is_dir=0"),
                "dirs": q("SELECT COUNT(*) FROM files WHERE is_dir=1"),
                "indexed_files": q("SELECT COUNT(*) FROM files WHERE indexed_at IS NOT NULL"),
                "chunks": q("SELECT COUNT(*) FROM chunks"),
                "embedded": q("SELECT COUNT(*) FROM embeddings"),
                "queue": q("SELECT COUNT(*) FROM jobs WHERE kind='index'"),
            }))
        })
        .unwrap_or(Value::Null);
    *cell.lock().unwrap_or_else(|e| e.into_inner()) = (Instant::now(), v.clone());
    v
}

pub fn status(app: &App) -> Value {
    let c = counts(app);
    let queue = c["queue"].as_i64().unwrap_or(0);
    let done = c["indexed_files"].as_i64().unwrap_or(0);
    let progress = if done + queue == 0 { 1.0 } else { done as f64 / (done + queue) as f64 };
    let (jobs_per_s, chunks_per_s) = {
        let r = app.idx.recent.lock();
        let live: Vec<_> = r.iter().filter(|(t, _)| t.elapsed().as_secs() <= 60).collect();
        if live.is_empty() { (0.0, 0.0) } else {
            let span = live.first().map(|(t, _)| t.elapsed().as_secs_f64()).unwrap_or(1.0).max(5.0);
            (live.len() as f64 / span, live.iter().map(|(_, n)| *n as f64).sum::<f64>() / span)
        }
    };
    let eta = if queue > 0 && jobs_per_s > 0.0 { Some((queue as f64 / jobs_per_s) as i64) } else { None };
    let paused = app.idx.paused.load(Ordering::Relaxed);
    let by_load = app.idx.paused_by_load.load(Ordering::Relaxed);
    let st = app.settings.read().clone();
    let db_size: u64 = ["stash.db", "stash.db-wal"].iter().filter_map(|n| std::fs::metadata(app.config_dir.join(n)).ok()).map(|m| m.len()).sum();
    let roots: Vec<Value> = app.roots.read().iter().map(|r| {
        let (used, total) = statvfs(&r.path).unwrap_or((0, 0));
        json!({"name": r.name, "path": r.path, "read_only": r.read_only, "disk_used": used, "disk_total": total})
    }).collect();
    let (used, total) = app.roots.read().first().and_then(|r| statvfs(&r.path)).unwrap_or((0, 0));
    let state = if paused { "paused" } else if by_load { "throttled" } else if queue > 0 { "running" } else { "idle" };
    json!({
        "state": state,
        "scanning": app.idx.scanning.load(Ordering::Relaxed),
        "scan_files_seen": app.idx.scan_files.load(Ordering::Relaxed),
        "last_scan": app.idx.last_scan.load(Ordering::Relaxed),
        "last_scan_ms": app.idx.last_scan_ms.load(Ordering::Relaxed),
        "files": c["files"], "dirs": c["dirs"], "chunks": c["chunks"], "embedded": c["embedded"], "queue": queue,
        "failed": app.idx.failed.load(Ordering::Relaxed),
        "progress": progress, "eta_secs": eta, "jobs_per_sec": jobs_per_s, "chunks_per_sec": chunks_per_s,
        "threads": app.cfg.index.threads, "load": load_avg(), "load_threshold": st.load_threshold,
        "semantic": st.semantic, "ocr": extract::ocr_enabled(), "vectors_in_memory": app.vec.read().len(),
        "model": {
            "name": embedder::model_name(), "dim": embedder::dim(),
            "kind": if embedder::neural() { "onnx" } else { "builtin" },
            "state": crate::model::state(), "configured": app.cfg.index.model,
            "download_done": crate::model::DL_DONE.load(Ordering::Relaxed), "download_total": crate::model::DL_TOTAL.load(Ordering::Relaxed),
        },
        "index_size_bytes": db_size, "disk_used": used, "disk_total": total, "roots": roots,
        "uptime_secs": app.started.elapsed().as_secs(),
    })
}
