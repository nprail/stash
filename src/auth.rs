//! Accounts, sessions, TOTP, users/grants, API tokens.

use crate::app::*;
use crate::db::now;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use axum::extract::{Path as AxPath, Query, State};
use axum::http::{header, HeaderMap};
use axum::response::{IntoResponse, Response};
use axum::Json;
use hmac::{Hmac, Mac};
use rusqlite::params;
use serde::Deserialize;
use serde_json::{json, Value};
use sha1::Sha1;

const SESSION_TTL: i64 = 30 * 86400;
const ACCESS_TTL: i64 = 15 * 60;
const REFRESH_TTL: i64 = 30 * 86400; // each refresh renews this
const FAMILY_TTL: i64 = 90 * 86400; // ...but a sign-in can be renewed for at most this long, then the password is needed again

pub fn hash_password(pw: &str) -> R<String> {
    let salt = SaltString::generate(&mut rand::rngs::OsRng);
    Argon2::default().hash_password(pw.as_bytes(), &salt).map(|h| h.to_string()).map_err(|e| ApiError::internal(format!("hash: {e}")))
}
pub fn verify_password(pw: &str, hash: &str) -> bool {
    PasswordHash::new(hash).map(|h| Argon2::default().verify_password(pw.as_bytes(), &h).is_ok()).unwrap_or(false)
}

fn check_pw_policy(pw: &str) -> R<()> {
    if pw.chars().count() < 8 { return Err(ApiError::bad("password must be at least 8 characters")); }
    Ok(())
}
fn check_username(n: &str) -> R<()> {
    if n.is_empty() || n.len() > 64 || !n.chars().all(|c| c.is_alphanumeric() || matches!(c, '.' | '_' | '-' | '@')) {
        return Err(ApiError::bad("username may contain letters, numbers and . _ - @ (max 64)"));
    }
    Ok(())
}

// ── TOTP (RFC 6238, SHA-1, 6 digits, 30 s) ──
const B32: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
pub fn b32_encode(data: &[u8]) -> String {
    let mut out = String::new();
    let (mut buf, mut bits) = (0u32, 0);
    for b in data {
        buf = (buf << 8) | *b as u32;
        bits += 8;
        while bits >= 5 { out.push(B32[((buf >> (bits - 5)) & 31) as usize] as char); bits -= 5; }
    }
    if bits > 0 { out.push(B32[((buf << (5 - bits)) & 31) as usize] as char); }
    out
}
pub fn b32_decode(s: &str) -> Option<Vec<u8>> {
    let (mut buf, mut bits, mut out) = (0u32, 0, vec![]);
    for c in s.bytes().filter(|c| *c != b'=' && *c != b' ') {
        let v = B32.iter().position(|x| *x == c.to_ascii_uppercase())? as u32;
        buf = (buf << 5) | v;
        bits += 5;
        if bits >= 8 { out.push(((buf >> (bits - 8)) & 0xff) as u8); bits -= 8; }
    }
    Some(out)
}
pub fn totp_at(secret: &[u8], counter: u64) -> u32 {
    let mut mac = <Hmac<Sha1> as Mac>::new_from_slice(secret).expect("hmac key");
    mac.update(&counter.to_be_bytes());
    let r = mac.finalize().into_bytes();
    let off = (r[19] & 0xf) as usize;
    let n = u32::from_be_bytes([r[off] & 0x7f, r[off + 1], r[off + 2], r[off + 3]]);
    n % 1_000_000
}
pub fn totp_verify(secret_b32: &str, code: &str) -> bool {
    let Some(secret) = b32_decode(secret_b32) else { return false };
    let Ok(code) = code.trim().parse::<u32>() else { return false };
    let step = (now() as u64) / 30;
    (step.saturating_sub(1)..=step + 1).any(|s| totp_at(&secret, s) == code)
}

fn session_cookie(app: &App, token: &str, max_age: i64) -> String {
    format!("stash_session={token}; HttpOnly; SameSite=Strict; Path=/; Max-Age={max_age}{}", app.secure_cookie_attr())
}

fn json_with_cookie(app: &App, token: &str, max_age: i64, body: Value) -> Response {
    let mut resp = Json(body).into_response();
    resp.headers_mut().insert(header::SET_COOKIE, session_cookie(app, token, max_age).parse().unwrap());
    resp
}

fn create_session(app: &App, uid: i64, ip: &str, ua: &str) -> R<(String, String)> {
    let token = rand_token(32);
    let csrf = rand_token(16);
    let (h, c2, n) = (sha256_hex(&token), csrf.clone(), now());
    app.db.write(|c| -> Result<(), ApiError> {
        c.execute("DELETE FROM sessions WHERE expires_at<?", [n])?;
        c.execute("INSERT INTO sessions(id,user_id,csrf,created_at,expires_at,last_seen,ip,ua) VALUES(?,?,?,?,?,?,?,?)", params![h, uid, c2, n, n + SESSION_TTL, n, ip, ua.chars().take(200).collect::<String>()])?;
        Ok(())
    })?;
    Ok((token, csrf))
}

pub async fn status(State(app): State<App>) -> R<Json<Value>> {
    let n: i64 = app.rd(|c| Ok(c.query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))?)).await?;
    Ok(Json(json!({"needs_setup": n == 0, "version": env!("CARGO_PKG_VERSION")})))
}

#[derive(Deserialize)]
pub struct Creds { pub name: String, pub password: String, pub totp: Option<String>, pub tokens: Option<bool> }

pub async fn setup(State(app): State<App>, headers: HeaderMap, ip: ClientIp, Json(b): Json<Creds>) -> R<Response> {
    check_username(&b.name)?;
    check_pw_policy(&b.password)?;
    app.rate_limit(&format!("setup:{}", ip.0), 10, 600)?;
    let a2 = app.clone();
    let hash = crate::fs_api::blocking(move || hash_password(&b.password)).await?;
    let name = b.name.clone();
    let uid = a2.wr(move |c| {
        let tx = c.transaction()?;
        let n: i64 = tx.query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))?;
        if n > 0 { return Err(ApiError::forbidden("already set up")); }
        tx.execute("INSERT INTO users(name,pw_hash,role,created_at) VALUES(?,?,'admin',?)", params![name, hash, now()])?;
        let id = tx.last_insert_rowid();
        tx.commit()?;
        Ok(id)
    }).await?;
    let ua = headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let (tok, csrf) = create_session(&app, uid, &ip.0, &ua)?;
    app.audit(&b.name, "user.setup", &b.name, &ip.0, "first admin created");
    Ok(json_with_cookie(&app, &tok, SESSION_TTL, json!({"ok": true, "csrf": csrf})))
}

/// Opens a signed-in session: a cookie for browsers, or (with `tokens`) an access + refresh token pair for apps and scripts.
pub fn finish_login(app: &App, headers: &HeaderMap, ip: &str, uid: i64, name: &str, tokens: bool, how: &str) -> R<Response> {
    let ua = headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    app.audit(name, "login", name, ip, how);
    if tokens {
        let body = app.db.write(|c| -> Result<Value, ApiError> { Ok(mint_tokens(c, uid, None, ip, &ua)?) })?;
        return Ok(Json(body).into_response());
    }
    let (tok, csrf) = create_session(app, uid, ip, &ua)?;
    Ok(json_with_cookie(app, &tok, SESSION_TTL, json!({"ok": true, "csrf": csrf})))
}

pub async fn login(State(app): State<App>, headers: HeaderMap, ip: ClientIp, Json(b): Json<Creds>) -> R<Response> {
    app.rate_limit(&format!("login:{}:{}", ip.0, b.name.to_lowercase()), 8, 300)?;
    app.rate_limit(&format!("login-ip:{}", ip.0), 40, 300)?;
    let name = b.name.clone();
    let row = app.rd(move |c| {
        Ok(c.query_row("SELECT id,pw_hash,totp_secret,totp_enabled,disabled,(SELECT COUNT(*) FROM passkeys WHERE user_id=users.id) FROM users WHERE name=?", [&name], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?, r.get::<_, i64>(3)?, r.get::<_, i64>(4)?, r.get::<_, i64>(5)?))).ok())
    }).await?;
    let pw = b.password.clone();
    let hash = row.as_ref().map(|r| r.1.clone()).unwrap_or_else(|| "$argon2id$v=19$m=19456,t=2,p=1$c29tZXNhbHRzb21lc2FsdA$K8B3n0vYQhJk1c0uQm0n0m2e6zq7Y6XhE1o9d8b3h5E".into());
    let ok = crate::fs_api::blocking(move || Ok(verify_password(&pw, &hash))).await?;
    let fail = |app: &App, why: &str| {
        app.audit(&b.name, "login.failed", &b.name, &ip.0, why);
        ApiError::unauthorized("invalid username or password")
    };
    let Some((uid, _, totp_secret, totp_enabled, disabled, passkeys)) = row else { return Err(fail(&app, "unknown user")) };
    if !ok || disabled != 0 { return Err(fail(&app, "bad password")); }
    // A password alone is not enough once a second factor exists: a TOTP code, or a passkey.
    if totp_enabled != 0 || passkeys > 0 {
        let code = b.totp.clone().unwrap_or_default();
        if code.is_empty() || totp_enabled == 0 {
            let mut body = json!({"error": "totp_required", "message": "two-factor code required", "totp": totp_enabled != 0, "passkey": passkeys > 0});
            if passkeys > 0 {
                body["error"] = json!("second_factor_required");
                body["message"] = json!("use a passkey or a two-factor code");
                body["ticket"] = json!(crate::passkeys::issue_ticket(uid, &b.name));
            }
            return Ok((axum::http::StatusCode::UNAUTHORIZED, Json(body)).into_response());
        }
        if !totp_verify(totp_secret.as_deref().unwrap_or(""), &code) { return Err(fail(&app, "bad totp")); }
    }
    finish_login(&app, &headers, &ip.0, uid, &b.name, b.tokens == Some(true), "")
}

// ── access + refresh tokens (for apps and scripts; browsers keep using the cookie) ──

/// Issues a short-lived access token and a single-use refresh token. `family` continues an existing sign-in.
fn mint_tokens(c: &rusqlite::Connection, uid: i64, family: Option<(&str, i64)>, ip: &str, ua: &str) -> rusqlite::Result<Value> {
    let n = now();
    c.execute("DELETE FROM access_tokens WHERE expires_at<?", [n])?;
    c.execute("DELETE FROM refresh_tokens WHERE family_expires_at<?", [n])?;
    let (fam, fam_exp) = match family { Some((f, e)) => (f.to_string(), e), None => (rand_token(16), n + FAMILY_TTL) };
    let (access, refresh) = (format!("sat_{}", rand_token(24)), format!("srt_{}", rand_token(32)));
    let refresh_exp = (n + REFRESH_TTL).min(fam_exp);
    c.execute("INSERT INTO access_tokens(hash,family,user_id,expires_at) VALUES(?,?,?,?)", params![sha256_hex(&access), fam, uid, n + ACCESS_TTL])?;
    c.execute("INSERT INTO refresh_tokens(family,user_id,hash,created_at,expires_at,family_expires_at,ip,ua) VALUES(?,?,?,?,?,?,?,?)",
        params![fam, uid, sha256_hex(&refresh), n, refresh_exp, fam_exp, ip, ua.chars().take(200).collect::<String>()])?;
    Ok(json!({"access_token": access, "token_type": "Bearer", "expires_in": ACCESS_TTL, "refresh_token": refresh, "refresh_expires_in": refresh_exp - n}))
}

/// Ends every token-based sign-in for a user (password changed, account disabled, 2FA reset).
pub fn revoke_user_tokens(c: &rusqlite::Connection, uid: i64) -> rusqlite::Result<()> {
    c.execute("DELETE FROM refresh_tokens WHERE user_id=?", [uid])?;
    c.execute("DELETE FROM access_tokens WHERE user_id=?", [uid])?;
    Ok(())
}

// ── "Sign in with browser" for native apps: the web sign-in page (with passkeys and every other factor) hands the app a
// one-time code, which the app redeems with its PKCE verifier. The app never sees a password or a cookie. ──

struct AppCode { uid: i64, name: String, challenge: String, exp: i64 }
fn app_codes() -> &'static parking_lot::Mutex<std::collections::HashMap<String, AppCode>> {
    static M: std::sync::OnceLock<parking_lot::Mutex<std::collections::HashMap<String, AppCode>>> = std::sync::OnceLock::new();
    M.get_or_init(Default::default)
}

#[derive(Deserialize)]
pub struct AppCodeIn { pub challenge: String }

/// Signed-in browser session -> one-time code bound to the app's PKCE challenge (base64url SHA-256, 43 characters).
pub async fn app_code(State(app): State<App>, SessionAuth(p, _): SessionAuth, Json(b): Json<AppCodeIn>) -> R<Json<Value>> {
    if b.challenge.len() != 43 || !b.challenge.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_') {
        return Err(ApiError::bad("invalid challenge"));
    }
    app.rate_limit(&format!("app-code:{}", p.user_id), 20, 300)?;
    let code = rand_token(24);
    let n = now();
    {
        let mut m = app_codes().lock();
        m.retain(|_, c| c.exp > n);
        if m.len() > 5000 { return Err(ApiError::too_many("too many sign-ins in progress")); }
        m.insert(code.clone(), AppCode { uid: p.user_id, name: p.name.clone(), challenge: b.challenge, exp: n + 60 });
    }
    app.audit(&p.name, "app.code", &p.name, &p.ip, "browser sign-in for an app");
    Ok(Json(json!({"code": code})))
}

#[derive(Deserialize)]
pub struct AppTokenIn { pub code: String, pub code_verifier: String }

pub async fn app_token(State(app): State<App>, headers: HeaderMap, ip: ClientIp, Json(b): Json<AppTokenIn>) -> R<Response> {
    app.rate_limit(&format!("app-token:{}", ip.0), 30, 300)?;
    let c = app_codes().lock().remove(&b.code).filter(|c| c.exp > now()).ok_or_else(|| ApiError::unauthorized("that sign-in link expired, try again"))?;
    use base64::Engine;
    let want = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(<sha2::Sha256 as sha2::Digest>::digest(b.code_verifier.as_bytes()));
    if want != c.challenge { return Err(ApiError::unauthorized("sign-in could not be verified")); }
    let uid = c.uid;
    let disabled: bool = app.rd(move |db| Ok(db.query_row("SELECT disabled FROM users WHERE id=?", [uid], |r| r.get::<_, i64>(0)).unwrap_or(1) != 0)).await?;
    if disabled { return Err(ApiError::unauthorized("account disabled")); }
    finish_login(&app, &headers, &ip.0, c.uid, &c.name, true, "app via browser")
}

#[derive(Deserialize)]
pub struct RefreshIn { pub refresh_token: String }

pub async fn refresh(State(app): State<App>, headers: HeaderMap, ip: ClientIp, Json(b): Json<RefreshIn>) -> R<Json<Value>> {
    app.rate_limit(&format!("refresh:{}", ip.0), 60, 300)?;
    let h = sha256_hex(b.refresh_token.trim());
    let ua = headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let ip2 = ip.0.clone();
    let out = app.wr(move |c| {
        let tx = c.transaction()?;
        let row: Option<(i64, String, i64, i64, i64, Option<i64>, i64)> = tx.query_row(
            "SELECT r.id,r.family,r.user_id,r.expires_at,r.family_expires_at,r.used_at,u.disabled FROM refresh_tokens r JOIN users u ON u.id=r.user_id WHERE r.hash=?",
            [&h], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?))).ok();
        let Some((id, family, uid, exp, fam_exp, used, disabled)) = row else { return Err(ApiError::unauthorized("invalid refresh token")) };
        let n = now();
        let kill = |tx: &rusqlite::Transaction| -> rusqlite::Result<()> {
            tx.execute("DELETE FROM refresh_tokens WHERE family=?", [&family])?;
            tx.execute("DELETE FROM access_tokens WHERE family=?", [&family])?;
            Ok(())
        };
        // A token that was already exchanged is being replayed: either a thief or a client that lost a response.
        // Both are handled the same way, by ending the whole sign-in so the stolen copy stops working.
        if used.is_some() { kill(&tx)?; tx.commit()?; return Ok((Err("reused"), uid)); }
        if exp < n || fam_exp < n || disabled != 0 { kill(&tx)?; tx.commit()?; return Err(ApiError::unauthorized("refresh token expired, sign in again")); }
        tx.execute("UPDATE refresh_tokens SET used_at=? WHERE id=?", params![n, id])?;
        tx.execute("DELETE FROM access_tokens WHERE family=?", [&family])?;
        let body = mint_tokens(&tx, uid, Some((&family, fam_exp)), &ip2, &ua)?;
        tx.commit()?;
        Ok((Ok(body), uid))
    }).await?;
    match out {
        (Ok(body), _) => Ok(Json(body)),
        (Err(_), uid) => {
            app.audit("", "token.reuse", &uid.to_string(), &ip.0, "refresh token replayed; sign-in revoked");
            Err(ApiError::unauthorized("refresh token was already used, so this sign-in was ended: sign in again"))
        }
    }
}

pub async fn revoke(State(app): State<App>, Json(b): Json<RefreshIn>) -> R<Json<Value>> {
    let h = sha256_hex(b.refresh_token.trim());
    app.wr(move |c| {
        if let Ok(f) = c.query_row("SELECT family FROM refresh_tokens WHERE hash=?", [&h], |r| r.get::<_, String>(0)) {
            c.execute("DELETE FROM refresh_tokens WHERE family=?", [&f])?;
            c.execute("DELETE FROM access_tokens WHERE family=?", [&f])?;
        }
        Ok(())
    }).await?;
    Ok(Json(json!({"ok": true})))
}

pub async fn logout(State(app): State<App>, headers: HeaderMap, SessionAuth(p, _): SessionAuth) -> R<Response> {
    if let Some(c) = headers.get(header::COOKIE).and_then(|v| v.to_str().ok()) {
        for kv in c.split(';') {
            if let Some(("stash_session", v)) = kv.trim().split_once('=') {
                let h = sha256_hex(v);
                app.wr(move |c| { c.execute("DELETE FROM sessions WHERE id=?", [h])?; Ok(()) }).await?;
            }
        }
    }
    app.audit(&p.name, "logout", &p.name, &p.ip, "");
    Ok(json_with_cookie(&app, "", 0, json!({"ok": true})))
}

pub async fn me(State(app): State<App>, headers: HeaderMap, Auth(p): Auth) -> R<Json<Value>> {
    let uid = p.user_id;
    let (totp, created, passkeys) = app.rd(move |c| Ok(c.query_row("SELECT totp_enabled,created_at,(SELECT COUNT(*) FROM passkeys WHERE user_id=?1) FROM users WHERE id=?1", [uid], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)))?)).await?;
    // csrf token for the cookie session
    let mut csrf = Value::Null;
    if let Some(c) = headers.get(header::COOKIE).and_then(|v| v.to_str().ok()) {
        for kv in c.split(';') {
            if let Some(("stash_session", v)) = kv.trim().split_once('=') {
                let h = sha256_hex(v);
                if let Ok(t) = app.rd(move |c| Ok(c.query_row("SELECT csrf FROM sessions WHERE id=?", [h], |r| r.get::<_, String>(0))?)).await { csrf = json!(t); }
            }
        }
    }
    let role = match p.role { Role::Admin => "admin", Role::User => "user", Role::Guest => "guest" };
    Ok(Json(json!({
        "user": {"id": p.user_id, "name": p.name, "role": role, "totp_enabled": totp != 0, "passkeys": passkeys, "created_at": created},
        "csrf": csrf,
        "ai": crate::ask::public_status(&app),
        "semantic": app.settings.read().semantic,
        "base_url": app.cfg.server.base_url,
    })))
}

#[derive(Deserialize)]
pub struct PwChange { pub current: String, pub new: String }

pub async fn change_password(State(app): State<App>, SessionAuth(p, _): SessionAuth, Json(b): Json<PwChange>) -> R<Json<Value>> {
    check_pw_policy(&b.new)?;
    let uid = p.user_id;
    let cur: String = app.rd(move |c| Ok(c.query_row("SELECT pw_hash FROM users WHERE id=?", [uid], |r| r.get(0))?)).await?;
    let (c2, n2) = (b.current.clone(), b.new.clone());
    let new_hash = crate::fs_api::blocking(move || { if !verify_password(&c2, &cur) { return Err(ApiError::forbidden("current password is incorrect")); } hash_password(&n2) }).await?;
    app.wr(move |c| { c.execute("UPDATE users SET pw_hash=? WHERE id=?", params![new_hash, uid])?; revoke_user_tokens(c, uid)?; Ok(()) }).await?;
    app.audit(&p.name, "user.password", &p.name, &p.ip, "");
    Ok(Json(json!({"ok": true})))
}

pub async fn totp_setup(State(app): State<App>, SessionAuth(p, _): SessionAuth) -> R<Json<Value>> {
    // Re-running setup would swap the secret and switch two-factor off without the password that disabling asks for.
    let uid0 = p.user_id;
    let on: bool = app.rd(move |c| Ok(c.query_row("SELECT totp_enabled FROM users WHERE id=?", [uid0], |r| r.get::<_, i64>(0))? != 0)).await?;
    if on { return Err(ApiError::conflict("two-factor authentication is already on: turn it off first (this asks for your password) to enrol a new device")); }
    let secret = b32_encode(&hex::decode(rand_token(20)).unwrap_or_default());
    let (uid, s2) = (p.user_id, secret.clone());
    app.wr(move |c| { c.execute("UPDATE users SET totp_secret=?, totp_enabled=0 WHERE id=?", params![s2, uid])?; Ok(()) }).await?;
    let uri = format!("otpauth://totp/Stash:{}?secret={}&issuer=Stash", urlencoding::encode(&p.name), secret);
    Ok(Json(json!({"secret": secret, "uri": uri})))
}

#[derive(Deserialize)]
pub struct CodeBody { pub code: Option<String>, pub password: Option<String> }

pub async fn totp_enable(State(app): State<App>, SessionAuth(p, _): SessionAuth, Json(b): Json<CodeBody>) -> R<Json<Value>> {
    let uid = p.user_id;
    let secret: Option<String> = app.rd(move |c| Ok(c.query_row("SELECT totp_secret FROM users WHERE id=?", [uid], |r| r.get(0))?)).await?;
    let secret = secret.ok_or_else(|| ApiError::bad("run setup first"))?;
    if !totp_verify(&secret, b.code.as_deref().unwrap_or("")) { return Err(ApiError::bad("code did not match")); }
    app.wr(move |c| { c.execute("UPDATE users SET totp_enabled=1 WHERE id=?", [uid])?; Ok(()) }).await?;
    app.audit(&p.name, "user.totp_enable", &p.name, &p.ip, "");
    Ok(Json(json!({"ok": true})))
}

pub async fn totp_disable(State(app): State<App>, SessionAuth(p, _): SessionAuth, Json(b): Json<CodeBody>) -> R<Json<Value>> {
    let uid = p.user_id;
    let hash: String = app.rd(move |c| Ok(c.query_row("SELECT pw_hash FROM users WHERE id=?", [uid], |r| r.get(0))?)).await?;
    let pw = b.password.clone().unwrap_or_default();
    let ok = crate::fs_api::blocking(move || Ok(verify_password(&pw, &hash))).await?;
    if !ok { return Err(ApiError::forbidden("password is incorrect")); }
    app.wr(move |c| { c.execute("UPDATE users SET totp_enabled=0, totp_secret=NULL WHERE id=?", [uid])?; Ok(()) }).await?;
    app.audit(&p.name, "user.totp_disable", &p.name, &p.ip, "");
    Ok(Json(json!({"ok": true})))
}

// ── client IP extractor ──
pub struct ClientIp(pub String);
#[axum::async_trait]
impl axum::extract::FromRequestParts<App> for ClientIp {
    type Rejection = ApiError;
    async fn from_request_parts(parts: &mut axum::http::request::Parts, _: &App) -> Result<Self, ApiError> { Ok(ClientIp(client_ip(parts))) }
}

// ── admin: users & grants ──

fn admin_only(p: &Principal) -> R<()> {
    if p.is_admin() { Ok(()) } else { Err(ApiError::forbidden("admin only")) }
}

pub async fn users_list(State(app): State<App>, Auth(p): Auth) -> R<Json<Value>> {
    admin_only(&p)?;
    app.rd(|c| {
        let mut st = c.prepare("SELECT id,name,role,totp_enabled,disabled,created_at,(SELECT COUNT(*) FROM passkeys WHERE user_id=users.id) FROM users ORDER BY id")?;
        let users: Vec<Value> = st.query_map([], |r| Ok(json!({"id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)?, "role": r.get::<_, String>(2)?, "totp_enabled": r.get::<_, i64>(3)? != 0, "disabled": r.get::<_, i64>(4)? != 0, "created_at": r.get::<_, i64>(5)?, "passkeys": r.get::<_, i64>(6)?})))?.flatten().collect();
        let mut gs = c.prepare("SELECT user_id,root_name,path_prefix,level FROM grants ORDER BY id")?;
        let grants: Vec<(i64, Value)> = gs.query_map([], |r| Ok((r.get::<_, i64>(0)?, json!({"drive": r.get::<_, String>(1)?, "path": r.get::<_, String>(2)?, "level": r.get::<_, String>(3)?}))))?.flatten().collect();
        let users: Vec<Value> = users.into_iter().map(|mut u| {
            let id = u["id"].as_i64().unwrap_or(0);
            u["grants"] = Value::Array(grants.iter().filter(|g| g.0 == id).map(|g| g.1.clone()).collect());
            u
        }).collect();
        Ok(Json(json!({"users": users})))
    }).await
}

#[derive(Deserialize)]
pub struct NewUser { pub name: String, pub password: String, pub role: Option<String> }

pub async fn user_create(State(app): State<App>, SessionAuth(p, _): SessionAuth, Json(b): Json<NewUser>) -> R<Json<Value>> {
    admin_only(&p)?;
    check_username(&b.name)?;
    check_pw_policy(&b.password)?;
    let role = match b.role.as_deref() { Some("admin") => "admin", _ => "user" };
    let pw = b.password.clone();
    let hash = crate::fs_api::blocking(move || hash_password(&pw)).await?;
    let name = b.name.clone();
    let id = app.wr(move |c| {
        c.execute("INSERT INTO users(name,pw_hash,role,created_at) VALUES(?,?,?,?)", params![name, hash, role, now()]).map_err(|e| match e {
            rusqlite::Error::SqliteFailure(f, _) if f.code == rusqlite::ErrorCode::ConstraintViolation => ApiError::conflict("that username is taken"),
            e => e.into(),
        })?;
        Ok(c.last_insert_rowid())
    }).await?;
    app.audit(&p.name, "user.create", &b.name, &p.ip, role);
    Ok(Json(json!({"id": id})))
}

#[derive(Deserialize)]
pub struct UserPatch { pub role: Option<String>, pub password: Option<String>, pub disabled: Option<bool>, pub reset_totp: Option<bool> }

pub async fn user_patch(State(app): State<App>, SessionAuth(p, _): SessionAuth, AxPath(id): AxPath<i64>, Json(b): Json<UserPatch>) -> R<Json<Value>> {
    admin_only(&p)?;
    if id == p.user_id && (b.disabled == Some(true) || b.role.as_deref().map_or(false, |r| r != "admin")) {
        return Err(ApiError::bad("you cannot demote or disable yourself"));
    }
    let hash = match &b.password {
        Some(pw) => { check_pw_policy(pw)?; let pw = pw.clone(); Some(crate::fs_api::blocking(move || hash_password(&pw)).await?) }
        None => None,
    };
    let role = b.role.clone().map(|r| if r == "admin" { "admin" } else { "user" });
    let disabled = b.disabled;
    let reset_totp = b.reset_totp == Some(true);
    let own = id == p.user_id;
    app.wr(move |c| {
        if reset_totp {
            // lost or compromised authenticator: switch two-factor off, and sign the user out everywhere
            // (except the admin doing it to themselves, who is already signed in)
            // "2FA" means every second factor: with a passkey on file the password alone would still be refused
            c.execute("UPDATE users SET totp_enabled=0, totp_secret=NULL WHERE id=?", [id])?;
            c.execute("DELETE FROM passkeys WHERE user_id=?", [id])?;
            if !own { c.execute("DELETE FROM sessions WHERE user_id=?", [id])?; revoke_user_tokens(c, id)?; }
        }
        if let Some(h) = hash { c.execute("UPDATE users SET pw_hash=? WHERE id=?", params![h, id])?; revoke_user_tokens(c, id)?; }
        if let Some(r) = role { c.execute("UPDATE users SET role=? WHERE id=?", params![r, id])?; }
        if let Some(d) = disabled {
            c.execute("UPDATE users SET disabled=? WHERE id=?", params![d as i64, id])?;
            if d { c.execute("DELETE FROM sessions WHERE user_id=?", [id])?; revoke_user_tokens(c, id)?; }
        }
        Ok(())
    }).await?;
    app.audit(&p.name, if b.reset_totp == Some(true) { "user.totp_reset" } else { "user.update" }, &id.to_string(), &p.ip, "");
    Ok(Json(json!({"ok": true})))
}

pub async fn user_delete(State(app): State<App>, SessionAuth(p, _): SessionAuth, AxPath(id): AxPath<i64>) -> R<Json<Value>> {
    admin_only(&p)?;
    if id == p.user_id { return Err(ApiError::bad("you cannot delete yourself")); }
    // Their share links go with them: a public link must not outlive its owner, and nobody could list or revoke it.
    app.wr(move |c| { c.execute("DELETE FROM shares WHERE created_by=?", [id])?; c.execute("DELETE FROM users WHERE id=?", [id])?; Ok(()) }).await?;
    app.audit(&p.name, "user.delete", &id.to_string(), &p.ip, "");
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
pub struct GrantIn { pub drive: String, pub path: String, pub level: String }

pub async fn grants_put(State(app): State<App>, SessionAuth(p, _): SessionAuth, AxPath(id): AxPath<i64>, Json(list): Json<Vec<GrantIn>>) -> R<Json<Value>> {
    admin_only(&p)?;
    let mut rows = vec![];
    for g in list {
        let root = app.root_by_name(&g.drive).ok_or_else(|| ApiError::bad(format!("unknown drive {}", g.drive)))?;
        let comps = normalize_vpath(&g.path)?;
        let prefix = if comps.is_empty() { "/".to_string() } else { format!("/{}", comps.join("/")) };
        let lvl = match g.level.as_str() { "write" | "read" | "none" => g.level.clone(), _ => return Err(ApiError::bad("level must be none|read|write")) };
        rows.push((root.id, root.name, prefix, lvl));
    }
    app.wr(move |c| {
        let tx = c.transaction()?;
        tx.execute("DELETE FROM grants WHERE user_id=?", [id])?;
        for (rid, rn, pre, lvl) in rows {
            tx.execute("INSERT OR REPLACE INTO grants(user_id,root_id,root_name,path_prefix,level) VALUES(?,?,?,?,?)", params![id, rid, rn, pre, lvl])?;
        }
        tx.commit()?;
        Ok(())
    }).await?;
    app.audit(&p.name, "grants.update", &id.to_string(), &p.ip, "");
    Ok(Json(json!({"ok": true})))
}

// ── API tokens ──

#[derive(Deserialize)]
pub struct TokenQ { #[serde(default, deserialize_with = "crate::fs_api::flex_bool")] pub all: Option<bool> }

pub async fn tokens_list(State(app): State<App>, Auth(p): Auth, Query(q): Query<TokenQ>) -> R<Json<Value>> {
    let all = q.all.unwrap_or(false) && p.is_admin();
    let uid = p.user_id;
    app.rd(move |c| {
        let sql = "SELECT t.id,t.name,t.prefix,t.scopes,t.path_prefixes,t.created_at,t.last_used_at,u.name FROM api_tokens t JOIN users u ON u.id=t.user_id WHERE t.revoked_at IS NULL AND (?1 OR t.user_id=?2) ORDER BY t.id";
        let mut st = c.prepare(sql)?;
        let items: Vec<Value> = st.query_map(params![all, uid], |r| Ok(json!({
            "id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)?, "prefix": r.get::<_, String>(2)?,
            "scopes": r.get::<_, String>(3)?.split(',').collect::<Vec<_>>(),
            "path_prefixes": serde_json::from_str::<Value>(&r.get::<_, String>(4)?).unwrap_or(json!([])),
            "created_at": r.get::<_, i64>(5)?, "last_used_at": r.get::<_, Option<i64>>(6)?, "owner": r.get::<_, String>(7)?,
        })))?.flatten().collect();
        Ok(Json(json!({"items": items})))
    }).await
}

#[derive(Deserialize)]
pub struct NewToken { pub name: String, pub scopes: Option<Vec<String>>, pub path_prefixes: Option<Vec<String>> }

pub async fn token_create(State(app): State<App>, SessionAuth(p, _): SessionAuth, Json(b): Json<NewToken>) -> R<Json<Value>> {
    if b.name.trim().is_empty() { return Err(ApiError::bad("name required")); }
    let scopes: Vec<String> = b.scopes.unwrap_or_else(|| vec!["read".into()]).into_iter().filter(|s| s == "read" || s == "write").collect();
    let scopes = if scopes.is_empty() { vec!["read".to_string()] } else { scopes };
    let mut prefixes = vec![];
    for pf in b.path_prefixes.unwrap_or_default() {
        let comps = normalize_vpath(&pf)?;
        if comps.is_empty() { continue; }
        prefixes.push(format!("/{}", comps.join("/")));
    }
    let token = format!("stash_{}", rand_token(24));
    let hash = sha256_hex(&token);
    let prefix = token[..12].to_string();
    let (uid, name, sc, pf) = (p.user_id, b.name.trim().to_string(), scopes.join(","), serde_json::to_string(&prefixes).unwrap());
    let id = app.wr(move |c| {
        c.execute("INSERT INTO api_tokens(user_id,name,hash,prefix,scopes,path_prefixes,created_at) VALUES(?,?,?,?,?,?,?)", params![uid, name, hash, prefix, sc, pf, now()])?;
        Ok(c.last_insert_rowid())
    }).await?;
    app.audit(&p.name, "token.create", &b.name, &p.ip, &scopes.join(","));
    Ok(Json(json!({"id": id, "token": token, "scopes": scopes, "path_prefixes": prefixes})))
}

pub async fn token_revoke(State(app): State<App>, SessionAuth(p, _): SessionAuth, AxPath(id): AxPath<i64>) -> R<Json<Value>> {
    let (uid, admin) = (p.user_id, p.is_admin());
    let n = app.wr(move |c| Ok(c.execute("UPDATE api_tokens SET revoked_at=? WHERE id=? AND revoked_at IS NULL AND (?3 OR user_id=?4)", params![now(), id, admin, uid])?)).await?;
    if n == 0 { return Err(ApiError::not_found("token not found")); }
    app.audit(&p.name, "token.revoke", &id.to_string(), &p.ip, "");
    Ok(Json(json!({"ok": true})))
}
