//! Filesystem → SQLite index: parallel-friendly walker, reconcile (diff) engine with rename/move
//! detection by inode+size+mtime, `.stashignore` support, and the `notify` watcher.

use crate::app::*;
use crate::db::now;
use crate::extract::can_extract;
use anyhow::Result;
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use rusqlite::{params, Connection};
use std::collections::{HashMap, HashSet};
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::Duration;

#[derive(Debug, Clone)]
struct Ent {
    name: String,
    rel: String,
    is_dir: bool,
    size: i64,
    mtime: i64,
    inode: i64,
    noai: bool,
}

#[derive(Debug, Clone)]
struct DbRow {
    id: i64,
    name: String,
    rel: String,
    is_dir: bool,
    size: i64,
    mtime: i64,
    inode: i64,
}

#[derive(Default, Debug)]
pub struct ScanStats {
    pub created: usize,
    pub updated: usize,
    pub removed: usize,
    pub moved: usize,
}

pub fn default_ignored(name: &str) -> bool {
    matches!(
        name,
        ".DS_Store" | "@eaDir" | "lost+found" | "Thumbs.db" | ".Spotlight-V100" | ".fseventsd" | ".TemporaryItems"
            | ".stash-trash" | "#recycle" | ".localized"
            // Synology DSM housekeeping folders
            | "@Recycle" | "@tmp" | "#snapshot" | "@Recently-Snapshot" | ".SynologyWorkingDirectory" | "@SynoEAStream"
    ) || name.starts_with(".Trash")
        || name.starts_with(".stash-tmp")
}

fn load_ignore(dir: &Path) -> Option<Gitignore> {
    let f = dir.join(".stashignore");
    if !f.is_file() { return None; }
    let mut b = GitignoreBuilder::new(dir);
    b.add(&f);
    b.build().ok()
}

fn is_ignored(chain: &[Gitignore], abs: &Path, is_dir: bool) -> bool {
    for g in chain.iter().rev() {
        let m = g.matched(abs, is_dir);
        if m.is_ignore() { return true; }
        if m.is_whitelist() { return false; }
    }
    false
}

fn ignore_chain(root: &RootInfo, rel_dir: &str) -> Vec<Gitignore> {
    let mut chain = vec![];
    let mut abs = root.path.clone();
    if let Some(g) = load_ignore(&abs) { chain.push(g); }
    for c in rel_dir.split('/').filter(|c| !c.is_empty()) {
        abs.push(c);
        if let Some(g) = load_ignore(&abs) { chain.push(g); }
    }
    chain
}

fn has_noai_ancestor(root: &RootInfo, rel_dir: &str) -> bool {
    let mut abs = root.path.clone();
    if abs.join(".stash-noai").exists() { return true; }
    for c in rel_dir.split('/').filter(|c| !c.is_empty()) {
        abs.push(c);
        if abs.join(".stash-noai").exists() { return true; }
    }
    false
}

fn ext_of(name: &str) -> Option<String> {
    let e = Path::new(name).extension()?.to_string_lossy().to_lowercase();
    if e.is_empty() || name.starts_with('.') && !name[1..].contains('.') { None } else { Some(e) }
}

fn read_dir_entries(root: &RootInfo, rel_dir: &str, chain: &[Gitignore], dir_noai: bool) -> Vec<Ent> {
    let abs = if rel_dir == "/" { root.path.clone() } else { root.path.join(rel_dir.trim_start_matches('/')) };
    let Ok(rd) = std::fs::read_dir(&abs) else { return vec![] };
    let mut out = vec![];
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if default_ignored(&name) { continue; }
        let path = e.path();
        let Ok(lm) = std::fs::symlink_metadata(&path) else { continue };
        let meta = if lm.file_type().is_symlink() {
            match std::fs::canonicalize(&path) {
                Ok(t) if t.starts_with(&root.path) => match std::fs::metadata(&t) { Ok(m) => m, Err(_) => continue },
                _ => continue, // symlinks only followed inside roots
            }
        } else {
            lm
        };
        if !(meta.is_dir() || meta.is_file()) { continue; }
        if is_ignored(chain, &path, meta.is_dir()) { continue; }
        out.push(Ent {
            rel: rel_join(rel_dir, &name),
            name,
            is_dir: meta.is_dir(),
            size: if meta.is_dir() { 0 } else { meta.len() as i64 },
            mtime: meta.mtime(),
            inode: meta.ino() as i64,
            noai: dir_noai,
        });
    }
    out
}

fn db_children(c: &Connection, dir_id: i64) -> rusqlite::Result<HashMap<String, DbRow>> {
    let mut st = c.prepare_cached("SELECT id,name,path,is_dir,size,mtime,inode FROM files WHERE parent_id=?")?;
    let rows = st.query_map([dir_id], |r| {
        Ok(DbRow { id: r.get(0)?, name: r.get(1)?, rel: r.get(2)?, is_dir: r.get::<_, i64>(3)? != 0, size: r.get(4)?, mtime: r.get(5)?, inode: r.get(6)? })
    })?;
    let mut m = HashMap::new();
    for r in rows { let r = r?; m.insert(r.name.clone(), r); }
    Ok(m)
}

fn db_descendants(c: &Connection, root_id: i64, rel: &str) -> rusqlite::Result<Vec<DbRow>> {
    let (lo, hi) = below(rel);
    let mut st = c.prepare_cached(
        "SELECT id,name,path,is_dir,size,mtime,inode FROM files WHERE root_id=? AND path>=? AND path<?",
    )?;
    let rows = st.query_map(params![root_id, lo, hi], |r| {
        Ok(DbRow { id: r.get(0)?, name: r.get(1)?, rel: r.get(2)?, is_dir: r.get::<_, i64>(3)? != 0, size: r.get(4)?, mtime: r.get(5)?, inode: r.get(6)? })
    })?;
    rows.collect()
}

fn lookup_id(c: &Connection, root_id: i64, rel: &str) -> rusqlite::Result<Option<i64>> {
    match c.query_row("SELECT id FROM files WHERE root_id=? AND path=?", params![root_id, rel], |r| r.get(0)) {
        Ok(v) => Ok(Some(v)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(e),
    }
}

fn ensure_root_dir(c: &Connection, root: &RootInfo) -> rusqlite::Result<i64> {
    if let Some(id) = lookup_id(c, root.id, "/")? { return Ok(id); }
    c.execute(
        "INSERT INTO files(root_id,path,parent_id,name,name_lc,is_dir,mtime) VALUES(?,?,NULL,?,?,1,?)",
        params![root.id, "/", root.name, root.name.to_lowercase(), now()],
    )?;
    Ok(c.last_insert_rowid())
}

pub fn enqueue_index(c: &Connection, file_id: i64) -> rusqlite::Result<()> {
    c.execute(
        "INSERT INTO jobs(kind,payload,state,run_at) VALUES('index',?,'pending',0)
         ON CONFLICT(kind,payload) DO UPDATE SET state='pending', attempts=0",
        [file_id.to_string()],
    )?;
    Ok(())
}

struct Insert<'a> {
    root: &'a RootInfo,
    cache: HashMap<String, i64>,
}

impl<'a> Insert<'a> {
    fn parent(&mut self, c: &Connection, rel: &str) -> rusqlite::Result<Option<i64>> {
        let p = rel_parent(rel);
        if let Some(id) = self.cache.get(&p) { return Ok(Some(*id)); }
        let id = lookup_id(c, self.root.id, &p)?;
        if let Some(i) = id { self.cache.insert(p, i); }
        Ok(id)
    }
    fn insert(&mut self, c: &Connection, e: &Ent) -> rusqlite::Result<Option<i64>> {
        let Some(pid) = self.parent(c, &e.rel)? else { return Ok(None) };
        let ext = if e.is_dir { None } else { ext_of(&e.name) };
        let mime = if e.is_dir { None } else { mime_guess::from_path(&e.name).first_raw().map(|s| s.to_string()) };
        c.execute(
            "INSERT OR IGNORE INTO files(root_id,path,parent_id,name,name_lc,is_dir,size,mtime,inode,mime,ext,noai) VALUES(?,?,?,?,?,?,?,?,?,?,?,?)",
            params![self.root.id, e.rel, pid, e.name, e.name.to_lowercase(), e.is_dir as i64, e.size, e.mtime, e.inode, mime, ext, e.noai as i64],
        )?;
        let id = lookup_id(c, self.root.id, &e.rel)?;
        if let (Some(i), true) = (id, e.is_dir) { self.cache.insert(e.rel.clone(), i); }
        Ok(id)
    }
}

fn depth(rel: &str) -> usize { rel.matches('/').count() }

fn flush_adds(app: &App, root: &RootInfo, adds: &mut Vec<Ent>, silent: bool, st: &mut ScanStats, cache: &mut HashMap<String, i64>) -> Result<()> {
    if adds.is_empty() { return Ok(()); }
    let batch = std::mem::take(adds);
    let mut new_events = vec![];
    let c2 = std::mem::take(cache);
    let c2 = app.db.write(|c| -> rusqlite::Result<HashMap<String, i64>> {
        let tx = c.transaction()?;
        let mut ins = Insert { root, cache: c2 };
        for e in &batch {
            if let Some(id) = ins.insert(&tx, e)? {
                if !e.is_dir && e.size > 0 && ext_of(&e.name).map_or(false, |x| can_extract(&x)) {
                    enqueue_index(&tx, id)?;
                }
                if !silent { new_events.push(Event::file("file.created", &root.name, &vpath(root, &e.rel), e.is_dir, e.size)); }
            }
        }
        tx.commit()?;
        Ok(ins.cache)
    })?;
    *cache = c2;
    st.created += batch.len();
    for ev in new_events { app.emit(ev); }
    Ok(())
}

/// Reconcile the index with the filesystem for the given start dirs `(rel_dir, recursive)`.
pub fn reconcile(app: &App, root: &RootInfo, starts: &[(String, bool)]) -> Result<ScanStats> {
    let _g = app.scan_lock.lock();
    let mut st = ScanStats::default();
    let initial: bool = app.db.read(|c| -> rusqlite::Result<bool> {
        Ok(c.query_row("SELECT COUNT(*) FROM files WHERE root_id=?", [root.id], |r| r.get::<_, i64>(0))? == 0)
    })?;
    app.db.write(|c| ensure_root_dir(c, root))?;
    let silent = initial;

    let mut adds: Vec<Ent> = vec![];
    let mut removed: Vec<DbRow> = vec![];
    let mut updated: Vec<(DbRow, Ent)> = vec![];
    let mut noai_on: Vec<String> = vec![];
    let mut noai_off: Vec<String> = vec![];
    let mut insert_cache: HashMap<String, i64> = HashMap::new();
    let mut visited: HashSet<(u64, u64)> = HashSet::new();

    // work stack: (rel_dir, db dir id, ignore chain, recursive?, dir_noai, is_start)
    type Work = (String, Option<i64>, Vec<Gitignore>, bool, bool, bool);
    let mut stack: Vec<Work> = vec![];
    for (rel, rec) in starts {
        let id = app.db.read(|c| lookup_id(c, root.id, rel))?;
        let chain = ignore_chain(root, rel);
        let noai = has_noai_ancestor(root, rel);
        stack.push((rel.clone(), id, chain, *rec, noai, true));
    }

    while let Some((rel_dir, dir_id, chain, recursive, dir_noai, is_start)) = stack.pop() {
        let abs = if rel_dir == "/" { root.path.clone() } else { root.path.join(rel_dir.trim_start_matches('/')) };
        if !abs.is_dir() {
            // start dir vanished: removal handled by its parent's pass (or by explicit entry below)
            if is_start {
                if let Some(id) = dir_id {
                    if rel_dir != "/" {
                        let row = app.db.read(|c| -> rusqlite::Result<DbRow> {
                            c.query_row("SELECT id,name,path,is_dir,size,mtime,inode FROM files WHERE id=?", [id], |r| {
                                Ok(DbRow { id: r.get(0)?, name: r.get(1)?, rel: r.get(2)?, is_dir: true, size: 0, mtime: r.get(5)?, inode: r.get(6)? })
                            })
                        })?;
                        let d = app.db.read(|c| db_descendants(c, root.id, &row.rel))?;
                        removed.push(row);
                        removed.extend(d);
                    }
                }
            }
            continue;
        }
        if recursive {
            if let Ok(m) = std::fs::metadata(&abs) {
                if !visited.insert((m.dev(), m.ino())) { continue; }
            }
        }
        // does this dir hold a .stash-noai marker?
        let marker_here = abs.join(".stash-noai").exists();
        let this_noai = dir_noai || marker_here;
        let fs_ents = read_dir_entries(root, &rel_dir, &chain, this_noai);
        let mut db_rows = match dir_id { Some(id) => app.db.read(|c| db_children(c, id))?, None => HashMap::new() };
        let mut files_seen = 0u64;
        for e in fs_ents {
            files_seen += 1;
            let sub_chain = |chain: &Vec<Gitignore>| {
                let mut ch = chain.clone();
                if let Some(g) = load_ignore(&root.path.join(e.rel.trim_start_matches('/'))) { ch.push(g); }
                ch
            };
            match db_rows.remove(&e.name) {
                Some(row) if row.is_dir == e.is_dir => {
                    if e.is_dir {
                        if recursive {
                            let ch = sub_chain(&chain);
                            stack.push((e.rel.clone(), Some(row.id), ch, true, this_noai, false));
                        }
                    } else if row.size != e.size || row.mtime != e.mtime || row.inode != e.inode {
                        updated.push((row, e));
                    }
                }
                other => {
                    if let Some(row) = other {
                        // type changed
                        if row.is_dir { let d = app.db.read(|c| db_descendants(c, root.id, &row.rel))?; removed.extend(d); }
                        removed.push(row);
                    }
                    if e.is_dir {
                        let ch = sub_chain(&chain);
                        stack.push((e.rel.clone(), None, ch, true, this_noai, false));
                    }
                    if e.name == ".stash-noai" { noai_on.push(rel_dir.clone()); }
                    adds.push(e);
                }
            }
        }
        for (_, row) in db_rows {
            if row.name == ".stash-noai" { noai_off.push(rel_dir.clone()); }
            if row.is_dir { let d = app.db.read(|c| db_descendants(c, root.id, &row.rel))?; removed.extend(d); }
            removed.push(row);
        }
        app.idx.scan_files.fetch_add(files_seen, Ordering::Relaxed);
        if initial && adds.len() >= 5000 {
            flush_adds(app, root, &mut adds, silent, &mut st, &mut insert_cache)?;
        }
    }

    // ── updates ──
    if !updated.is_empty() {
        let mut evs = vec![];
        app.db.write(|c| -> rusqlite::Result<()> {
            let tx = c.transaction()?;
            for (row, e) in &updated {
                tx.execute(
                    "UPDATE files SET size=?,mtime=?,inode=?,hash=NULL,indexed_at=NULL WHERE id=?",
                    params![e.size, e.mtime, e.inode, row.id],
                )?;
                if e.size > 0 && ext_of(&e.name).map_or(false, |x| can_extract(&x)) { enqueue_index(&tx, row.id)?; }
                evs.push(Event::file("file.updated", &root.name, &vpath(root, &e.rel), false, e.size));
            }
            tx.commit()?;
            Ok(())
        })?;
        st.updated += updated.len();
        for ev in evs { app.emit(ev); }
    }

    // ── moves: match removed ↔ added by inode (+size+mtime for files) ──
    type Key = (i64, bool, i64, i64);
    let key_row = |r: &DbRow| -> Key { (r.inode, r.is_dir, if r.is_dir { 0 } else { r.size }, if r.is_dir { 0 } else { r.mtime }) };
    let key_ent = |e: &Ent| -> Key { (e.inode, e.is_dir, if e.is_dir { 0 } else { e.size }, if e.is_dir { 0 } else { e.mtime }) };
    let mut moves: Vec<(DbRow, Ent)> = vec![];
    if !removed.is_empty() && !adds.is_empty() {
        let mut by_key: HashMap<Key, Vec<DbRow>> = HashMap::new();
        for r in removed.drain(..) { by_key.entry(key_row(&r)).or_default().push(r); }
        let mut rest_adds = vec![];
        for e in adds.drain(..) {
            if e.inode != 0 {
                if let Some(v) = by_key.get_mut(&key_ent(&e)) {
                    if let Some(r) = v.pop() { moves.push((r, e)); continue; }
                }
            }
            rest_adds.push(e);
        }
        adds = rest_adds;
        removed = by_key.into_values().flatten().collect();
    }

    // ── removals ──
    if !removed.is_empty() {
        let removed_dirs: HashSet<String> = removed.iter().filter(|r| r.is_dir).map(|r| r.rel.clone()).collect();
        let ids: Vec<i64> = removed.iter().map(|r| r.id).collect();
        let mut chunk_ids: Vec<i64> = vec![];
        app.db.write(|c| -> rusqlite::Result<()> {
            let tx = c.transaction()?;
            for id in &ids {
                let mut q = tx.prepare_cached("SELECT id FROM chunks WHERE file_id=?")?;
                let cs: Vec<i64> = q.query_map([id], |r| r.get(0))?.flatten().collect();
                chunk_ids.extend(cs);
            }
            for id in &ids {
                tx.execute("DELETE FROM files WHERE id=?", [id])?;
                tx.execute("DELETE FROM jobs WHERE kind='index' AND payload=?", [id.to_string()])?;
            }
            tx.commit()?;
            Ok(())
        })?;
        if !chunk_ids.is_empty() {
            let mut v = app.vec.write();
            for id in chunk_ids { v.remove(id); }
        }
        for r in &removed {
            if !silent {
                let mut anc = rel_parent(&r.rel);
                let mut skip = false;
                loop {
                    if removed_dirs.contains(&anc) { skip = true; break; }
                    if anc == "/" { break; }
                    anc = rel_parent(&anc);
                }
                if !skip {
                    app.emit(Event::file("file.deleted", &root.name, &vpath(root, &r.rel), r.is_dir, r.size));
                }
            }
        }
        st.removed += removed.len();
    }

    // ── moves + adds, applied in depth order so parents exist first ──
    enum Op { Mv(DbRow, Ent), Add(Ent) }
    let mut ops: Vec<(usize, Op)> = vec![];
    for (r, e) in moves { ops.push((depth(&e.rel), Op::Mv(r, e))); }
    for e in adds.drain(..) { ops.push((depth(&e.rel), Op::Add(e))); }
    ops.sort_by_key(|o| o.0);
    if !ops.is_empty() {
        let moved_dir_olds: HashSet<String> = ops.iter().filter_map(|(_, o)| match o { Op::Mv(r, _) if r.is_dir => Some(r.rel.clone()), _ => None }).collect();
        let mut evs = vec![];
        let mut index_ids = vec![];
        let mut mv_count = 0usize;
        let mut add_count = 0usize;
        let cache = std::mem::take(&mut insert_cache);
        app.db.write(|c| -> rusqlite::Result<()> {
            let tx = c.transaction()?;
            let mut ins = Insert { root, cache };
            for (_, op) in &ops {
                match op {
                    Op::Mv(r, e) => {
                        let Some(pid) = ins.parent(&tx, &e.rel)? else { continue };
                        let ext = if e.is_dir { None } else { ext_of(&e.name) };
                        let mime = if e.is_dir { None } else { mime_guess::from_path(&e.name).first_raw().map(|s| s.to_string()) };
                        let res = tx.execute(
                            "UPDATE files SET path=?,name=?,name_lc=?,parent_id=?,size=?,mtime=?,inode=?,mime=?,ext=?,noai=? WHERE id=?",
                            params![e.rel, e.name, e.name.to_lowercase(), pid, e.size, e.mtime, e.inode, mime, ext, e.noai as i64, r.id],
                        );
                        match res {
                            Ok(_) => {
                                tx.execute("UPDATE shares SET path=? WHERE root_name=? AND path=?", params![e.rel, root.name, r.rel])?;
                                if e.is_dir { ins.cache.insert(e.rel.clone(), r.id); }
                                ins.cache.remove(&r.rel);
                                mv_count += 1;
                                // only report the top-most moved entry
                                let mut anc = rel_parent(&r.rel);
                                let mut skip = false;
                                loop {
                                    if moved_dir_olds.contains(&anc) { skip = true; break; }
                                    if anc == "/" { break; }
                                    anc = rel_parent(&anc);
                                }
                                if !skip {
                                    let mut ev = Event::file("file.moved", &root.name, &vpath(root, &e.rel), e.is_dir, e.size);
                                    ev.old_path = Some(vpath(root, &r.rel));
                                    evs.push(ev);
                                }
                            }
                            Err(_) => {
                                // path collision (swap) → fall back to delete + insert
                                tx.execute("DELETE FROM files WHERE id=?", [r.id])?;
                                ins.insert(&tx, e)?;
                            }
                        }
                    }
                    Op::Add(e) => {
                        if let Some(id) = ins.insert(&tx, e)? {
                            add_count += 1;
                            if !e.is_dir && e.size > 0 && ext_of(&e.name).map_or(false, |x| can_extract(&x)) { index_ids.push(id); }
                            if !silent { evs.push(Event::file("file.created", &root.name, &vpath(root, &e.rel), e.is_dir, e.size)); }
                        }
                    }
                }
            }
            for id in index_ids { enqueue_index(&tx, id)?; }
            tx.commit()?;
            Ok(())
        })?;
        st.moved += mv_count;
        st.created += add_count;
        for ev in evs { app.emit(ev); }
    }
    // initial-scan leftovers
    flush_adds(app, root, &mut adds, silent, &mut st, &mut insert_cache)?;

    // ── .stash-noai markers ──
    for d in noai_on { set_noai(app, root, &d, true); }
    for d in noai_off { set_noai(app, root, &d, false); }
    Ok(st)
}

/// Apply/clear the `.stash-noai` flag on a subtree; drops embeddings when turning on.
pub fn set_noai(app: &App, root: &RootInfo, dir_rel: &str, on: bool) {
    let (lo, hi) = below(dir_rel);
    let mut chunk_ids = vec![];
    let _ = app.db.write(|c| -> rusqlite::Result<()> {
        let tx = c.transaction()?;
        if on {
            let mut q = tx.prepare(
                "SELECT ch.id FROM chunks ch JOIN files f ON f.id=ch.file_id WHERE f.root_id=? AND (f.path=? OR (f.path>=? AND f.path<?))",
            )?;
            chunk_ids = q.query_map(params![root.id, dir_rel, lo, hi], |r| r.get::<_, i64>(0))?.flatten().collect();
            drop(q);
            tx.execute(
                "DELETE FROM embeddings WHERE chunk_id IN (SELECT ch.id FROM chunks ch JOIN files f ON f.id=ch.file_id WHERE f.root_id=? AND (f.path=? OR (f.path>=? AND f.path<?)))",
                params![root.id, dir_rel, lo, hi],
            )?;
        }
        tx.execute(
            "UPDATE files SET noai=? WHERE root_id=? AND (path=? OR (path>=? AND path<?))",
            params![on as i64, root.id, dir_rel, lo, hi],
        )?;
        if !on {
            // re-index so embeddings get created again
            tx.execute(
                "UPDATE files SET indexed_at=NULL WHERE root_id=? AND is_dir=0 AND (path>=? AND path<?)",
                params![root.id, lo, hi],
            )?;
            let mut q = tx.prepare("SELECT id,ext FROM files WHERE root_id=? AND is_dir=0 AND path>=? AND path<? AND size>0")?;
            let rows: Vec<(i64, Option<String>)> = q.query_map(params![root.id, lo, hi], |r| Ok((r.get(0)?, r.get(1)?)))?.flatten().collect();
            drop(q);
            for (id, ext) in rows {
                if ext.map_or(false, |e| can_extract(&e)) { enqueue_index(&tx, id)?; }
            }
        }
        tx.commit()?;
        Ok(())
    });
    if on {
        let mut v = app.vec.write();
        for id in chunk_ids { v.remove(id); }
    }
}

pub fn reconcile_all(app: &App) {
    let roots = app.roots.read().clone();
    app.idx.scanning.store(true, Ordering::Relaxed);
    app.idx.scan_files.store(0, Ordering::Relaxed);
    let t = std::time::Instant::now();
    for r in roots {
        match reconcile(app, &r, &[("/".into(), true)]) {
            Ok(s) => tracing::info!("scan {}: +{} ~{} -{} →{}", r.name, s.created, s.updated, s.removed, s.moved),
            Err(e) => tracing::error!("scan {} failed: {e:#}", r.name),
        }
    }
    app.idx.last_scan.store(now(), Ordering::Relaxed);
    app.idx.last_scan_ms.store(t.elapsed().as_millis() as u64, Ordering::Relaxed);
    app.idx.scanning.store(false, Ordering::Relaxed);
}

/// Reconcile just the given directories (used after API writes and by the watcher).
pub fn reconcile_dirs(app: &App, root: &RootInfo, dirs: &[String]) {
    let starts: Vec<(String, bool)> = dirs.iter().map(|d| (d.clone(), false)).collect();
    if let Err(e) = reconcile(app, root, &starts) { tracing::warn!("reconcile failed: {e:#}"); }
}

pub fn start_watcher(app: App) {
    use notify::{RecursiveMode, Watcher};
    let (tx, rx) = std::sync::mpsc::channel::<notify::Result<notify::Event>>();
    let mut watcher = match notify::recommended_watcher(move |res| { let _ = tx.send(res); }) {
        Ok(w) => w,
        Err(e) => { tracing::warn!("watcher unavailable: {e}"); return; }
    };
    for r in app.roots.read().iter() {
        if let Err(e) = watcher.watch(&r.path, RecursiveMode::Recursive) {
            tracing::warn!("cannot watch {}: {e} (relying on periodic reconcile)", r.name);
        }
    }
    std::thread::Builder::new().name("watcher".into()).spawn(move || {
        let _keep = watcher;
        let mut dirty: HashSet<(i64, String)> = HashSet::new();
        loop {
            match rx.recv_timeout(Duration::from_millis(600)) {
                Ok(Ok(ev)) => {
                    for p in ev.paths {
                        let roots = app.roots.read().clone();
                        for r in roots {
                            if let Ok(suffix) = p.strip_prefix(&r.path) {
                                let rel = format!("/{}", suffix.to_string_lossy());
                                if suffix.components().any(|c| {
                                    let s = c.as_os_str().to_string_lossy();
                                    s.starts_with(".stash-trash") || s.starts_with(".stash-tmp") || s == ".DS_Store"
                                }) { continue; }
                                dirty.insert((r.id, rel_parent(&rel)));
                                // a removed/changed directory itself also needs its own diff
                                if suffix.as_os_str().is_empty() { dirty.insert((r.id, "/".into())); }
                            }
                        }
                    }
                }
                Ok(Err(_)) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    if dirty.is_empty() { continue; }
                    let batch: Vec<(i64, String)> = dirty.drain().collect();
                    let mut by_root: HashMap<i64, Vec<String>> = HashMap::new();
                    for (rid, d) in batch { by_root.entry(rid).or_default().push(d); }
                    for (rid, dirs) in by_root {
                        if let Some(r) = app.root_by_id(rid) { reconcile_dirs(&app, &r, &dirs); }
                    }
                }
                Err(_) => break,
            }
        }
    }).ok();
}
