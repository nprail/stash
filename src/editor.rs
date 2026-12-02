//! The document editor's server side: open a `.txt`, `.md` or `.docx` as editor HTML, save the editor's HTML back in
//! that format, or create a blank document. Saves detect that the file changed under you instead of overwriting it.

use crate::app::*;
use crate::docs::{self, Block, Doc, Report};
use crate::fs_api::{blocking, need, unique_name};
use axum::extract::{Query, State};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::Path;

#[derive(Clone, Copy, PartialEq)]
enum Format { Txt, Md, Docx }
impl Format {
    fn of(name: &str) -> Option<Format> {
        match name.rsplit('.').next()?.to_ascii_lowercase().as_str() { "txt" | "text" => Some(Format::Txt), "md" | "markdown" => Some(Format::Md), "docx" => Some(Format::Docx), _ => None }
    }
    fn as_str(self) -> &'static str { match self { Format::Txt => "txt", Format::Md => "md", Format::Docx => "docx" } }
    fn limit(self) -> u64 { if self == Format::Docx { 25 * 1024 * 1024 } else { 5 * 1024 * 1024 } }
    fn note(self) -> Option<&'static str> {
        match self {
            Format::Txt => Some("Plain text has no formatting: headings, lists and bold are saved as plain lines."),
            Format::Md => Some("Saving writes standard Markdown, so line wraps and list markers may be tidied."),
            Format::Docx => None,
        }
    }
}

fn etag_of(meta: &std::fs::Metadata) -> String {
    let m = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_nanos()).unwrap_or(0);
    format!("{m:x}-{:x}", meta.len())
}

fn decode_text(bytes: &[u8], rep: &mut Report) -> String {
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => { rep.warnings.push("some characters could not be read as UTF-8 and were replaced".into()); String::from_utf8_lossy(bytes).to_string() }
    }
}

fn render(fmt: Format, doc: &Doc) -> Vec<u8> {
    match fmt { Format::Txt => docs::to_text(doc).into_bytes(), Format::Md => docs::to_markdown(doc).into_bytes(), Format::Docx => docs::to_docx(doc) }
}

#[derive(Deserialize)]
pub struct PathQ { pub path: String }

pub async fn open(State(app): State<App>, Auth(p): Auth, Query(q): Query<PathQ>) -> R<Json<Value>> {
    let (root, rel) = split_vpath_req(&app, &q.path)?;
    need(&p, &root, &rel, Level::Read)?;
    let real = real_path(&root, &rel, true)?;
    let name = rel_name(&rel).to_string();
    let fmt = Format::of(&name).ok_or_else(|| ApiError::bad("the editor opens .txt, .md and .docx files"))?;
    let writable = p.level(&root, &rel) >= Level::Write;
    let vp = vpath(&root, &rel);
    blocking(move || {
        let meta = std::fs::metadata(&real)?;
        if !meta.is_file() { return Err(ApiError::bad("not a file")); }
        if meta.len() > fmt.limit() { return Err(ApiError::bad(format!("too large to edit here (limit {} MB)", fmt.limit() / 1024 / 1024))); }
        let bytes = std::fs::read(&real)?;
        let mut rep = Report::default();
        let doc = match fmt {
            Format::Txt => docs::from_text(&decode_text(&bytes, &mut rep)),
            Format::Md => { let t = decode_text(&bytes, &mut rep); docs::from_markdown(&t, &mut rep) }
            Format::Docx => { let o = docs::from_docx(&bytes).map_err(ApiError::bad)?; rep.warnings.extend(o.report.warnings); o.doc }
        };
        Ok(Json(json!({
            "path": vp, "name": name, "format": fmt.as_str(), "html": docs::to_html(&doc), "writable": writable,
            "lossy": !rep.warnings.is_empty(), "warnings": rep.warnings, "note": fmt.note(),
            "etag": etag_of(&meta), "size": meta.len(),
        })))
    }).await
}

#[derive(Deserialize)]
pub struct SaveBody {
    pub html: String,
    pub etag: Option<String>,
    /// Overwrite even though the file changed since it was opened.
    #[serde(default)] pub force: bool,
    /// Write a new file next to it instead ("name (edited).ext") and leave the original alone.
    #[serde(default)] pub copy: bool,
}

/// Write bytes the way uploads do: temp file in the same folder, then rename, keeping the old file's permissions.
fn write_atomic(real: &Path, bytes: &[u8]) -> R<()> {
    let dir = real.parent().ok_or_else(|| ApiError::bad("invalid path"))?;
    let tmp = dir.join(format!(".stash-tmp-{}", rand_token(6)));
    std::fs::write(&tmp, bytes)?;
    if let Ok(m) = std::fs::metadata(real) { let _ = std::fs::set_permissions(&tmp, m.permissions()); }
    std::fs::rename(&tmp, real).map_err(|e| { let _ = std::fs::remove_file(&tmp); ApiError::from(e) })?;
    Ok(())
}

pub async fn save(State(app): State<App>, Auth(p): Auth, Query(q): Query<PathQ>, Json(b): Json<SaveBody>) -> R<Json<Value>> {
    let (root, rel) = split_vpath_req(&app, &q.path)?;
    need(&p, &root, &rel, Level::Write)?;
    valid_name(rel_name(&rel))?;
    let fmt = Format::of(rel_name(&rel)).ok_or_else(|| ApiError::bad("the editor saves .txt, .md and .docx files"))?;
    if b.html.len() > 40 * 1024 * 1024 { return Err(ApiError::bad("document too large")); }
    let real = real_path(&root, &rel, false)?;
    let (a2, root2, rel2, who, ip) = (app.clone(), root.clone(), rel.clone(), p.name.clone(), p.ip.clone());
    let out = blocking(move || {
        let bytes = render(fmt, &docs::from_html(&b.html));
        if bytes.len() as u64 > fmt.limit() * 2 { return Err(ApiError::bad("document too large")); }
        let (target, target_rel, copied) = if b.copy {
            let dir = real.parent().ok_or_else(|| ApiError::bad("invalid path"))?;
            let name = unique_name(dir, rel_name(&rel2), "edited");
            (dir.join(&name), rel_join(&rel_parent(&rel2), &name), true)
        } else {
            if real.is_dir() { return Err(ApiError::conflict("a folder with that name exists")); }
            if let Ok(meta) = std::fs::metadata(&real) {
                let cur = etag_of(&meta);
                if !b.force && b.etag.as_deref() != Some(cur.as_str()) {
                    return Ok((StatusCodeJson::Conflict(cur), String::new()));
                }
            }
            (real.clone(), rel2.clone(), false)
        };
        write_atomic(&target, &bytes)?;
        crate::scan::reconcile_dirs(&a2, &root2, &[rel_parent(&target_rel)]);
        let meta = std::fs::metadata(&target)?;
        a2.audit(&who, if copied { "doc.copy" } else { "doc.save" }, &vpath(&root2, &target_rel), &ip, &format!("{} bytes", meta.len()));
        Ok((StatusCodeJson::Saved(json!({"path": vpath(&root2, &target_rel), "name": rel_name(&target_rel), "etag": etag_of(&meta), "size": meta.len(), "copy": copied})), String::new()))
    }).await?;
    match out.0 {
        StatusCodeJson::Saved(v) => Ok(Json(v)),
        StatusCodeJson::Conflict(etag) => Err(ApiError(axum::http::StatusCode::CONFLICT, "conflict", format!("this document changed since you opened it (current version {etag})"))),
    }
}

enum StatusCodeJson { Saved(Value), Conflict(String) }

#[derive(Deserialize)]
pub struct NewBody { pub path: String }

pub async fn create(State(app): State<App>, Auth(p): Auth, Json(b): Json<NewBody>) -> R<Json<Value>> {
    let (root, rel) = split_vpath_req(&app, &b.path)?;
    need(&p, &root, &rel, Level::Write)?;
    if rel == "/" { return Err(ApiError::bad("invalid path")); }
    valid_name(rel_name(&rel))?;
    let fmt = Format::of(rel_name(&rel)).ok_or_else(|| ApiError::bad("choose a .txt, .md or .docx name"))?;
    let real = real_path(&root, &rel, false)?;
    let (a2, root2, rel2, who, ip) = (app.clone(), root.clone(), rel.clone(), p.name.clone(), p.ip.clone());
    blocking(move || {
        if real.exists() { return Err(ApiError::conflict("something with that name already exists")); }
        let parent = real.parent().ok_or_else(|| ApiError::bad("invalid path"))?;
        if !parent.is_dir() { return Err(ApiError::not_found("that folder does not exist")); }
        write_atomic(&real, &render(fmt, &vec![Block::Para(vec![])]))?;
        crate::scan::reconcile_dirs(&a2, &root2, &[rel_parent(&rel2)]);
        let meta = std::fs::metadata(&real)?;
        a2.audit(&who, "doc.new", &vpath(&root2, &rel2), &ip, "");
        Ok(Json(json!({"path": vpath(&root2, &rel2), "etag": etag_of(&meta)})))
    }).await
}
