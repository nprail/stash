use crate::config::Config;
use crate::db::{now, Db};
use crate::embedder::VecIndex;
use axum::extract::FromRequestParts;
use axum::http::{request::Parts, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use parking_lot::{Mutex, RwLock};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64};
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::mpsc;

// ───────────────────────── errors ─────────────────────────

#[derive(Debug)]
pub struct ApiError(pub StatusCode, pub &'static str, pub String);
pub type R<T> = Result<T, ApiError>;

impl ApiError {
    pub fn bad(m: impl Into<String>) -> Self { ApiError(StatusCode::BAD_REQUEST, "bad_request", m.into()) }
    pub fn unauthorized(m: impl Into<String>) -> Self { ApiError(StatusCode::UNAUTHORIZED, "unauthorized", m.into()) }
    pub fn forbidden(m: impl Into<String>) -> Self { ApiError(StatusCode::FORBIDDEN, "forbidden", m.into()) }
    pub fn not_found(m: impl Into<String>) -> Self { ApiError(StatusCode::NOT_FOUND, "not_found", m.into()) }
    pub fn conflict(m: impl Into<String>) -> Self { ApiError(StatusCode::CONFLICT, "conflict", m.into()) }
    pub fn gone(m: impl Into<String>) -> Self { ApiError(StatusCode::GONE, "gone", m.into()) }
    pub fn too_many(m: impl Into<String>) -> Self { ApiError(StatusCode::TOO_MANY_REQUESTS, "rate_limited", m.into()) }
    pub fn internal(m: impl Into<String>) -> Self { ApiError(StatusCode::INTERNAL_SERVER_ERROR, "internal", m.into()) }
}
impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error": self.1, "message": self.2}))).into_response()
    }
}
impl From<rusqlite::Error> for ApiError {
    fn from(e: rusqlite::Error) -> Self {
        match e {
            rusqlite::Error::QueryReturnedNoRows => ApiError::not_found("not found"),
            e => {
                tracing::error!("db error: {e}");
                ApiError::internal("database error")
            }
        }
    }
}
impl From<std::io::Error> for ApiError {
    fn from(e: std::io::Error) -> Self {
        use std::io::ErrorKind::*;
        match e.kind() {
            NotFound => ApiError::not_found("not found"),
            PermissionDenied => ApiError::forbidden("permission denied by filesystem"),
            AlreadyExists => ApiError::conflict("already exists"),
            _ => ApiError::internal(format!("io error: {e}")),
        }
    }
}
impl From<anyhow::Error> for ApiError {
    fn from(e: anyhow::Error) -> Self {
        tracing::error!("error: {e:#}");
        ApiError::internal(format!("{e}"))
    }
}

// ───────────────────────── roots / state ─────────────────────────

#[derive(Debug, Clone, Serialize)]
pub struct RootInfo {
    pub id: i64,
    pub name: String,
    pub path: PathBuf, // canonical
    pub read_only: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    pub provider: String,
    pub endpoint: Option<String>,
    pub model: Option<String>,
    pub local_only: bool,
    pub api_key: Option<String>,
    pub semantic: bool,
    pub load_threshold: f64,
}

#[derive(Clone, Serialize)]
pub struct Event {
    pub kind: String,
    pub root: String,
    pub path: String,
    pub old_path: Option<String>,
    pub is_dir: bool,
    pub size: i64,
    pub data: Value,
}

impl Event {
    pub fn file(kind: &str, root: &str, path: &str, is_dir: bool, size: i64) -> Event {
        Event { kind: kind.into(), root: root.into(), path: path.into(), old_path: None, is_dir, size, data: Value::Null }
    }
}

#[derive(Default)]
pub struct IndexCtl {
    pub paused: AtomicBool,
    pub paused_by_load: AtomicBool,
    pub scanning: AtomicBool,
    pub last_scan: AtomicI64,
    pub last_scan_ms: AtomicU64,
    pub scan_files: AtomicU64,
    pub processed: AtomicU64,
    pub failed: AtomicU64,
    pub active_jobs: AtomicU64,
    pub recent: Mutex<VecDeque<(Instant, u32)>>, // (when, chunks embedded)
    pub completed_flag: AtomicBool,
}

pub struct Inner {
    pub cfg: Config,
    pub db: Db,
    pub roots: RwLock<Vec<RootInfo>>,
    pub settings: RwLock<Settings>,
    pub ev_tx: mpsc::UnboundedSender<Event>,
    pub idx: IndexCtl,
    pub vec: RwLock<VecIndex>,
    pub limiter: Mutex<HashMap<String, (u32, Instant)>>,
    pub secret: Vec<u8>,
    pub config_dir: PathBuf,
    pub http: reqwest::Client,
    pub started: Instant,
    pub scan_lock: Mutex<()>,
}
pub type App = Arc<Inner>;

impl Inner {
    pub async fn rd<T: Send + 'static>(
        self: &Arc<Self>,
        f: impl FnOnce(&Connection) -> R<T> + Send + 'static,
    ) -> R<T> {
        let a = self.clone();
        tokio::task::spawn_blocking(move || a.db.read(f))
            .await
            .map_err(|e| ApiError::internal(format!("join: {e}")))?
    }
    pub async fn wr<T: Send + 'static>(
        self: &Arc<Self>,
        f: impl FnOnce(&mut Connection) -> R<T> + Send + 'static,
    ) -> R<T> {
        let a = self.clone();
        tokio::task::spawn_blocking(move || a.db.write(f))
            .await
            .map_err(|e| ApiError::internal(format!("join: {e}")))?
    }
    pub fn emit(&self, e: Event) { let _ = self.ev_tx.send(e); }

    pub fn root_by_name(&self, name: &str) -> Option<RootInfo> {
        self.roots.read().iter().find(|r| r.name == name).cloned()
    }
    pub fn root_by_id(&self, id: i64) -> Option<RootInfo> {
        self.roots.read().iter().find(|r| r.id == id).cloned()
    }

    pub fn audit(&self, user: &str, action: &str, target: &str, ip: &str, detail: &str) {
        let (u, a, t, i, d) = (user.to_string(), action.to_string(), target.to_string(), ip.to_string(), detail.to_string());
        let _ = self.db.write(|c| -> Result<(), rusqlite::Error> {
            c.execute(
                "INSERT INTO audit(at,user,action,target,ip,detail) VALUES(?,?,?,?,?,?)",
                rusqlite::params![now(), u, a, t, i, d],
            )?;
            Ok(())
        });
    }

    /// Simple fixed-window rate limiter. Returns Err if over limit.
    pub fn rate_limit(&self, key: &str, max: u32, window_secs: u64) -> R<()> {
        let mut m = self.limiter.lock();
        let now_i = Instant::now();
        if m.len() > 10_000 {
            m.retain(|_, (_, t)| now_i.duration_since(*t).as_secs() < window_secs);
        }
        let e = m.entry(key.to_string()).or_insert((0, now_i));
        if now_i.duration_since(e.1).as_secs() >= window_secs {
            *e = (0, now_i);
        }
        e.0 += 1;
        if e.0 > max {
            return Err(ApiError::too_many("too many attempts, try again later"));
        }
        Ok(())
    }

    pub fn secure_cookie_attr(&self) -> &'static str {
        if self.cfg.server.secure_cookies { "; Secure" } else { "" }
    }
}

pub fn sha256_hex(s: &str) -> String {
    hex::encode(Sha256::digest(s.as_bytes()))
}
pub fn rand_token(bytes: usize) -> String {
    use rand::RngCore;
    let mut b = vec![0u8; bytes];
    rand::rngs::OsRng.fill_bytes(&mut b);
    hex::encode(b)
}
/// base62 token with ≥ 128 bits of entropy
pub fn rand_base62(len: usize) -> String {
    use rand::Rng;
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let mut rng = rand::rngs::OsRng;
    (0..len).map(|_| A[rng.gen_range(0..A.len())] as char).collect()
}

// ───────────────────────── permissions ─────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Level { None, Read, Write }

impl Level {
    pub fn parse(s: &str) -> Level {
        match s { "write" => Level::Write, "read" => Level::Read, _ => Level::None }
    }
    pub fn as_str(&self) -> &'static str {
        match self { Level::None => "none", Level::Read => "read", Level::Write => "write" }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role { Admin, User, Guest }
impl Role {
    pub fn parse(s: &str) -> Role {
        match s { "admin" => Role::Admin, "guest" => Role::Guest, _ => Role::User }
    }
}

#[derive(Debug, Clone)]
pub struct Grant { pub root_name: String, pub prefix: String, pub level: Level }

#[derive(Debug, Clone)]
pub struct TokenScope { pub write: bool, pub prefixes: Vec<String>, pub id: i64 }

#[derive(Debug, Clone)]
pub struct Principal {
    pub user_id: i64,
    pub name: String,
    pub role: Role,
    pub grants: Arc<Vec<Grant>>,
    pub token: Option<TokenScope>,
    pub ip: String,
}

/// `path` is within `prefix` (both normalized, '/'-separated, prefix "/" matches all)
pub fn within(prefix: &str, path: &str) -> bool {
    prefix == "/" || path == prefix || path.starts_with(&format!("{}/", prefix.trim_end_matches('/')))
}

pub fn vpath(root: &RootInfo, rel: &str) -> String {
    if rel == "/" { format!("/{}", root.name) } else { format!("/{}{}", root.name, rel) }
}

impl Principal {
    pub fn is_admin(&self) -> bool { self.role == Role::Admin && self.token.is_none() }

    pub fn level(&self, root: &RootInfo, rel: &str) -> Level {
        let mut lvl = if self.role == Role::Admin {
            Level::Write
        } else {
            let mut best: Option<(usize, Level)> = None;
            for g in self.grants.iter() {
                if g.root_name == root.name && within(&g.prefix, rel) {
                    let l = g.prefix.len();
                    if best.map_or(true, |(bl, _)| l >= bl) {
                        best = Some((l, g.level));
                    }
                }
            }
            best.map(|b| b.1).unwrap_or(Level::None)
        };
        if root.read_only && lvl == Level::Write { lvl = Level::Read; }
        if let Some(t) = &self.token {
            if !t.prefixes.is_empty() {
                let v = vpath(root, rel);
                if !t.prefixes.iter().any(|p| within(p, &v)) { return Level::None; }
            }
            if !t.write && lvl == Level::Write { lvl = Level::Read; }
        }
        lvl
    }

    /// Can see the directory only as a stepping stone to a deeper grant.
    pub fn can_traverse(&self, root: &RootInfo, rel: &str) -> bool {
        if self.role == Role::Admin && self.token.is_none() { return true; }
        let here = vpath(root, rel);
        let deeper = |gp: &str| within(rel, gp) && gp != rel;
        let grant_ok = self.role == Role::Admin
            || self.grants.iter().any(|g| g.root_name == root.name && g.level != Level::None && deeper(&g.prefix));
        let token_ok = match &self.token {
            Some(t) if !t.prefixes.is_empty() => t.prefixes.iter().any(|p| within(&here, p)),
            _ => true,
        };
        grant_ok && token_ok
    }

    pub fn visible(&self, root: &RootInfo, rel: &str) -> bool {
        self.level(root, rel) >= Level::Read || self.can_traverse(root, rel)
    }
}

// ───────────────────────── path helpers ─────────────────────────

pub fn normalize_vpath(p: &str) -> R<Vec<String>> {
    let mut out = vec![];
    for c in p.split('/') {
        if c.is_empty() || c == "." { continue; }
        if c == ".." || c.contains('\0') || c.contains('\\') {
            return Err(ApiError::bad("invalid path"));
        }
        out.push(c.to_string());
    }
    Ok(out)
}

/// Resolve virtual path ("/NAS/Documents/x") → (root, rel "/Documents/x"). None for "/" (drive list).
pub fn split_vpath(app: &App, p: &str) -> R<Option<(RootInfo, String)>> {
    let comps = normalize_vpath(p)?;
    if comps.is_empty() { return Ok(None); }
    let root = app.root_by_name(&comps[0]).ok_or_else(|| ApiError::not_found("no such drive"))?;
    if comps[1..].iter().any(|c| c.starts_with(".stash-trash") || c.starts_with(".stash-tmp")) {
        return Err(ApiError::forbidden("reserved name"));
    }
    let rel = if comps.len() == 1 { "/".to_string() } else { format!("/{}", comps[1..].join("/")) };
    Ok(Some((root, rel)))
}

pub fn split_vpath_req(app: &App, p: &str) -> R<(RootInfo, String)> {
    split_vpath(app, p)?.ok_or_else(|| ApiError::bad("path required"))
}

/// Map a root-relative path to a real filesystem path, enforcing the root jail.
pub fn real_path(root: &RootInfo, rel: &str, must_exist: bool) -> R<PathBuf> {
    let mut p = root.path.clone();
    let comps: Vec<&str> = rel.split('/').filter(|c| !c.is_empty()).collect();
    for c in &comps {
        if *c == ".." || *c == "." || c.contains('\0') { return Err(ApiError::bad("invalid path")); }
        p.push(c);
    }
    match std::fs::canonicalize(&p) {
        Ok(cp) => {
            if !cp.starts_with(&root.path) { return Err(ApiError::forbidden("path escapes root")); }
            Ok(cp)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && !must_exist => {
            let parent = p.parent().ok_or_else(|| ApiError::bad("invalid path"))?;
            let cp = std::fs::canonicalize(parent)?;
            if !cp.starts_with(&root.path) { return Err(ApiError::forbidden("path escapes root")); }
            Ok(cp.join(p.file_name().ok_or_else(|| ApiError::bad("invalid path"))?))
        }
        Err(e) => Err(e.into()),
    }
}

/// Like `real_path`, but the last component is not dereferenced: if it is a symlink the link itself is addressed,
/// never its target. Use it for delete, rename and move, which must act on the entry the user named.
pub fn real_leaf(root: &RootInfo, rel: &str) -> R<PathBuf> {
    let name = rel_name(rel);
    if name.is_empty() || name == ".." || name == "." || name.contains('\0') { return Err(ApiError::bad("invalid path")); }
    let p = real_path(root, &rel_parent(rel), true)?.join(name);
    std::fs::symlink_metadata(&p)?;
    Ok(p)
}

/// Bounds `[lo, hi)` that select every stored path strictly below `dir`. Unlike `LIKE 'dir/%'` this is exact:
/// case-sensitive, with no wildcard characters to escape, and it can use the `(root_id, path)` index.
pub fn below(dir: &str) -> (String, String) {
    if dir == "/" { return ("/\u{1}".into(), "0".into()); }
    let base = dir.trim_end_matches('/');
    (format!("{base}/"), format!("{base}0")) // '0' is the character right after '/'
}

pub fn rel_join(dir: &str, name: &str) -> String {
    if dir == "/" { format!("/{name}") } else { format!("{dir}/{name}") }
}
pub fn rel_parent(rel: &str) -> String {
    match rel.rfind('/') { Some(0) | None => "/".into(), Some(i) => rel[..i].to_string() }
}
pub fn rel_name(rel: &str) -> &str { rel.rsplit('/').next().unwrap_or("") }

pub fn valid_name(n: &str) -> R<()> {
    if n.is_empty() || n == "." || n == ".." || n.contains('/') || n.contains('\\') || n.contains('\0') || n.len() > 255 {
        return Err(ApiError::bad("invalid file name"));
    }
    if n.starts_with(".stash-trash") || n.starts_with(".stash-tmp") {
        return Err(ApiError::bad("reserved file name"));
    }
    Ok(())
}

#[allow(dead_code)]
pub fn path_components(p: &Path) -> Vec<String> {
    p.components().filter_map(|c| match c { Component::Normal(s) => Some(s.to_string_lossy().into_owned()), _ => None }).collect()
}

// ───────────────────────── auth extractor ─────────────────────────

pub fn cookie_value(parts: &Parts, name: &str) -> Option<String> {
    let h = parts.headers.get(axum::http::header::COOKIE)?.to_str().ok()?;
    for kv in h.split(';') {
        let kv = kv.trim();
        if let Some((k, v)) = kv.split_once('=') {
            if k == name { return Some(v.to_string()); }
        }
    }
    None
}

// ── client address, honouring a reverse proxy we have been told to trust ──

#[derive(Clone, Debug, PartialEq)]
pub struct Cidr { addr: std::net::IpAddr, bits: u8 }

impl Cidr {
    fn contains(&self, ip: std::net::IpAddr) -> bool {
        use std::net::IpAddr::*;
        match (self.addr, ip) {
            (V4(a), V4(b)) => prefix_eq(&a.octets(), &b.octets(), self.bits),
            (V6(a), V6(b)) => prefix_eq(&a.octets(), &b.octets(), self.bits),
            (V6(a), V4(b)) => a.to_ipv4_mapped().map_or(false, |m| Cidr { addr: V4(m), bits: self.bits.saturating_sub(96) }.contains(V4(b))),
            _ => false,
        }
    }
}

fn prefix_eq(a: &[u8], b: &[u8], bits: u8) -> bool {
    let full = (bits / 8) as usize;
    if a[..full] != b[..full] { return false; }
    let rem = bits % 8;
    rem == 0 || (a[full] ^ b[full]) >> (8 - rem) == 0
}

/// Parse a proxy list: addresses ("10.0.0.5"), ranges ("172.16.0.0/12", "fd00::/8") and the keyword
/// "private" (loopback, RFC 1918, link-local and unique-local addresses).
pub fn parse_trusted_proxies(items: &[String]) -> Result<Vec<Cidr>, String> {
    let mut out = vec![];
    for raw in items.iter().flat_map(|s| s.split(',')).map(str::trim).filter(|s| !s.is_empty()) {
        if raw.eq_ignore_ascii_case("private") {
            for c in ["127.0.0.0/8", "10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16", "169.254.0.0/16", "::1/128", "fc00::/7", "fe80::/10"] {
                out.push(parse_cidr(c)?);
            }
        } else {
            out.push(parse_cidr(raw)?);
        }
    }
    Ok(out)
}

fn parse_cidr(s: &str) -> Result<Cidr, String> {
    let (a, b) = s.split_once('/').map_or((s, None), |(a, b)| (a, Some(b)));
    let addr: std::net::IpAddr = a.parse().map_err(|_| format!("“{s}” is not an IP address or CIDR range"))?;
    let max = if addr.is_ipv4() { 32 } else { 128 };
    let bits = match b { None => max, Some(b) => b.parse::<u8>().ok().filter(|n| *n <= max).ok_or_else(|| format!("“{s}” has an invalid prefix length"))? };
    Ok(Cidr { addr, bits })
}

static TRUSTED_PROXIES: std::sync::OnceLock<Vec<Cidr>> = std::sync::OnceLock::new();

pub fn set_trusted_proxies(list: Vec<Cidr>) { let _ = TRUSTED_PROXIES.set(list); }

fn is_trusted(ip: std::net::IpAddr) -> bool { TRUSTED_PROXIES.get().map_or(false, |l| l.iter().any(|c| c.contains(ip))) }

fn parse_forwarded_ip(s: &str) -> Option<std::net::IpAddr> {
    let s = s.trim().trim_matches('"');
    if let Ok(ip) = s.parse() { return Some(ip); }
    if let Some(rest) = s.strip_prefix('[') { return rest.split(']').next()?.parse().ok(); } // [v6]:port
    s.rsplit_once(':').and_then(|(h, _)| h.parse().ok())                                     // v4:port
}

/// The caller's address. It is the TCP peer, unless that peer is a configured trusted proxy, in which case
/// the address is read from `X-Forwarded-For` (walking from the right and skipping further trusted proxies,
/// so a client cannot forge its own address by sending the header itself), falling back to `X-Real-IP`.
pub fn client_ip(parts: &Parts) -> String {
    let Some(peer) = parts.extensions.get::<axum::extract::ConnectInfo<std::net::SocketAddr>>().map(|c| c.0.ip()) else { return "unknown".into() };
    resolve_client_ip(peer, &parts.headers).to_string()
}

fn resolve_client_ip(peer: std::net::IpAddr, headers: &axum::http::HeaderMap) -> std::net::IpAddr {
    if !is_trusted(peer) { return peer; }
    let chain: Vec<&str> = headers.get_all("x-forwarded-for").iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(',')).collect();
    for entry in chain.iter().rev() {
        match parse_forwarded_ip(entry) {
            Some(ip) if is_trusted(ip) => continue,
            Some(ip) => return ip,
            None => return peer, // garbage in the header: don't guess
        }
    }
    headers.get("x-real-ip").and_then(|v| v.to_str().ok()).and_then(parse_forwarded_ip).filter(|ip| !is_trusted(*ip)).unwrap_or(peer)
}

#[cfg(test)]
mod proxy_tests {
    use super::*;
    use axum::http::HeaderMap;
    fn h(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut m = HeaderMap::new();
        for (k, v) in pairs { m.append(*k, v.parse().unwrap()); }
        m
    }
    fn ip(s: &str) -> std::net::IpAddr { s.parse().unwrap() }

    #[test]
    fn cidr_matching() {
        let l = parse_trusted_proxies(&["10.1.0.0/16".into(), "192.168.1.5".into(), "fd00::/8".into()]).unwrap();
        let t = |s: &str| l.iter().any(|c| c.contains(ip(s)));
        assert!(t("10.1.200.3") && !t("10.2.0.1") && t("192.168.1.5") && !t("192.168.1.6") && t("fd12::1") && !t("fe80::1"));
        assert!(parse_trusted_proxies(&["nonsense".into()]).is_err());
        assert!(parse_trusted_proxies(&["10.0.0.0/40".into()]).is_err());
        assert_eq!(parse_trusted_proxies(&["private".into()]).unwrap().len(), 8);
        assert_eq!(parse_trusted_proxies(&["10.0.0.1, 10.0.0.2".into()]).unwrap().len(), 2);
    }

    #[test]
    fn forwarded_header_is_only_trusted_from_trusted_peers() {
        // OnceLock is process-wide, so every assertion about trust lives in this one test.
        set_trusted_proxies(parse_trusted_proxies(&["172.17.0.0/16".into(), "10.0.0.7".into()]).unwrap());
        // untrusted peer: header ignored (a client cannot spoof its address)
        assert_eq!(resolve_client_ip(ip("203.0.113.9"), &h(&[("x-forwarded-for", "1.2.3.4")])), ip("203.0.113.9"));
        // trusted peer: use the forwarded client
        assert_eq!(resolve_client_ip(ip("172.17.0.1"), &h(&[("x-forwarded-for", "198.51.100.4")])), ip("198.51.100.4"));
        // a client-supplied fake at the left is ignored; the entry our proxy appended wins
        assert_eq!(resolve_client_ip(ip("172.17.0.1"), &h(&[("x-forwarded-for", "9.9.9.9, 198.51.100.4")])), ip("198.51.100.4"));
        // chains of trusted proxies are skipped from the right
        assert_eq!(resolve_client_ip(ip("172.17.0.1"), &h(&[("x-forwarded-for", "198.51.100.4, 10.0.0.7")])), ip("198.51.100.4"));
        // multiple header lines, ports and IPv6
        assert_eq!(resolve_client_ip(ip("172.17.0.1"), &h(&[("x-forwarded-for", "1.1.1.1"), ("x-forwarded-for", "198.51.100.4:5555")])), ip("198.51.100.4"));
        assert_eq!(resolve_client_ip(ip("172.17.0.1"), &h(&[("x-forwarded-for", "[2001:db8::1]:443")])), ip("2001:db8::1"));
        // garbage falls back to the peer; X-Real-IP is the fallback when there is no X-Forwarded-For
        assert_eq!(resolve_client_ip(ip("172.17.0.1"), &h(&[("x-forwarded-for", "not-an-ip")])), ip("172.17.0.1"));
        assert_eq!(resolve_client_ip(ip("172.17.0.1"), &h(&[("x-real-ip", "198.51.100.77")])), ip("198.51.100.77"));
        // trusted peer but no headers at all
        assert_eq!(resolve_client_ip(ip("172.17.0.1"), &h(&[])), ip("172.17.0.1"));
    }
}

pub struct Auth(pub Principal);
pub struct SessionAuth(pub Principal, pub String); // cookie session + csrf token

/// The admin-assigned grants only (what a person has in their own right, as opposed to what others shared with them).
pub fn load_base_grants(c: &Connection, uid: i64) -> rusqlite::Result<Vec<Grant>> {
    let mut st = c.prepare("SELECT root_name, path_prefix, level FROM grants WHERE user_id=?")?;
    let rows = st.query_map([uid], |r| {
        Ok(Grant { root_name: r.get(0)?, prefix: r.get(1)?, level: Level::parse(&r.get::<_, String>(2)?) })
    })?;
    rows.collect()
}

/// Longest matching prefix wins, as in `Principal::level` (an explicit `none` is a real answer).
pub fn grant_level(grants: &[Grant], root_name: &str, rel: &str) -> Level {
    let mut best: Option<(usize, Level)> = None;
    for g in grants {
        if g.root_name == root_name && within(&g.prefix, rel) {
            let l = g.prefix.len();
            if best.map_or(true, |(bl, _)| l >= bl) { best = Some((l, g.level)); }
        }
    }
    best.map(|b| b.1).unwrap_or(Level::None)
}

/// What `uid` is allowed to hand to others: everything for an active admin, otherwise their own grants.
/// Anything they only hold through someone else's share cannot be passed on, so shares never chain.
pub fn owner_level(c: &Connection, uid: i64, root_name: &str, rel: &str) -> Level {
    let Ok((role, disabled)) = c.query_row("SELECT role,disabled FROM users WHERE id=?", [uid], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))) else { return Level::None };
    if disabled != 0 { return Level::None; }
    if role == "admin" { return Level::Write; }
    load_base_grants(c, uid).map(|g| grant_level(&g, root_name, rel)).unwrap_or(Level::None)
}

/// A person's grants: what shared with them (still valid: the sharer must still have that access themselves,
/// capped at what they have), then what an admin assigned. Admin grants come last so that, on an exact tie,
/// an admin's explicit decision wins over a share.
pub fn load_grants(c: &Connection, uid: i64) -> rusqlite::Result<Vec<Grant>> {
    let mut out = vec![];
    let mut st = c.prepare("SELECT owner_id, root_name, path, level FROM user_shares WHERE grantee_id=?")?;
    let rows: Vec<(i64, String, String, String)> = st.query_map([uid], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.flatten().collect();
    for (owner, root, path, level) in rows {
        let eff = Level::parse(&level).min(owner_level(c, owner, &root, &path));
        if eff > Level::None { out.push(Grant { root_name: root, prefix: path, level: eff }); }
    }
    out.extend(load_base_grants(c, uid)?);
    Ok(out)
}

#[axum::async_trait]
impl FromRequestParts<App> for Auth {
    type Rejection = ApiError;
    async fn from_request_parts(parts: &mut Parts, app: &App) -> Result<Self, ApiError> {
        authenticate(parts, app).await.map(|(p, _)| Auth(p))
    }
}
#[axum::async_trait]
impl FromRequestParts<App> for SessionAuth {
    type Rejection = ApiError;
    async fn from_request_parts(parts: &mut Parts, app: &App) -> Result<Self, ApiError> {
        let (p, csrf) = authenticate(parts, app).await?;
        match csrf {
            Some(c) => Ok(SessionAuth(p, c)),
            None => Err(ApiError::forbidden("session required")),
        }
    }
}

pub async fn authenticate(parts: &Parts, app: &App) -> R<(Principal, Option<String>)> {
    let ip = client_ip(parts);
    let safe = matches!(parts.method, Method::GET | Method::HEAD | Method::OPTIONS);
    // Bearer token
    if let Some(h) = parts.headers.get(axum::http::header::AUTHORIZATION).and_then(|v| v.to_str().ok()) {
        if let Some(tok) = h.strip_prefix("Bearer ") {
            let hash = sha256_hex(tok.trim());
            let ip2 = ip.clone();
            return app
                .wr(move |c| {
                    let row = c.query_row(
                            "SELECT t.id,t.scopes,t.path_prefixes,u.id,u.name,u.role,u.disabled,t.last_used_at FROM api_tokens t JOIN users u ON u.id=t.user_id WHERE t.hash=? AND t.revoked_at IS NULL",
                            [&hash],
                            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, i64>(3)?, r.get::<_, String>(4)?, r.get::<_, String>(5)?, r.get::<_, i64>(6)?, r.get::<_, Option<i64>>(7)?)),
                        );
                    let Ok(row) = row else {
                        // not an API token: it may be a short-lived access token from a refresh-token sign-in (acts as the user, no scope limits)
                        let at = c.query_row(
                            "SELECT u.id,u.name,u.role,u.disabled,a.expires_at FROM access_tokens a JOIN users u ON u.id=a.user_id WHERE a.hash=?",
                            [&hash],
                            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, i64>(3)?, r.get::<_, i64>(4)?)),
                        ).map_err(|_| ApiError::unauthorized("invalid token"))?;
                        if at.4 < now() { return Err(ApiError::unauthorized("access token expired: use your refresh token")); }
                        if at.3 != 0 { return Err(ApiError::unauthorized("user disabled")); }
                        let grants = load_grants(c, at.0)?;
                        return Ok((Principal { user_id: at.0, name: at.1, role: Role::parse(&at.2), grants: Arc::new(grants), token: None, ip: ip2 }, None));
                    };
                    if row.6 != 0 { return Err(ApiError::unauthorized("user disabled")); }
                    let n = now();
                    if row.7.map_or(true, |l| n - l > 60) {
                        c.execute("UPDATE api_tokens SET last_used_at=? WHERE id=?", rusqlite::params![n, row.0])?;
                    }
                    let prefixes: Vec<String> = serde_json::from_str(&row.2).unwrap_or_default();
                    let grants = load_grants(c, row.3)?;
                    Ok((
                        Principal {
                            user_id: row.3, name: row.4, role: Role::parse(&row.5), grants: Arc::new(grants),
                            token: Some(TokenScope { write: row.1.split(',').any(|s| s.trim() == "write"), prefixes, id: row.0 }),
                            ip: ip2,
                        },
                        None,
                    ))
                })
                .await;
        }
    }
    // Cookie session
    let sid = cookie_value(parts, "stash_session").ok_or_else(|| ApiError::unauthorized("not signed in"))?;
    let hash = sha256_hex(&sid);
    let csrf_hdr = parts.headers.get("x-csrf-token").and_then(|v| v.to_str().ok()).map(|s| s.to_string());
    app.wr(move |c| {
        let n = now();
        let row = c
            .query_row(
                "SELECT s.csrf,u.id,u.name,u.role,u.disabled,s.expires_at,s.last_seen FROM sessions s JOIN users u ON u.id=s.user_id WHERE s.id=?",
                [&hash],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, i64>(4)?, r.get::<_, i64>(5)?, r.get::<_, i64>(6)?)),
            )
            .map_err(|_| ApiError::unauthorized("not signed in"))?;
        if row.5 < n || row.4 != 0 { return Err(ApiError::unauthorized("session expired")); }
        if !safe && csrf_hdr.as_deref() != Some(row.0.as_str()) {
            return Err(ApiError::forbidden("missing or invalid CSRF token"));
        }
        if n - row.6 > 60 {
            c.execute("UPDATE sessions SET last_seen=? WHERE id=?", rusqlite::params![n, hash])?;
        }
        let grants = load_grants(c, row.1)?;
        Ok((
            Principal { user_id: row.1, name: row.2, role: Role::parse(&row.3), grants: Arc::new(grants), token: None, ip },
            Some(row.0),
        ))
    })
    .await
}

// ───────────────────────── file entry JSON ─────────────────────────

#[derive(Debug, Clone, Serialize)]
pub struct Entry {
    pub id: i64,
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: i64,
    pub mtime: i64,
    pub mime: Option<String>,
    pub ext: Option<String>,
    pub access: Level,
}

pub const FILE_COLS: &str = "f.id,f.root_id,f.path,f.name,f.is_dir,f.size,f.mtime,f.mime,f.ext";

pub fn entry_from_row(app: &App, p: &Principal, r: &rusqlite::Row) -> rusqlite::Result<Option<Entry>> {
    let root_id: i64 = r.get(1)?;
    let rel: String = r.get(2)?;
    let Some(root) = app.root_by_id(root_id) else { return Ok(None) };
    let lvl = p.level(&root, &rel);
    if lvl == Level::None && !p.can_traverse(&root, &rel) { return Ok(None); }
    Ok(Some(Entry {
        id: r.get(0)?,
        name: r.get(3)?,
        path: vpath(&root, &rel),
        is_dir: r.get::<_, i64>(4)? != 0,
        size: r.get(5)?,
        mtime: r.get(6)?,
        mime: r.get(7)?,
        ext: r.get(8)?,
        access: lvl,
    }))
}
