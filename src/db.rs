use anyhow::Result;
use parking_lot::Mutex;
use rusqlite::{Connection, OpenFlags};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

pub struct Db {
    writer: Mutex<Connection>,
    readers: Vec<Mutex<Connection>>,
    next: AtomicUsize,
}

fn pragmas(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch(
        "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON;
         PRAGMA mmap_size=268435456; PRAGMA cache_size=-8000; PRAGMA busy_timeout=5000;
         PRAGMA temp_store=MEMORY;",
    )
}

impl Db {
    pub fn open(path: &Path) -> Result<Db> {
        let w = Connection::open(path)?;
        pragmas(&w)?;
        migrate(&w)?;
        // links whose creator was deleted before shares were removed with their owner would otherwise stay live forever
        w.execute("DELETE FROM shares WHERE created_by NOT IN (SELECT id FROM users)", [])?;
        let mut readers = vec![];
        for _ in 0..4 {
            let r = Connection::open_with_flags(
                path,
                OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )?;
            r.execute_batch("PRAGMA mmap_size=268435456; PRAGMA cache_size=-8000; PRAGMA busy_timeout=5000;")?;
            readers.push(Mutex::new(r));
        }
        Ok(Db { writer: Mutex::new(w), readers, next: AtomicUsize::new(0) })
    }

    pub fn write<T, E: From<rusqlite::Error>>(&self, f: impl FnOnce(&mut Connection) -> Result<T, E>) -> Result<T, E> {
        let mut g = self.writer.lock();
        f(&mut g)
    }

    pub fn read<T, E: From<rusqlite::Error>>(&self, f: impl FnOnce(&Connection) -> Result<T, E>) -> Result<T, E> {
        let n = self.readers.len();
        let start = self.next.fetch_add(1, Ordering::Relaxed);
        for i in 0..n {
            if let Some(g) = self.readers[(start + i) % n].try_lock() {
                return f(&g);
            }
        }
        let g = self.readers[start % n].lock();
        f(&g)
    }
}

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS roots(
  id INTEGER PRIMARY KEY, path TEXT NOT NULL UNIQUE, name TEXT NOT NULL UNIQUE, read_only INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS files(
  id INTEGER PRIMARY KEY,
  root_id INTEGER NOT NULL REFERENCES roots(id) ON DELETE CASCADE,
  path TEXT NOT NULL, parent_id INTEGER, name TEXT NOT NULL, name_lc TEXT NOT NULL,
  is_dir INTEGER NOT NULL, size INTEGER NOT NULL DEFAULT 0, mtime INTEGER NOT NULL DEFAULT 0,
  inode INTEGER NOT NULL DEFAULT 0, mime TEXT, ext TEXT, hash TEXT, indexed_at INTEGER,
  noai INTEGER NOT NULL DEFAULT 0);
CREATE UNIQUE INDEX IF NOT EXISTS files_path ON files(root_id, path);
CREATE INDEX IF NOT EXISTS files_parent_name ON files(parent_id, is_dir DESC, name_lc, id);
CREATE INDEX IF NOT EXISTS files_parent_mtime ON files(parent_id, is_dir DESC, mtime, id);
CREATE INDEX IF NOT EXISTS files_parent_size ON files(parent_id, is_dir DESC, size, id);
CREATE INDEX IF NOT EXISTS files_mtime ON files(mtime) WHERE is_dir=0;
CREATE INDEX IF NOT EXISTS files_indexed ON files(id) WHERE indexed_at IS NOT NULL;

CREATE VIRTUAL TABLE IF NOT EXISTS names_fts USING fts5(name, path, tokenize='trigram', content='', contentless_delete=1);
CREATE TRIGGER IF NOT EXISTS files_ai AFTER INSERT ON files BEGIN
  INSERT INTO names_fts(rowid,name,path) VALUES(new.id,new.name,new.path); END;
CREATE TRIGGER IF NOT EXISTS files_ad AFTER DELETE ON files BEGIN
  DELETE FROM names_fts WHERE rowid=old.id; END;
CREATE TRIGGER IF NOT EXISTS files_au AFTER UPDATE OF name, path ON files BEGIN
  DELETE FROM names_fts WHERE rowid=old.id;
  INSERT INTO names_fts(rowid,name,path) VALUES(new.id,new.name,new.path); END;

CREATE TABLE IF NOT EXISTS chunks(
  id INTEGER PRIMARY KEY, file_id INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
  ord INTEGER NOT NULL, text TEXT NOT NULL, content_hash TEXT NOT NULL, loc TEXT);
CREATE INDEX IF NOT EXISTS chunks_file ON chunks(file_id, ord);
CREATE VIRTUAL TABLE IF NOT EXISTS chunks_fts USING fts5(text, content='chunks', content_rowid='id', tokenize='porter unicode61 remove_diacritics 2');
CREATE TRIGGER IF NOT EXISTS chunks_ai AFTER INSERT ON chunks BEGIN
  INSERT INTO chunks_fts(rowid,text) VALUES(new.id,new.text); END;
CREATE TRIGGER IF NOT EXISTS chunks_ad AFTER DELETE ON chunks BEGIN
  INSERT INTO chunks_fts(chunks_fts,rowid,text) VALUES('delete',old.id,old.text); END;
CREATE TABLE IF NOT EXISTS embeddings(
  chunk_id INTEGER PRIMARY KEY REFERENCES chunks(id) ON DELETE CASCADE, vector BLOB NOT NULL);

CREATE TABLE IF NOT EXISTS users(
  id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE COLLATE NOCASE, pw_hash TEXT NOT NULL,
  role TEXT NOT NULL DEFAULT 'user', totp_secret TEXT, totp_enabled INTEGER NOT NULL DEFAULT 0,
  disabled INTEGER NOT NULL DEFAULT 0, created_at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS sessions(
  id TEXT PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  csrf TEXT NOT NULL, created_at INTEGER NOT NULL, expires_at INTEGER NOT NULL, last_seen INTEGER NOT NULL,
  ip TEXT, ua TEXT);
CREATE TABLE IF NOT EXISTS passkeys(
  id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  cred_id TEXT NOT NULL UNIQUE, pubkey BLOB NOT NULL, sign_count INTEGER NOT NULL DEFAULT 0,
  name TEXT NOT NULL, transports TEXT NOT NULL DEFAULT '[]', backed_up INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL, last_used_at INTEGER);
CREATE INDEX IF NOT EXISTS passkeys_user ON passkeys(user_id);
CREATE TABLE IF NOT EXISTS refresh_tokens(
  id INTEGER PRIMARY KEY, family TEXT NOT NULL, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  hash TEXT NOT NULL UNIQUE, created_at INTEGER NOT NULL, expires_at INTEGER NOT NULL, family_expires_at INTEGER NOT NULL,
  used_at INTEGER, ip TEXT, ua TEXT);
CREATE INDEX IF NOT EXISTS refresh_family ON refresh_tokens(family);
CREATE INDEX IF NOT EXISTS refresh_user ON refresh_tokens(user_id);
CREATE TABLE IF NOT EXISTS access_tokens(
  hash TEXT PRIMARY KEY, family TEXT NOT NULL, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  expires_at INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS access_family ON access_tokens(family);
CREATE TABLE IF NOT EXISTS grants(
  id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  root_id INTEGER NOT NULL, root_name TEXT NOT NULL, path_prefix TEXT NOT NULL, level TEXT NOT NULL,
  UNIQUE(user_id, root_name, path_prefix));
CREATE TABLE IF NOT EXISTS user_shares(
  id INTEGER PRIMARY KEY, owner_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  grantee_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  root_name TEXT NOT NULL, path TEXT NOT NULL, level TEXT NOT NULL, created_at INTEGER NOT NULL,
  UNIQUE(grantee_id, root_name, path));
CREATE INDEX IF NOT EXISTS user_shares_owner ON user_shares(owner_id);
CREATE TABLE IF NOT EXISTS shares(
  id INTEGER PRIMARY KEY, root_id INTEGER NOT NULL, root_name TEXT NOT NULL, path TEXT NOT NULL,
  token TEXT NOT NULL UNIQUE, mode TEXT NOT NULL DEFAULT 'view', pw_hash TEXT, expires_at INTEGER,
  max_downloads INTEGER, downloads INTEGER NOT NULL DEFAULT 0, views INTEGER NOT NULL DEFAULT 0,
  last_viewed_at INTEGER, created_by INTEGER NOT NULL, created_at INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS shares_path ON shares(root_name, path);
CREATE TABLE IF NOT EXISTS api_tokens(
  id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  name TEXT NOT NULL, hash TEXT NOT NULL UNIQUE, prefix TEXT NOT NULL, scopes TEXT NOT NULL DEFAULT 'read',
  path_prefixes TEXT NOT NULL DEFAULT '[]', created_at INTEGER NOT NULL, last_used_at INTEGER, revoked_at INTEGER);
CREATE TABLE IF NOT EXISTS webhooks(
  id INTEGER PRIMARY KEY, url TEXT NOT NULL, secret TEXT NOT NULL, events TEXT NOT NULL DEFAULT '[]',
  path_prefix TEXT, glob TEXT, enabled INTEGER NOT NULL DEFAULT 1, created_at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS deliveries(
  id INTEGER PRIMARY KEY, webhook_id INTEGER NOT NULL REFERENCES webhooks(id) ON DELETE CASCADE,
  event TEXT NOT NULL, payload TEXT NOT NULL, status TEXT NOT NULL DEFAULT 'pending',
  attempts INTEGER NOT NULL DEFAULT 0, last_error TEXT, response_code INTEGER, at INTEGER NOT NULL, next_at INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS deliveries_due ON deliveries(status, next_at);
CREATE TABLE IF NOT EXISTS jobs(
  id INTEGER PRIMARY KEY, kind TEXT NOT NULL, payload TEXT NOT NULL, state TEXT NOT NULL DEFAULT 'pending',
  attempts INTEGER NOT NULL DEFAULT 0, run_at INTEGER NOT NULL DEFAULT 0, UNIQUE(kind, payload));
CREATE INDEX IF NOT EXISTS jobs_pending ON jobs(state, run_at, id);
CREATE TABLE IF NOT EXISTS trash(
  id INTEGER PRIMARY KEY, root_id INTEGER NOT NULL, root_name TEXT NOT NULL, orig_path TEXT NOT NULL,
  trash_rel TEXT NOT NULL, name TEXT NOT NULL, is_dir INTEGER NOT NULL, size INTEGER NOT NULL DEFAULT 0,
  trashed_at INTEGER NOT NULL, trashed_by INTEGER);
CREATE TABLE IF NOT EXISTS audit(
  id INTEGER PRIMARY KEY, at INTEGER NOT NULL, user TEXT, action TEXT NOT NULL, target TEXT, ip TEXT, detail TEXT);
CREATE INDEX IF NOT EXISTS audit_at ON audit(at);
CREATE TABLE IF NOT EXISTS settings(key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS uploads(
  id TEXT PRIMARY KEY, user_id INTEGER NOT NULL, root_id INTEGER NOT NULL, path TEXT NOT NULL,
  size INTEGER NOT NULL, offset INTEGER NOT NULL DEFAULT 0, overwrite INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL);
"#;

fn migrate(c: &Connection) -> Result<()> {
    c.execute_batch(SCHEMA)?;
    Ok(())
}

/// Tables that cannot be rebuilt from the filesystem (backed up by `stash backup`).
pub const DURABLE_TABLES: &[&str] =
    &["meta", "users", "passkeys", "grants", "user_shares", "shares", "api_tokens", "webhooks", "settings", "trash", "audit"];

pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
