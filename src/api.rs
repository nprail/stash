//! Router assembly, embedded SPA, security headers, OpenAPI document.

use crate::app::*;
use crate::{admin, ask, auth, editor, fs_api, hooks, mcp, passkeys, shares, usershares};
use axum::body::Body;
use axum::extract::DefaultBodyLimit;
use axum::http::{header, HeaderValue, StatusCode, Uri};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{delete, get, patch, post, put};
use axum::{Json, Router};
use rust_embed::RustEmbed;
use serde_json::{json, Value};
use tower_http::compression::predicate::{DefaultPredicate, NotForContentType, Predicate};
use tower_http::compression::CompressionLayer;
use tower_http::set_header::SetResponseHeaderLayer;

#[derive(RustEmbed)]
#[folder = "web/dist"]
struct Assets;

const CSP: &str = "default-src 'self'; img-src 'self' data: blob:; media-src 'self' blob:; style-src 'self' 'unsafe-inline'; \
script-src 'self'; connect-src 'self'; frame-src 'self'; object-src 'self'; font-src 'self' data:; base-uri 'self'; form-action 'self'; frame-ancestors 'self'";

async fn static_handler(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    let candidate = if path.is_empty() { "index.html" } else { path };
    let (file, is_index) = match Assets::get(candidate) {
        Some(f) => (f, candidate == "index.html"),
        None => {
            // unknown API paths must 404 as JSON, never fall through to the SPA
            // (app routes may contain dots: /files/v1.2, /edit/report.docx; only other dotted paths are missing static files)
            const APP_ROUTES: &[&str] = &["files", "edit", "s", "search", "shared", "shared-with-me", "recent", "trash", "admin", "login", "setup", "app-signin"];
            let first = path.split('/').next().unwrap_or("");
            if path.starts_with("api/") || path == "mcp" || (path.contains('.') && !APP_ROUTES.contains(&first)) {
                return (StatusCode::NOT_FOUND, Json(json!({"error": "not_found", "message": "not found"}))).into_response();
            }
            match Assets::get("index.html") { Some(f) => (f, true), None => return (StatusCode::NOT_FOUND, "UI not built — run `npm run build` in web/").into_response() }
        }
    };
    let mime = mime_guess::from_path(if is_index { "index.html" } else { candidate }).first_or_octet_stream();
    let cache = if candidate.starts_with("assets/") { "public, max-age=31536000, immutable" } else { "no-cache" };
    Response::builder()
        .header(header::CONTENT_TYPE, mime.as_ref())
        .header(header::CACHE_CONTROL, cache)
        .body(Body::from(file.data.into_owned())).unwrap()
}

async fn health() -> Json<Value> { Json(json!({"ok": true, "version": env!("CARGO_PKG_VERSION")})) }

pub fn router(app: App) -> Router {
    let v1 = Router::new()
        // auth
        .route("/auth/status", get(auth::status))
        .route("/auth/setup", post(auth::setup))
        .route("/auth/login", post(auth::login))
        .route("/auth/logout", post(auth::logout))
        .route("/auth/me", get(auth::me))
        .route("/auth/password", post(auth::change_password))
        .route("/auth/totp/setup", post(auth::totp_setup))
        .route("/auth/totp/enable", post(auth::totp_enable))
        .route("/auth/totp/disable", post(auth::totp_disable))
        .route("/auth/refresh", post(auth::refresh))
        .route("/auth/revoke", post(auth::revoke))
        .route("/auth/app-code", post(auth::app_code))
        .route("/auth/app-token", post(auth::app_token))
        .route("/auth/passkeys", get(passkeys::list))
        .route("/auth/passkeys/register/begin", post(passkeys::register_begin))
        .route("/auth/passkeys/register/finish", post(passkeys::register_finish))
        .route("/auth/passkeys/login/begin", post(passkeys::login_begin))
        .route("/auth/passkeys/login/finish", post(passkeys::login_finish))
        .route("/auth/passkeys/:id", patch(passkeys::rename).delete(passkeys::remove))
        // files
        .route("/drives", get(fs_api::drives))
        .route("/files", get(fs_api::list))
        .route("/files/info", get(fs_api::info))
        .route("/files/content", get(fs_api::content).put(fs_api::put_content))
        .route("/files/thumb", get(fs_api::thumb))
        .route("/files/text", get(fs_api::text_preview))
        .route("/files/zip", get(fs_api::zip_download))
        .route("/docs/open", get(editor::open))
        .route("/docs/save", put(editor::save).layer(DefaultBodyLimit::max(48 * 1024 * 1024)))
        .route("/docs/new", post(editor::create))
        .route("/files/move", post(fs_api::move_items))
        .route("/files/copy", post(fs_api::copy_items))
        .route("/files/rename", post(fs_api::rename))
        .route("/files/delete", post(fs_api::delete_items))
        .route("/files/mkdir", post(fs_api::mkdir))
        .route("/recent", get(fs_api::recent))
        .route("/trash", get(fs_api::trash_list))
        .route("/trash/restore", post(fs_api::trash_restore))
        .route("/trash/empty", post(fs_api::trash_empty))
        .route("/trash/:id", delete(fs_api::trash_delete))
        .route("/uploads", post(fs_api::upload_create))
        .route("/uploads/:id", get(fs_api::upload_status).patch(fs_api::upload_patch).delete(fs_api::upload_cancel))
        // search + ask
        .route("/search", get(admin::search))
        .route("/ask", post(ask::ask))
        // shares
        .route("/directory/users", get(usershares::directory))
        .route("/shares/users", get(usershares::list).post(usershares::create))
        .route("/shares/users/:id", patch(usershares::patch).delete(usershares::remove))
        .route("/shares", get(shares::list).post(shares::create))
        .route("/shares/:id", patch(shares::patch).delete(shares::revoke))
        .route("/public/shares/:token", get(shares::info))
        .route("/public/shares/:token/auth", post(shares::auth))
        .route("/public/shares/:token/list", get(shares::list_dir))
        .route("/public/shares/:token/content", get(shares::content))
        .route("/public/shares/:token/zip", get(shares::zip))
        .route("/public/shares/:token/thumb", get(shares::thumb))
        .route("/public/shares/:token/upload", put(shares::upload))
        // admin
        .route("/index/status", get(admin::index_status))
        .route("/index/pause", post(admin::pause))
        .route("/index/resume", post(admin::resume))
        .route("/index/rescan", post(admin::rescan))
        .route("/index/reindex", post(admin::reindex))
        .route("/admin/settings", get(admin::get_settings).put(admin::put_settings))
        .route("/admin/audit", get(admin::audit))
        .route("/users", get(auth::users_list).post(auth::user_create))
        .route("/users/:id", patch(auth::user_patch).delete(auth::user_delete))
        .route("/users/:id/grants", put(auth::grants_put))
        .route("/tokens", get(auth::tokens_list).post(auth::token_create))
        .route("/tokens/:id", delete(auth::token_revoke))
        .route("/webhooks", get(hooks::list).post(hooks::create))
        .route("/webhooks/:id", patch(hooks::patch).delete(hooks::delete))
        .route("/webhooks/:id/deliveries", get(hooks::deliveries))
        .route("/webhooks/:id/test", post(hooks::test))
        .route("/webhooks/deliveries/:id/retry", post(hooks::retry));

    let compress = CompressionLayer::new().compress_when(
        DefaultPredicate::new()
            .and(NotForContentType::const_new("video/"))
            .and(NotForContentType::const_new("audio/"))
            .and(NotForContentType::const_new("application/zip"))
            .and(NotForContentType::const_new("application/pdf"))
            .and(NotForContentType::const_new("application/octet-stream")),
    );

    Router::new()
        .nest("/api/v1", v1)
        .route("/api/openapi.json", get(openapi_json))
        .route("/api/docs", get(docs_page))
        .route("/api/docs.js", get(docs_js))
        .route("/health", get(health))
        .route("/mcp", post(mcp::http).get(mcp::http_get))
        .fallback(static_handler)
        .layer(DefaultBodyLimit::disable())
        .layer(compress)
        .layer(SetResponseHeaderLayer::if_not_present(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(CSP)))
        .layer(SetResponseHeaderLayer::overriding(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff")))
        .layer(SetResponseHeaderLayer::overriding(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer")))
        .layer(SetResponseHeaderLayer::overriding(header::X_FRAME_OPTIONS, HeaderValue::from_static("SAMEORIGIN")))
        .layer(SetResponseHeaderLayer::overriding(axum::http::HeaderName::from_static("permissions-policy"), HeaderValue::from_static("camera=(), microphone=(), geolocation=()")))
        .with_state(app)
}

// ───────────────────────── OpenAPI ─────────────────────────

/// (method, path, tag, summary, query params, request schema, response schema)
type RouteDoc = (&'static str, &'static str, &'static str, &'static str, &'static str, &'static str, &'static str);

const ROUTES: &[RouteDoc] = &[
    ("get", "/auth/status", "auth", "Is first-run setup needed?", "", "", "AuthStatus"),
    ("post", "/auth/setup", "auth", "Create the first admin (only when no users exist)", "", "Credentials", "Ok"),
    ("post", "/auth/login", "auth", "Sign in (sets HTTP-only session cookie)", "", "Credentials", "Ok"),
    ("post", "/auth/logout", "auth", "Sign out", "", "", "Ok"),
    ("get", "/auth/me", "auth", "Current user, CSRF token and feature flags", "", "", "Me"),
    ("post", "/auth/password", "auth", "Change your password", "", "PasswordChange", "Ok"),
    ("post", "/auth/totp/setup", "auth", "Generate a TOTP secret", "", "", "TotpSetup"),
    ("post", "/auth/totp/enable", "auth", "Enable TOTP with a valid code", "", "CodeBody", "Ok"),
    ("post", "/auth/totp/disable", "auth", "Disable TOTP (requires password)", "", "CodeBody", "Ok"),
    ("post", "/auth/refresh", "auth", "Exchange a refresh token for a new access + refresh token (the old refresh token stops working)", "", "RefreshRequest", "TokenPair"),
    ("post", "/auth/app-code", "auth", "Native apps: turn the signed-in browser session into a one-time code bound to a PKCE challenge", "", "AppCodeRequest", ""),
    ("post", "/auth/app-token", "auth", "Native apps: redeem the one-time code with the PKCE verifier for an access + refresh token pair", "", "AppTokenRequest", "TokenPair"),
    ("post", "/auth/revoke", "auth", "End a token sign-in (revokes the refresh token and its access tokens)", "", "RefreshRequest", "Ok"),
    ("get", "/auth/passkeys", "auth", "List your passkeys", "", "", ""),
    ("post", "/auth/passkeys/register/begin", "auth", "Start adding a passkey (asks for your password); returns WebAuthn creation options", "", "PasswordBody", ""),
    ("post", "/auth/passkeys/register/finish", "auth", "Finish adding a passkey with the browser's attestation", "", "", "Ok"),
    ("post", "/auth/passkeys/login/begin", "auth", "Start a passkey sign-in; returns WebAuthn request options", "", "", ""),
    ("post", "/auth/passkeys/login/finish", "auth", "Finish a passkey sign-in with the browser's assertion (sets the session cookie, or returns tokens with `tokens: true`)", "", "", "Ok"),
    ("patch", "/auth/passkeys/{id}", "auth", "Rename a passkey", "", "", "Ok"),
    ("delete", "/auth/passkeys/{id}", "auth", "Remove a passkey (requires password)", "", "PasswordBody", "Ok"),
    ("get", "/drives", "files", "List drives you can access", "", "", "Drives"),
    ("get", "/files", "files", "List a folder (keyset pagination)", "path,sort,order,cursor,limit,q,type", "", "ListResponse"),
    ("get", "/files/info", "files", "File metadata (optionally content hash)", "path,hash", "", "FileInfo"),
    ("get", "/files/content", "files", "Download/stream a file (Range supported)", "path,download", "", ""),
    ("put", "/files/content", "files", "Write a file atomically (temp + rename)", "path,overwrite,mkdirs", "", "WriteResult"),
    ("get", "/files/thumb", "files", "Thumbnail (image / video poster)", "path,w", "", ""),
    ("get", "/files/text", "files", "Extracted text of a PDF/Office file", "path", "", "TextPreview"),
    ("get", "/files/zip", "files", "Stream a ZIP of one or more paths (repeat `path`)", "path", "", ""),
    ("post", "/files/move", "files", "Move items into a folder", "", "MoveBody", "OpResult"),
    ("post", "/files/copy", "files", "Copy items into a folder", "", "MoveBody", "OpResult"),
    ("post", "/files/rename", "files", "Rename an item", "", "RenameBody", "PathResult"),
    ("post", "/files/delete", "files", "Move items to the trash", "", "DeleteBody", "OpResult"),
    ("post", "/files/mkdir", "files", "Create a folder", "", "MkdirBody", "PathResult"),
    ("get", "/recent", "files", "Recently modified files", "limit", "", "ListResponse"),
    ("get", "/trash", "trash", "List trashed items", "", "", "TrashList"),
    ("post", "/trash/restore", "trash", "Restore trashed items", "", "IdsBody", "Restored"),
    ("post", "/trash/empty", "trash", "Permanently delete everything you can in the trash", "", "", "Purged"),
    ("delete", "/trash/{id}", "trash", "Permanently delete one trashed item", "", "", "Ok"),
    ("post", "/uploads", "uploads", "Start a resumable upload", "", "NewUpload", "UploadState"),
    ("get", "/uploads/{id}", "uploads", "Get upload offset (resume)", "", "", "UploadState"),
    ("patch", "/uploads/{id}", "uploads", "Append a chunk (header Upload-Offset)", "", "", "UploadState"),
    ("delete", "/uploads/{id}", "uploads", "Cancel an upload", "", "", "Ok"),
    ("get", "/search", "search", "Search names, content or hybrid", "q,mode,type,ext,folder,after,before,min_size,max_size,limit", "", "SearchResult"),
    ("post", "/ask", "search", "Ask a question (SSE stream: sources, delta, done)", "", "AskBody", ""),
    ("get", "/shares", "shares", "List share links", "path,all", "", "ShareList"),
    ("post", "/shares", "shares", "Create a share link", "", "NewShare", "ShareCreated"),
    ("patch", "/shares/{id}", "shares", "Update a share link", "", "SharePatch", "Ok"),
    ("delete", "/shares/{id}", "shares", "Revoke a share link", "", "", "Ok"),
    ("get", "/public/shares/{token}", "public", "Share info (no auth)", "", "", "PublicShare"),
    ("post", "/public/shares/{token}/auth", "public", "Unlock a password-protected share", "", "PasswordBody", "Ok"),
    ("get", "/public/shares/{token}/list", "public", "List a shared folder", "path", "", "PublicList"),
    ("get", "/public/shares/{token}/content", "public", "Download a shared file", "path,download", "", ""),
    ("get", "/public/shares/{token}/zip", "public", "Download a shared folder as ZIP", "path", "", ""),
    ("get", "/public/shares/{token}/thumb", "public", "Thumbnail of a shared image", "path,w", "", ""),
    ("put", "/public/shares/{token}/upload", "public", "Upload into an upload-only share", "name", "", "Ok"),
    ("get", "/directory/users", "shares", "People you can share with (active users)", "", "", ""),
    ("get", "/shares/users", "shares", "Shared with you, and shared by you, with other users", "", "", ""),
    ("post", "/shares/users", "shares", "Share a file or folder with another user (read or write)", "", "UserShareRequest", ""),
    ("patch", "/shares/users/{id}", "shares", "Change the access level of a share with a user", "", "UserSharePatch", "Ok"),
    ("delete", "/shares/users/{id}", "shares", "Stop sharing (owner), or leave a share (recipient)", "", "", "Ok"),
    ("get", "/docs/open", "docs", "Open a .txt, .md or .docx file as editor HTML (with an etag and warnings about anything the editor cannot keep)", "path", "", ""),
    ("put", "/docs/save", "docs", "Save editor HTML back into a .txt, .md or .docx file; 409 if it changed since it was opened (`force` or `copy` to proceed)", "path", "DocSave", ""),
    ("post", "/docs/new", "docs", "Create a blank .txt, .md or .docx document", "", "DocNew", ""),
    ("get", "/index/status", "index", "Index progress, queue, model info", "", "", "IndexStatus"),
    ("post", "/index/pause", "index", "Pause indexing", "", "", "Ok"),
    ("post", "/index/resume", "index", "Resume indexing", "", "", "Ok"),
    ("post", "/index/rescan", "index", "Run a full reconcile scan now", "", "", "Ok"),
    ("post", "/index/reindex", "index", "Re-extract and re-embed everything", "", "", "Ok"),
    ("get", "/admin/settings", "admin", "Runtime settings", "", "", ""),
    ("put", "/admin/settings", "admin", "Update runtime settings (AI provider, semantic, governor)", "", "SettingsPatch", "Ok"),
    ("get", "/admin/audit", "admin", "Audit log", "limit,before,action", "", ""),
    ("get", "/users", "admin", "List users and grants", "", "", ""),
    ("post", "/users", "admin", "Create a user", "", "NewUser", ""),
    ("patch", "/users/{id}", "admin", "Update a user", "", "", "Ok"),
    ("delete", "/users/{id}", "admin", "Delete a user", "", "", "Ok"),
    ("put", "/users/{id}/grants", "admin", "Replace a user's per-folder grants", "", "GrantList", "Ok"),
    ("get", "/tokens", "tokens", "List API tokens", "all", "", "TokenList"),
    ("post", "/tokens", "tokens", "Create an API token (secret shown once)", "", "NewToken", "TokenCreated"),
    ("delete", "/tokens/{id}", "tokens", "Revoke an API token", "", "", "Ok"),
    ("get", "/webhooks", "webhooks", "List webhooks", "", "", ""),
    ("post", "/webhooks", "webhooks", "Create a webhook (secret shown once)", "", "NewHook", ""),
    ("patch", "/webhooks/{id}", "webhooks", "Update a webhook", "", "", "Ok"),
    ("delete", "/webhooks/{id}", "webhooks", "Delete a webhook", "", "", "Ok"),
    ("get", "/webhooks/{id}/deliveries", "webhooks", "Delivery log", "limit", "", ""),
    ("post", "/webhooks/{id}/test", "webhooks", "Send a ping event", "", "", "Ok"),
    ("post", "/webhooks/deliveries/{id}/retry", "webhooks", "Retry a delivery", "", "", "Ok"),
];

fn schemas() -> Value {
    let s = |t: &str| json!({"type": t});
    let obj = |props: Value, req: &[&str]| json!({"type": "object", "properties": props, "required": req});
    let arr = |r: &str| json!({"type": "array", "items": {"$ref": format!("#/components/schemas/{r}")}});
    json!({
        "Ok": obj(json!({"ok": s("boolean")}), &[]),
        "Level": {"type": "string", "enum": ["none", "read", "write"]},
        "Entry": obj(json!({"id": s("integer"), "name": s("string"), "path": s("string"), "is_dir": s("boolean"), "size": s("integer"), "mtime": s("integer"),
            "mime": {"type": ["string", "null"]}, "ext": {"type": ["string", "null"]}, "access": {"$ref": "#/components/schemas/Level"}}), &["id", "name", "path", "is_dir", "size", "mtime", "access"]),
        "ListResponse": obj(json!({"path": s("string"), "name": s("string"), "access": {"$ref": "#/components/schemas/Level"}, "read_only": s("boolean"),
            "items": arr("Entry"), "next_cursor": {"type": ["string", "null"]}, "total": s("integer")}), &["path", "items"]),
        "Credentials": obj(json!({"name": s("string"), "password": s("string"), "totp": s("string"), "tokens": s("boolean")}), &["name", "password"]),
        "DocSave": obj(json!({"html": s("string"), "etag": s("string"), "force": s("boolean"), "copy": s("boolean")}), &["html"]),
        "DocNew": obj(json!({"path": s("string")}), &["path"]),
        "UserShareRequest": obj(json!({"path": s("string"), "user_id": s("integer"), "user": s("string"), "level": s("string")}), &["path", "level"]),
        "UserSharePatch": obj(json!({"level": s("string")}), &["level"]),
        "AppCodeRequest": obj(json!({"challenge": s("string")}), &["challenge"]),
        "AppTokenRequest": obj(json!({"code": s("string"), "code_verifier": s("string")}), &["code", "code_verifier"]),
        "RefreshRequest": obj(json!({"refresh_token": s("string")}), &["refresh_token"]),
        "PasswordBody": obj(json!({"password": s("string")}), &["password"]),
        "TokenPair": obj(json!({"access_token": s("string"), "token_type": s("string"), "expires_in": s("integer"), "refresh_token": s("string"), "refresh_expires_in": s("integer")}), &["access_token", "refresh_token"]),
        "AuthStatus": obj(json!({"needs_setup": s("boolean"), "version": s("string")}), &["needs_setup"]),
        "SearchSnippetPart": obj(json!({"t": s("string"), "h": s("boolean")}), &["t", "h"]),
        "SearchHit": json!({"allOf": [{"$ref": "#/components/schemas/Entry"}, obj(json!({"score": s("number"), "relevance": s("integer"),
            "kind": {"type": "string", "enum": ["name", "keyword", "semantic", "both"]}, "loc": {"type": ["string", "null"]}, "snippet": {"type": ["array", "null"], "items": {"$ref": "#/components/schemas/SearchSnippetPart"}}, "chunk_id": {"type": ["integer", "null"]}, "cos": {"type": ["number", "null"]}}), &["score", "relevance", "kind"])]}),
        "SearchResult": obj(json!({"mode": s("string"), "hits": arr("SearchHit"), "keyword_ms": s("integer"), "semantic_ms": s("integer"), "semantic": s("boolean")}), &["hits"]),
        "AskBody": obj(json!({"q": s("string"), "scope": s("string")}), &["q"]),
        "MoveBody": obj(json!({"paths": {"type": "array", "items": s("string")}, "dest": s("string")}), &["paths", "dest"]),
        "RenameBody": obj(json!({"path": s("string"), "name": s("string")}), &["path", "name"]),
        "DeleteBody": obj(json!({"paths": {"type": "array", "items": s("string")}}), &["paths"]),
        "MkdirBody": obj(json!({"path": s("string")}), &["path"]),
        "IdsBody": obj(json!({"ids": {"type": "array", "items": s("integer")}}), &["ids"]),
        "OpResult": obj(json!({"done": {"type": "array", "items": s("string")}, "errors": {"type": "array", "items": obj(json!({"path": s("string"), "error": s("string")}), &[])}}), &["done", "errors"]),
        "NewUpload": obj(json!({"path": s("string"), "size": s("integer"), "overwrite": s("boolean")}), &["path", "size"]),
        "UploadState": obj(json!({"id": s("string"), "offset": s("integer"), "size": s("integer"), "done": s("boolean"), "path": s("string"), "chunk_size": s("integer")}), &["id", "offset", "done"]),
        "NewShare": obj(json!({"path": s("string"), "mode": {"type": "string", "enum": ["view", "upload"]}, "password": s("string"), "expires_at": s("integer"), "expires_in_days": s("integer"), "max_downloads": s("integer")}), &["path"]),
        "SharePatch": obj(json!({"mode": s("string"), "password": s("string"), "expires_at": {"type": ["integer", "null"]}, "max_downloads": {"type": ["integer", "null"]}}), &[]),
        "Share": obj(json!({"id": s("integer"), "path": s("string"), "name": s("string"), "token": s("string"), "url_path": s("string"), "mode": s("string"), "has_password": s("boolean"),
            "expires_at": {"type": ["integer", "null"]}, "max_downloads": {"type": ["integer", "null"]}, "downloads": s("integer"), "views": s("integer"), "last_viewed_at": {"type": ["integer", "null"]}, "created_at": s("integer"), "created_by": s("string")}), &["id", "path", "name", "token", "url_path", "mode", "has_password", "downloads", "views", "created_at", "created_by"]),
        "ShareList": obj(json!({"items": arr("Share")}), &["items"]),
        "ShareCreated": obj(json!({"token": s("string"), "url_path": s("string"), "mode": s("string"), "expires_at": {"type": ["integer", "null"]}}), &["token"]),
        "PasswordBody": obj(json!({"password": s("string")}), &["password"]),
        "PublicShare": obj(json!({"requires_password": s("boolean"), "authed": s("boolean"), "name": s("string"), "is_dir": s("boolean"), "size": s("integer"), "mode": s("string"), "expires_at": {"type": ["integer", "null"]}}), &["requires_password", "authed"]),
        "NewToken": obj(json!({"name": s("string"), "scopes": {"type": "array", "items": {"type": "string", "enum": ["read", "write"]}}, "path_prefixes": {"type": "array", "items": s("string")}}), &["name"]),
        "Token": obj(json!({"id": s("integer"), "name": s("string"), "prefix": s("string"), "scopes": {"type": "array", "items": s("string")}, "path_prefixes": {"type": "array", "items": s("string")}, "created_at": s("integer"), "last_used_at": {"type": ["integer", "null"]}, "owner": s("string")}), &["id", "name", "prefix", "scopes", "path_prefixes", "created_at", "owner"]),
        "TokenList": obj(json!({"items": arr("Token")}), &["items"]),
        "TokenCreated": obj(json!({"id": s("integer"), "token": s("string"), "scopes": {"type": "array", "items": s("string")}, "path_prefixes": {"type": "array", "items": s("string")}}), &["token"]),
        "IndexStatus": obj(json!({"state": s("string"), "files": s("integer"), "dirs": s("integer"), "chunks": s("integer"), "embedded": s("integer"), "queue": s("integer"), "progress": s("number"), "eta_secs": {"type": ["integer", "null"]}, "chunks_per_sec": s("number"), "jobs_per_sec": s("number"), "threads": s("integer"), "scanning": s("boolean"), "scan_files_seen": s("integer"), "last_scan": s("integer"), "last_scan_ms": s("integer"), "failed": s("integer"), "load": s("number"), "load_threshold": s("number"), "semantic": s("boolean"), "ocr": s("boolean"), "vectors_in_memory": s("integer"), "index_size_bytes": s("integer"), "disk_used": s("integer"), "disk_total": s("integer"), "uptime_secs": s("integer"), "model": obj(json!({"name": s("string"), "dim": s("integer"), "kind": s("string"), "state": s("string"), "configured": s("string"), "download_done": s("integer"), "download_total": s("integer")}), &["name", "dim", "kind"]), "roots": {"type": "array", "items": obj(json!({"name": s("string"), "path": s("string"), "read_only": s("boolean"), "disk_used": s("integer"), "disk_total": s("integer")}), &["name", "read_only"])}}), &["state", "files", "dirs", "chunks", "embedded", "queue", "progress", "chunks_per_sec", "threads", "semantic", "model", "roots", "disk_used", "disk_total"]),
        "NewHook": obj(json!({"url": s("string"), "events": {"type": "array", "items": s("string")}, "path_prefix": s("string"), "glob": s("string")}), &["url"]),
        "NewUser": obj(json!({"name": s("string"), "password": s("string"), "role": {"type": "string", "enum": ["admin", "user"]}}), &["name", "password"]),
        "GrantList": {"type": "array", "items": obj(json!({"drive": s("string"), "path": s("string"), "level": {"$ref": "#/components/schemas/Level"}}), &["drive", "path", "level"])},
        "SettingsPatch": obj(json!({"provider": s("string"), "endpoint": s("string"), "model": s("string"), "local_only": s("boolean"), "api_key": s("string"), "semantic": s("boolean"), "load_threshold": s("number")}), &[]),
        "PasswordChange": obj(json!({"current": s("string"), "new": s("string")}), &["current", "new"]),
        "CodeBody": obj(json!({"code": s("string"), "password": s("string")}), &[]),
        "TotpSetup": obj(json!({"secret": s("string"), "uri": s("string")}), &["secret"]),
        "Me": obj(json!({"user": obj(json!({"id": s("integer"), "name": s("string"), "role": s("string"), "totp_enabled": s("boolean"), "passkeys": s("integer")}), &["id", "name", "role"]), "csrf": {"type": ["string", "null"]}}), &["user"]),
        "Drives": obj(json!({"drives": {"type": "array", "items": obj(json!({"name": s("string"), "path": s("string"), "read_only": s("boolean"), "access": {"$ref": "#/components/schemas/Level"}}), &["name", "path"])}}), &["drives"]),
        "FileInfo": json!({"allOf": [{"$ref": "#/components/schemas/Entry"}, obj(json!({"hash": {"type": ["string", "null"]}, "chunks": s("integer")}), &[])]}),
        "WriteResult": obj(json!({"path": s("string"), "size": s("integer")}), &["path"]),
        "PathResult": obj(json!({"path": s("string")}), &["path"]),
        "TextPreview": obj(json!({"segments": {"type": "array", "items": obj(json!({"loc": s("string"), "text": s("string")}), &[])}, "truncated": s("boolean")}), &["segments"]),
        "TrashList": obj(json!({"items": {"type": "array", "items": obj(json!({"id": s("integer"), "name": s("string"), "original_path": s("string"), "is_dir": s("boolean"), "size": s("integer"), "trashed_at": s("integer")}), &["id", "name"])}, "retention_days": s("integer")}), &["items"]),
        "Restored": obj(json!({"restored": {"type": "array", "items": s("string")}}), &["restored"]),
        "Purged": obj(json!({"purged": s("integer")}), &["purged"]),
        "PublicList": obj(json!({"items": {"type": "array", "items": obj(json!({"name": s("string"), "path": s("string"), "is_dir": s("boolean"), "size": s("integer"), "mtime": s("integer")}), &["name", "path"])}}), &["items"]),
    })
}

pub fn openapi_doc() -> Value {
    let mut paths = serde_json::Map::new();
    for (method, path, tag, summary, qp, req, resp) in ROUTES {
        let mut op = json!({"tags": [tag], "summary": summary, "responses": {}});
        let mut params: Vec<Value> = vec![];
        for seg in path.split('/') {
            if let Some(n) = seg.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
                params.push(json!({"name": n, "in": "path", "required": true, "schema": {"type": "string"}}));
            }
        }
        for q in qp.split(',').filter(|q| !q.is_empty()) {
            params.push(json!({"name": q, "in": "query", "required": matches!(q, "path" | "q") && *method == "get", "schema": {"type": "string"}}));
        }
        if !params.is_empty() { op["parameters"] = Value::Array(params); }
        if !req.is_empty() { op["requestBody"] = json!({"required": true, "content": {"application/json": {"schema": {"$ref": format!("#/components/schemas/{req}")}}}}); }
        let ok = if resp.is_empty() { json!({"description": "OK"}) } else { json!({"description": "OK", "content": {"application/json": {"schema": {"$ref": format!("#/components/schemas/{resp}")}}}}) };
        op["responses"] = json!({"200": ok, "default": {"description": "Error", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/Error"}}}}});
        if !path.starts_with("/public") && !path.starts_with("/auth/status") && !path.starts_with("/auth/login") && !path.starts_with("/auth/setup") && !path.starts_with("/auth/refresh") && !path.starts_with("/auth/revoke") && !path.starts_with("/auth/app-token") && !path.starts_with("/auth/passkeys/login") {
            op["security"] = json!([{"bearer": []}, {"cookie": []}]);
        }
        let entry = paths.entry(path.to_string()).or_insert_with(|| json!({}));
        entry[*method] = op;
    }
    let mut schemas = schemas();
    schemas["Error"] = json!({"type": "object", "properties": {"error": {"type": "string"}, "message": {"type": "string"}}, "required": ["error", "message"]});
    json!({
        "openapi": "3.1.0",
        "info": {"title": "Stash API", "version": env!("CARGO_PKG_VERSION"), "description": "Self-hosted drive for NAS & Pi. All paths are virtual: `/<drive>/<folder>/<file>`. Authenticate with an API token (`Authorization: Bearer stash_…`) or the session cookie (+ `X-CSRF-Token` on writes). The MCP server lives at `POST /mcp`."},
        "servers": [{"url": "/api/v1"}],
        "paths": paths,
        "components": {"schemas": schemas, "securitySchemes": {
            "bearer": {"type": "http", "scheme": "bearer", "description": "API token created in Admin → API and MCP"},
            "cookie": {"type": "apiKey", "in": "cookie", "name": "stash_session"}}},
    })
}

async fn openapi_json() -> Json<Value> { Json(openapi_doc()) }

async fn docs_page() -> Html<&'static str> {
    Html(r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><title>Stash API</title><meta name="viewport" content="width=device-width,initial-scale=1">
<style>body{font:14px/1.5 system-ui,sans-serif;margin:0;background:#fafaf9;color:#1c1917}main{max-width:960px;margin:0 auto;padding:32px 20px}h1{margin:0 0 4px}h2{margin:32px 0 8px;text-transform:capitalize}
.op{background:#fff;border:1px solid #e7e5e4;border-radius:10px;margin:8px 0;padding:10px 14px}.m{display:inline-block;min-width:56px;font:700 11px ui-monospace,monospace;text-transform:uppercase;padding:2px 8px;border-radius:6px;color:#fff;text-align:center;margin-right:8px}
.get{background:#0f766e}.post{background:#3b5bdb}.put{background:#b45309}.patch{background:#7c3aed}.delete{background:#b91c1c}code{font:13px ui-monospace,monospace}.p{color:#57534e;font-size:12px;margin-top:4px}p.d{color:#57534e;max-width:70ch}</style></head>
<body><main><h1>Stash API</h1><p class="d" id="d"></p><p><a href="/api/openapi.json">openapi.json</a></p><div id="root">Loading…</div></main><script src="/api/docs.js"></script></body></html>"#)
}

async fn docs_js() -> Response {
    let js = r#"fetch('/api/openapi.json').then(r=>r.json()).then(doc=>{
document.getElementById('d').textContent=doc.info.description;
const groups={};
for(const [path,ops] of Object.entries(doc.paths)) for(const [m,op] of Object.entries(ops)){(groups[op.tags[0]]??=[]).push({m,path,op});}
const root=document.getElementById('root');root.textContent='';
for(const [tag,items] of Object.entries(groups)){
 const h=document.createElement('h2');h.textContent=tag;root.appendChild(h);
 for(const {m,path,op} of items){
  const d=document.createElement('div');d.className='op';
  const b=document.createElement('span');b.className='m '+m;b.textContent=m;
  const c=document.createElement('code');c.textContent='/api/v1'+path;
  const s=document.createElement('span');s.textContent='  — '+op.summary;
  d.append(b,c,s);
  const q=(op.parameters||[]).map(p=>p.name+(p.in==='path'?' (path)':'')).join(', ');
  if(q){const p=document.createElement('div');p.className='p';p.textContent='params: '+q;d.appendChild(p);}
  if(op.requestBody){const p=document.createElement('div');p.className='p';p.textContent='body: '+op.requestBody.content['application/json'].schema.$ref.split('/').pop();d.appendChild(p);}
  root.appendChild(d);
 }
}});"#;
    Response::builder().header(header::CONTENT_TYPE, "application/javascript").body(Body::from(js)).unwrap()
}
