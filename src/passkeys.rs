//! Passkeys (WebAuthn). A passkey can be the only thing a person needs to sign in, or the second factor after a
//! password. Verification lives here (ES256 with "none" attestation) so the binary needs no OpenSSL.

use crate::app::*;
use crate::auth::{self, ClientIp};
use crate::db::now;
use axum::extract::{Path as AxPath, State};
use axum::http::{header, HeaderMap};
use axum::response::Response;
use axum::Json;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use ciborium::value::Value as Cbor;
use p256::ecdsa::{signature::Verifier, Signature, VerifyingKey};
use parking_lot::Mutex;
use rusqlite::params;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::OnceLock;

const CHALLENGE_TTL: i64 = 300;
const TICKET_TTL: i64 = 300;
const MAX_PASSKEYS: i64 = 10;

// ── short-lived state: pending ceremonies and "password was right, second factor next" tickets ──

#[derive(Clone, Copy, PartialEq)]
enum Purpose { Register(i64), Login(Option<i64>) }
struct Pending { challenge: Vec<u8>, purpose: Purpose, exp: i64 }
struct Ticket { uid: i64, name: String, exp: i64, tries: u32 }

fn pending() -> &'static Mutex<HashMap<String, Pending>> {
    static M: OnceLock<Mutex<HashMap<String, Pending>>> = OnceLock::new();
    M.get_or_init(Default::default)
}
fn tickets() -> &'static Mutex<HashMap<String, Ticket>> {
    static M: OnceLock<Mutex<HashMap<String, Ticket>>> = OnceLock::new();
    M.get_or_init(Default::default)
}

fn new_challenge(purpose: Purpose) -> R<(String, Vec<u8>)> {
    let mut m = pending().lock();
    let n = now();
    m.retain(|_, p| p.exp > n);
    if m.len() > 5000 { return Err(ApiError::too_many("too many sign-ins in progress, try again shortly")); }
    let id = rand_token(16);
    let ch = hex::decode(rand_token(32)).unwrap_or_default();
    m.insert(id.clone(), Pending { challenge: ch.clone(), purpose, exp: n + CHALLENGE_TTL });
    Ok((id, ch))
}
fn take_challenge(id: &str) -> R<Pending> {
    let p = pending().lock().remove(id).ok_or_else(|| ApiError::bad("that attempt expired, start again"))?;
    if p.exp < now() { return Err(ApiError::bad("that attempt expired, start again")); }
    Ok(p)
}

/// Called after the password was accepted but a second factor is still owed.
pub fn issue_ticket(uid: i64, name: &str) -> String {
    let mut m = tickets().lock();
    let n = now();
    m.retain(|_, t| t.exp > n);
    let id = rand_token(24);
    m.insert(id.clone(), Ticket { uid, name: name.to_string(), exp: n + TICKET_TTL, tries: 0 });
    id
}

// ── relying party: which site this passkey belongs to ──

pub struct Rp { pub id: String, authority: String, scheme: Option<String> }

fn split_origin(o: &str) -> Option<(&str, &str)> {
    let (scheme, rest) = o.split_once("://")?;
    let auth = rest.split('/').next()?;
    if auth.is_empty() { None } else { Some((scheme, auth)) }
}
fn host_of(authority: &str) -> String {
    if let Some(r) = authority.strip_prefix('[') { return r.split(']').next().unwrap_or("").to_string(); }
    authority.split(':').next().unwrap_or("").to_string()
}

impl Rp {
    /// `base_url` wins when set (it is what people type, even behind a proxy); otherwise the Host header.
    pub fn from_request(app: &App, headers: &HeaderMap) -> R<Rp> {
        if let Some(u) = app.cfg.server.base_url.as_deref().filter(|u| !u.is_empty()) {
            let (scheme, authority) = split_origin(u).ok_or_else(|| ApiError::internal("base_url is not a valid URL"))?;
            return Ok(Rp { id: host_of(authority).to_lowercase(), authority: authority.to_lowercase(), scheme: Some(scheme.to_lowercase()) });
        }
        let host = headers.get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or("").to_lowercase();
        if host.is_empty() { return Err(ApiError::bad("missing Host header")); }
        Ok(Rp { id: host_of(&host), authority: host, scheme: None })
    }
    fn origin_ok(&self, origin: &str) -> bool {
        let Some((scheme, authority)) = split_origin(origin) else { return false };
        let scheme = scheme.to_lowercase();
        if !matches!(scheme.as_str(), "http" | "https") { return false; }
        if let Some(s) = &self.scheme { if *s != scheme { return false; } }
        authority.to_lowercase() == self.authority
    }
    #[cfg(test)]
    fn for_test(id: &str, origin: &str) -> Rp {
        let (scheme, authority) = split_origin(origin).unwrap();
        Rp { id: id.into(), authority: authority.into(), scheme: Some(scheme.into()) }
    }
}

// ── verification (pure: no I/O, so it is unit-tested with a software authenticator) ──

const UP: u8 = 0x01;
const UV: u8 = 0x04;
const BS: u8 = 0x10;
const AT: u8 = 0x40;

fn bad(m: &str) -> ApiError { ApiError::bad(m) }

fn check_client_data(raw: &[u8], typ: &str, challenge: &[u8], rp: &Rp) -> R<()> {
    let v: Value = serde_json::from_slice(raw).map_err(|_| bad("malformed client data"))?;
    if v["type"].as_str() != Some(typ) { return Err(bad("wrong ceremony type")); }
    if v["challenge"].as_str() != Some(B64.encode(challenge).as_str()) { return Err(bad("challenge mismatch")); }
    if !v["origin"].as_str().map_or(false, |o| rp.origin_ok(o)) { return Err(bad("this passkey request came from a different site")); }
    Ok(())
}

/// Returns (flags, signature counter) after checking the RP id hash and that the person was verified.
fn check_auth_data(ad: &[u8], rp: &Rp) -> R<(u8, u32)> {
    if ad.len() < 37 { return Err(bad("malformed authenticator data")); }
    if ad[..32] != Sha256::digest(rp.id.as_bytes())[..] { return Err(bad("passkey belongs to a different site")); }
    let flags = ad[32];
    if flags & UP == 0 { return Err(bad("the passkey was not used by a person present")); }
    if flags & UV == 0 { return Err(bad("the passkey did not verify you (PIN, fingerprint or face is required)")); }
    Ok((flags, u32::from_be_bytes([ad[33], ad[34], ad[35], ad[36]])))
}

fn cbor_get<'a>(m: &'a Cbor, key: i128) -> Option<&'a Cbor> {
    let Cbor::Map(items) = m else { return None };
    items.iter().find(|(k, _)| matches!(k, Cbor::Integer(i) if i128::from(*i) == key)).map(|(_, v)| v)
}
fn cbor_get_text<'a>(m: &'a Cbor, key: &str) -> Option<&'a Cbor> {
    let Cbor::Map(items) = m else { return None };
    items.iter().find(|(k, _)| matches!(k, Cbor::Text(t) if t == key)).map(|(_, v)| v)
}

pub struct NewCred { pub cred_id: Vec<u8>, pub pubkey: Vec<u8>, pub backed_up: bool }

pub fn verify_registration(rp: &Rp, challenge: &[u8], client_data: &[u8], attestation: &[u8]) -> R<NewCred> {
    check_client_data(client_data, "webauthn.create", challenge, rp)?;
    let att: Cbor = ciborium::de::from_reader(attestation).map_err(|_| bad("malformed attestation"))?;
    let Some(Cbor::Bytes(ad)) = cbor_get_text(&att, "authData") else { return Err(bad("attestation has no authenticator data")) };
    let (flags, _) = check_auth_data(ad, rp)?;
    if flags & AT == 0 || ad.len() < 55 { return Err(bad("no credential in the attestation")); }
    let id_len = u16::from_be_bytes([ad[53], ad[54]]) as usize;
    if id_len == 0 || id_len > 1023 || ad.len() < 55 + id_len { return Err(bad("malformed credential id")); }
    let cred_id = ad[55..55 + id_len].to_vec();
    // the COSE key follows; anything after it (extensions) is ignored
    let key: Cbor = ciborium::de::from_reader(&ad[55 + id_len..]).map_err(|_| bad("malformed public key"))?;
    let int = |k: i128| match cbor_get(&key, k) { Some(Cbor::Integer(i)) => Some(i128::from(*i)), _ => None };
    if int(1) != Some(2) || int(3) != Some(-7) || int(-1) != Some(1) {
        return Err(bad("this passkey uses an unsupported algorithm (Stash supports ES256)"));
    }
    let (Some(Cbor::Bytes(x)), Some(Cbor::Bytes(y))) = (cbor_get(&key, -2), cbor_get(&key, -3)) else { return Err(bad("malformed public key")) };
    if x.len() != 32 || y.len() != 32 { return Err(bad("malformed public key")); }
    let mut sec1 = vec![4u8];
    sec1.extend_from_slice(x);
    sec1.extend_from_slice(y);
    VerifyingKey::from_sec1_bytes(&sec1).map_err(|_| bad("invalid public key"))?;
    Ok(NewCred { cred_id, pubkey: sec1, backed_up: flags & BS != 0 })
}

/// Returns the authenticator's signature counter.
pub fn verify_assertion(rp: &Rp, challenge: &[u8], pubkey: &[u8], client_data: &[u8], auth_data: &[u8], sig: &[u8]) -> R<u32> {
    check_client_data(client_data, "webauthn.get", challenge, rp)?;
    let (_, counter) = check_auth_data(auth_data, rp)?;
    let vk = VerifyingKey::from_sec1_bytes(pubkey).map_err(|_| ApiError::internal("stored passkey is unreadable"))?;
    let mut sig = Signature::from_der(sig).map_err(|_| bad("malformed signature"))?;
    if let Some(n) = sig.normalize_s() { sig = n; }
    let mut msg = auth_data.to_vec();
    msg.extend_from_slice(&Sha256::digest(client_data));
    vk.verify(&msg, &sig).map_err(|_| ApiError::unauthorized("passkey signature did not verify"))?;
    Ok(counter)
}

fn dec(s: &str) -> R<Vec<u8>> { B64.decode(s.trim_end_matches('=')).map_err(|_| bad("malformed passkey data")) }

// ── registration (signed in) ──

#[derive(Deserialize)]
pub struct RegBegin { pub password: String }

pub async fn register_begin(State(app): State<App>, headers: HeaderMap, SessionAuth(p, _): SessionAuth, Json(b): Json<RegBegin>) -> R<Json<Value>> {
    app.rate_limit(&format!("pk-reg:{}", p.user_id), 20, 600)?;
    let rp = Rp::from_request(&app, &headers)?;
    let uid = p.user_id;
    // a stolen session must not be able to plant a passkey that outlives it, so this asks for the password again
    let hash: String = app.rd(move |c| Ok(c.query_row("SELECT pw_hash FROM users WHERE id=?", [uid], |r| r.get(0))?)).await?;
    let pw = b.password.clone();
    if !crate::fs_api::blocking(move || Ok(auth::verify_password(&pw, &hash))).await? { return Err(ApiError::forbidden("password is incorrect")); }
    let existing: Vec<(String, String)> = app.rd(move |c| {
        Ok(c.prepare("SELECT cred_id,transports FROM passkeys WHERE user_id=?")?.query_map([uid], |r| Ok((r.get(0)?, r.get(1)?)))?.flatten().collect())
    }).await?;
    if existing.len() as i64 >= MAX_PASSKEYS { return Err(ApiError::conflict(format!("you can have at most {MAX_PASSKEYS} passkeys"))); }
    let (id, ch) = new_challenge(Purpose::Register(uid))?;
    let exclude: Vec<Value> = existing.iter().map(|(c, t)| json!({"type": "public-key", "id": c, "transports": serde_json::from_str::<Value>(t).unwrap_or(json!([]))})).collect();
    Ok(Json(json!({"challenge_id": id, "publicKey": {
        "rp": {"id": rp.id, "name": "Stash"},
        "user": {"id": B64.encode(uid.to_be_bytes()), "name": p.name, "displayName": p.name},
        "challenge": B64.encode(ch),
        "pubKeyCredParams": [{"type": "public-key", "alg": -7}],
        "timeout": 300000,
        "attestation": "none",
        "excludeCredentials": exclude,
        "authenticatorSelection": {"residentKey": "required", "requireResidentKey": true, "userVerification": "required"},
    }})))
}

#[derive(Deserialize)]
pub struct AttResp {
    #[serde(rename = "clientDataJSON")] pub client_data_json: String,
    #[serde(rename = "attestationObject")] pub attestation_object: String,
    #[serde(default)] pub transports: Vec<String>,
}
#[derive(Deserialize)]
pub struct RegFinish { pub challenge_id: String, pub id: String, pub response: AttResp, pub name: Option<String> }

pub async fn register_finish(State(app): State<App>, headers: HeaderMap, SessionAuth(p, _): SessionAuth, Json(b): Json<RegFinish>) -> R<Json<Value>> {
    let rp = Rp::from_request(&app, &headers)?;
    let pend = take_challenge(&b.challenge_id)?;
    if pend.purpose != Purpose::Register(p.user_id) { return Err(bad("that attempt belongs to someone else")); }
    let cred = verify_registration(&rp, &pend.challenge, &dec(&b.response.client_data_json)?, &dec(&b.response.attestation_object)?)?;
    if B64.encode(&cred.cred_id) != b.id.trim_end_matches('=') { return Err(bad("credential id mismatch")); }
    let name = b.name.as_deref().map(str::trim).filter(|n| !n.is_empty()).unwrap_or("Passkey").chars().take(60).collect::<String>();
    let transports = serde_json::to_string(&b.response.transports.iter().filter(|t| t.len() < 16).take(6).collect::<Vec<_>>()).unwrap_or("[]".into());
    let (uid, cid, name2) = (p.user_id, b.id.trim_end_matches('=').to_string(), name.clone());
    let id = app.wr(move |c| {
        let n: i64 = c.query_row("SELECT COUNT(*) FROM passkeys WHERE user_id=?", [uid], |r| r.get(0))?;
        if n >= MAX_PASSKEYS { return Err(ApiError::conflict(format!("you can have at most {MAX_PASSKEYS} passkeys"))); }
        c.execute("INSERT INTO passkeys(user_id,cred_id,pubkey,name,transports,backed_up,created_at) VALUES(?,?,?,?,?,?,?)",
            params![uid, cid, cred.pubkey, name2, transports, cred.backed_up as i64, now()]).map_err(|e| match e {
            rusqlite::Error::SqliteFailure(f, _) if f.code == rusqlite::ErrorCode::ConstraintViolation => ApiError::conflict("that passkey is already registered"),
            e => e.into(),
        })?;
        Ok(c.last_insert_rowid())
    }).await?;
    app.audit(&p.name, "passkey.add", &name, &p.ip, "");
    Ok(Json(json!({"ok": true, "id": id, "name": name})))
}

// ── managing them ──

pub async fn list(State(app): State<App>, Auth(p): Auth) -> R<Json<Value>> {
    let uid = p.user_id;
    app.rd(move |c| {
        let items: Vec<Value> = c.prepare("SELECT id,name,created_at,last_used_at,backed_up FROM passkeys WHERE user_id=? ORDER BY id")?
            .query_map([uid], |r| Ok(json!({"id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)?, "created_at": r.get::<_, i64>(2)?,
                "last_used_at": r.get::<_, Option<i64>>(3)?, "synced": r.get::<_, i64>(4)? != 0})))?.flatten().collect();
        Ok(Json(json!({"items": items})))
    }).await
}

#[derive(Deserialize)]
pub struct Rename { pub name: String }

pub async fn rename(State(app): State<App>, SessionAuth(p, _): SessionAuth, AxPath(id): AxPath<i64>, Json(b): Json<Rename>) -> R<Json<Value>> {
    let name = b.name.trim().chars().take(60).collect::<String>();
    if name.is_empty() { return Err(bad("name required")); }
    let uid = p.user_id;
    let n = app.wr(move |c| Ok(c.execute("UPDATE passkeys SET name=? WHERE id=? AND user_id=?", params![name, id, uid])?)).await?;
    if n == 0 { return Err(ApiError::not_found("passkey not found")); }
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
pub struct PwBody { pub password: String }

pub async fn remove(State(app): State<App>, SessionAuth(p, _): SessionAuth, AxPath(id): AxPath<i64>, Json(b): Json<PwBody>) -> R<Json<Value>> {
    app.rate_limit(&format!("pk-del:{}", p.user_id), 20, 600)?;
    let uid = p.user_id;
    let hash: String = app.rd(move |c| Ok(c.query_row("SELECT pw_hash FROM users WHERE id=?", [uid], |r| r.get(0))?)).await?;
    let pw = b.password.clone();
    if !crate::fs_api::blocking(move || Ok(auth::verify_password(&pw, &hash))).await? { return Err(ApiError::forbidden("password is incorrect")); }
    let n = app.wr(move |c| Ok(c.execute("DELETE FROM passkeys WHERE id=? AND user_id=?", params![id, uid])?)).await?;
    if n == 0 { return Err(ApiError::not_found("passkey not found")); }
    app.audit(&p.name, "passkey.remove", &id.to_string(), &p.ip, "");
    Ok(Json(json!({"ok": true})))
}

// ── signing in ──

#[derive(Deserialize, Default)]
pub struct LoginBegin { pub ticket: Option<String> }

pub async fn login_begin(State(app): State<App>, headers: HeaderMap, ip: ClientIp, Json(b): Json<LoginBegin>) -> R<Json<Value>> {
    app.rate_limit(&format!("pk-begin:{}", ip.0), 60, 300)?;
    let rp = Rp::from_request(&app, &headers)?;
    let mut uid = None;
    if let Some(t) = &b.ticket {
        let mut m = tickets().lock();
        let tk = m.get_mut(t).filter(|tk| tk.exp > now()).ok_or_else(|| ApiError::unauthorized("sign-in expired, enter your password again"))?;
        tk.tries += 1;
        if tk.tries > 10 { m.remove(t); return Err(ApiError::too_many("too many attempts, enter your password again")); }
        uid = Some(tk.uid);
    }
    let allow: Vec<Value> = match uid {
        Some(u) => app.rd(move |c| Ok(c.prepare("SELECT cred_id,transports FROM passkeys WHERE user_id=?")?
            .query_map([u], |r| Ok(json!({"type": "public-key", "id": r.get::<_, String>(0)?, "transports": serde_json::from_str::<Value>(&r.get::<_, String>(1)?).unwrap_or(json!([]))})))?.flatten().collect())).await?,
        None => vec![], // usernameless: the device offers whichever passkeys it holds for this site
    };
    let (id, ch) = new_challenge(Purpose::Login(uid))?;
    Ok(Json(json!({"challenge_id": id, "publicKey": {
        "rpId": rp.id, "challenge": B64.encode(ch), "timeout": 300000, "userVerification": "required", "allowCredentials": allow,
    }})))
}

#[derive(Deserialize)]
pub struct AssertResp {
    #[serde(rename = "clientDataJSON")] pub client_data_json: String,
    #[serde(rename = "authenticatorData")] pub authenticator_data: String,
    pub signature: String,
    #[serde(rename = "userHandle", default)] pub user_handle: Option<String>,
}
#[derive(Deserialize)]
pub struct LoginFinish {
    pub challenge_id: String, pub id: String, pub response: AssertResp,
    pub ticket: Option<String>, pub tokens: Option<bool>,
}

pub async fn login_finish(State(app): State<App>, headers: HeaderMap, ip: ClientIp, Json(b): Json<LoginFinish>) -> R<Response> {
    app.rate_limit(&format!("pk-finish:{}", ip.0), 40, 300)?;
    let rp = Rp::from_request(&app, &headers)?;
    let pend = take_challenge(&b.challenge_id)?;
    let Purpose::Login(bound) = pend.purpose else { return Err(bad("wrong kind of attempt")) };
    let cid = b.id.trim_end_matches('=').to_string();
    let cid2 = cid.clone();
    let row = app.rd(move |c| Ok(c.query_row(
        "SELECT p.id,p.user_id,p.pubkey,p.sign_count,u.name,u.disabled FROM passkeys p JOIN users u ON u.id=p.user_id WHERE p.cred_id=?",
        [cid2], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, Vec<u8>>(2)?, r.get::<_, i64>(3)?, r.get::<_, String>(4)?, r.get::<_, i64>(5)?))).ok())).await?;
    let fail = |why: &str| { app.audit("", "login.failed", &cid, &ip.0, why); ApiError::unauthorized("that passkey was not accepted") };
    let Some((pk_id, uid, pubkey, stored, name, disabled)) = row else { return Err(fail("unknown passkey")) };
    if disabled != 0 { return Err(fail("user disabled")); }
    if let Some(u) = bound {
        if u != uid { return Err(fail("passkey belongs to another user")); }
    }
    if let Some(h) = &b.response.user_handle {
        // for a usernameless sign-in the device says whose passkey this is; it must agree with our record
        if !h.is_empty() && dec(h)? != uid.to_be_bytes() { return Err(fail("user handle mismatch")); }
    }
    let counter = verify_assertion(&rp, &pend.challenge, &pubkey, &dec(&b.response.client_data_json)?, &dec(&b.response.authenticator_data)?, &dec(&b.response.signature)?)
        .map_err(|e| { app.audit(&name, "login.failed", &name, &ip.0, "bad passkey"); e })?;
    // a counter that goes backwards means the credential was cloned (many synced passkeys always report 0, which is fine)
    if (counter != 0 || stored != 0) && (counter as i64) <= stored { return Err(fail("signature counter went backwards")); }
    if let Some(t) = &b.ticket {
        let mut m = tickets().lock();
        match m.get(t) { Some(tk) if tk.uid == uid && tk.exp > now() => { m.remove(t); } _ => return Err(ApiError::unauthorized("sign-in expired, enter your password again")) }
    } else if bound.is_some() {
        return Err(fail("missing ticket"));
    }
    app.wr(move |c| { c.execute("UPDATE passkeys SET sign_count=?, last_used_at=? WHERE id=?", params![counter as i64, now(), pk_id])?; Ok(()) }).await?;
    let how = if bound.is_some() { "passkey as second factor" } else { "passkey" };
    auth::finish_login(&app, &headers, &ip.0, uid, &name, b.tokens == Some(true), how)
}

#[cfg(test)]
mod tests {
    use super::*;
    use p256::ecdsa::{signature::Signer, SigningKey};

    // A software authenticator: enough of CTAP to make credentials and signatures the way a browser would deliver them.
    struct Dev { sk: SigningKey, cred_id: Vec<u8> }
    fn cbor(v: &Cbor) -> Vec<u8> { let mut o = vec![]; ciborium::ser::into_writer(v, &mut o).unwrap(); o }
    fn client_data(typ: &str, ch: &[u8], origin: &str) -> Vec<u8> {
        serde_json::to_vec(&json!({"type": typ, "challenge": B64.encode(ch), "origin": origin, "crossOrigin": false})).unwrap()
    }
    fn auth_data(rp_id: &str, flags: u8, counter: u32, attested: Option<&Dev>) -> Vec<u8> {
        let mut d = Sha256::digest(rp_id.as_bytes()).to_vec();
        d.push(flags);
        d.extend(counter.to_be_bytes());
        if let Some(dev) = attested {
            d.extend([0u8; 16]);
            d.extend((dev.cred_id.len() as u16).to_be_bytes());
            d.extend(&dev.cred_id);
            let pt = dev.sk.verifying_key().to_encoded_point(false);
            let key = Cbor::Map(vec![
                (Cbor::Integer(1.into()), Cbor::Integer(2.into())), (Cbor::Integer(3.into()), Cbor::Integer((-7).into())),
                (Cbor::Integer((-1).into()), Cbor::Integer(1.into())),
                (Cbor::Integer((-2).into()), Cbor::Bytes(pt.x().unwrap().to_vec())), (Cbor::Integer((-3).into()), Cbor::Bytes(pt.y().unwrap().to_vec())),
            ]);
            d.extend(cbor(&key));
        }
        d
    }
    fn attestation(ad: Vec<u8>) -> Vec<u8> {
        cbor(&Cbor::Map(vec![(Cbor::Text("fmt".into()), Cbor::Text("none".into())), (Cbor::Text("attStmt".into()), Cbor::Map(vec![])), (Cbor::Text("authData".into()), Cbor::Bytes(ad))]))
    }
    fn dev() -> Dev { Dev { sk: SigningKey::random(&mut rand::rngs::OsRng), cred_id: vec![7; 32] } }
    const ORIGIN: &str = "https://files.example.com";

    #[test]
    fn registers_and_signs_in() {
        let rp = Rp::for_test("files.example.com", ORIGIN);
        let d = dev();
        let ch = [1u8; 32];
        let reg = verify_registration(&rp, &ch, &client_data("webauthn.create", &ch, ORIGIN), &attestation(auth_data(&rp.id, UP | UV | AT | BS, 0, Some(&d)))).unwrap();
        assert_eq!(reg.cred_id, d.cred_id);
        assert!(reg.backed_up);

        let ch2 = [2u8; 32];
        let (cd, ad) = (client_data("webauthn.get", &ch2, ORIGIN), auth_data(&rp.id, UP | UV, 5, None));
        let mut msg = ad.clone();
        msg.extend(Sha256::digest(&cd));
        let sig: Signature = d.sk.sign(&msg);
        assert_eq!(verify_assertion(&rp, &ch2, &reg.pubkey, &cd, &ad, sig.to_der().as_bytes()).unwrap(), 5);

        // every way it should fail
        assert!(verify_assertion(&rp, &[9u8; 32], &reg.pubkey, &cd, &ad, sig.to_der().as_bytes()).is_err(), "wrong challenge");
        let other = Rp::for_test("evil.example.com", "https://evil.example.com");
        assert!(verify_assertion(&other, &ch2, &reg.pubkey, &cd, &ad, sig.to_der().as_bytes()).is_err(), "wrong site");
        let mut tampered = ad.clone(); tampered[36] ^= 1;
        assert!(verify_assertion(&rp, &ch2, &reg.pubkey, &cd, &tampered, sig.to_der().as_bytes()).is_err(), "tampered auth data");
        let wrong: Signature = dev().sk.sign(&msg);
        assert!(verify_assertion(&rp, &ch2, &reg.pubkey, &cd, &ad, wrong.to_der().as_bytes()).is_err(), "someone else's key");
        let (cd_create, _) = (client_data("webauthn.create", &ch2, ORIGIN), ());
        assert!(verify_assertion(&rp, &ch2, &reg.pubkey, &cd_create, &ad, sig.to_der().as_bytes()).is_err(), "wrong ceremony type");
    }

    #[test]
    fn insists_on_a_verified_person_and_the_right_origin() {
        let rp = Rp::for_test("files.example.com", ORIGIN);
        let d = dev();
        let ch = [3u8; 32];
        let reg = |flags: u8, origin: &str| verify_registration(&rp, &ch, &client_data("webauthn.create", &ch, origin), &attestation(auth_data(&rp.id, flags, 0, Some(&d))));
        assert!(reg(UP | UV | AT, ORIGIN).is_ok());
        assert!(reg(UP | AT, ORIGIN).is_err(), "no user verification");
        assert!(reg(UV | AT, ORIGIN).is_err(), "no user presence");
        assert!(reg(UP | UV, ORIGIN).is_err(), "no credential data");
        assert!(reg(UP | UV | AT, "https://files.example.com.evil.net").is_err(), "lookalike origin");
        assert!(reg(UP | UV | AT, "http://files.example.com").is_err(), "wrong scheme when base_url pins https");
    }

    #[test]
    fn origin_follows_the_host_when_base_url_is_unset() {
        let rp = Rp { id: "nas.local".into(), authority: "nas.local:8080".into(), scheme: None };
        assert!(rp.origin_ok("http://nas.local:8080") && rp.origin_ok("https://nas.local:8080"));
        assert!(!rp.origin_ok("http://nas.local:9999") && !rp.origin_ok("ftp://nas.local:8080") && !rp.origin_ok("nas.local:8080"));
        assert_eq!(host_of("[::1]:8080"), "::1");
        assert_eq!(host_of("nas.local:8080"), "nas.local");
    }
}
