//! Text extraction. Parsing of untrusted files (PDF/Office) happens in a **sandboxed worker
//! process** (`stash extract-worker`): rlimits on memory/CPU, a hard wall-clock timeout, and the
//! parent only ever reads bounded JSON from its stdout. A crash/hang can't take the server down.

use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Segment {
    pub loc: String,
    pub text: String,
}

const TEXT_EXTS: &[&str] = &[
    "txt", "md", "markdown", "csv", "tsv", "json", "yaml", "yml", "toml", "xml", "html", "htm", "log", "rs", "py",
    "js", "mjs", "ts", "tsx", "jsx", "css", "scss", "sh", "zsh", "bash", "rb", "go", "java", "c", "h", "cpp", "hpp",
    "swift", "kt", "sql", "ini", "conf", "cfg", "env", "ics", "srt", "vtt", "tex", "rst", "org", "php", "lua",
    "gradle", "properties", "svg", "jsonl", "ndjson", "mobileconfig", "plist",
];
const OFFICE_EXTS: &[&str] = &["docx", "xlsx", "pptx", "pdf"];
/// Image formats Tesseract can read. Only extracted when OCR is available.
pub const IMAGE_EXTS: &[&str] = &["png", "jpg", "jpeg", "tif", "tiff", "bmp", "gif", "webp"];
/// Images smaller than this are icons or thumbnails, not scans; skipping them saves a lot of work in photo libraries.
pub const OCR_MIN_BYTES: u64 = 4 * 1024;

pub fn can_extract(ext: &str) -> bool {
    let e = ext.to_ascii_lowercase();
    TEXT_EXTS.contains(&e.as_str()) || OFFICE_EXTS.contains(&e.as_str()) || (ocr_enabled() && IMAGE_EXTS.contains(&e.as_str()))
}
pub fn all_exts() -> Vec<&'static str> {
    let mut v: Vec<&'static str> = TEXT_EXTS.iter().chain(OFFICE_EXTS.iter()).copied().collect();
    if ocr_enabled() { v.extend(IMAGE_EXTS.iter().copied()); }
    v
}
pub fn is_image_ext(ext: &str) -> bool { IMAGE_EXTS.contains(&ext.to_ascii_lowercase().as_str()) }

// ───────────── OCR (Tesseract + poppler, run as child processes of the sandboxed worker) ─────────────

#[derive(Debug, Clone)]
pub struct Ocr { pub langs: String, pub max_pages: u32, pub pdf: bool }
static OCR: std::sync::OnceLock<Option<Ocr>> = std::sync::OnceLock::new();

fn which(name: &str) -> Option<PathBuf> {
    std::env::var_os("PATH").and_then(|p| std::env::split_paths(&p).map(|d| d.join(name)).find(|f| f.is_file()))
}

/// Decide once at start-up whether OCR is on: configured, and `tesseract` is installed.
pub fn init_ocr(cfg: &crate::config::IndexCfg) -> Option<Ocr> {
    let o = if cfg.ocr && which("tesseract").is_some() {
        Some(Ocr { langs: cfg.ocr_languages.clone(), max_pages: cfg.ocr_max_pages.max(1), pdf: which("pdftoppm").is_some() })
    } else { None };
    let _ = OCR.set(o.clone());
    o
}
pub fn ocr_enabled() -> bool { matches!(OCR.get(), Some(Some(_))) }
pub fn ocr() -> Option<Ocr> { OCR.get().cloned().flatten() }
/// Signature of the OCR set-up; when it changes, files are queued to be read again.
pub fn ocr_signature() -> Option<String> { ocr().map(|o| format!("{}:{}", o.langs, o.pdf as u8)) }

fn alnum(s: &str) -> usize { s.chars().filter(|c| c.is_alphanumeric()).count() }

/// Drop the noise OCR produces on photos and textures: keep lines that are mostly letters and digits.
fn clean_ocr(raw: &str) -> String {
    let mut out = String::new();
    for line in raw.lines() {
        let l = line.trim();
        let n = l.chars().filter(|c| !c.is_whitespace()).count();
        let a = alnum(l);
        if a >= 3 && a * 10 >= n * 6 { out.push_str(l); out.push('\n'); }
    }
    if alnum(&out) < 4 { String::new() } else { out }
}

fn run_tesseract(img: &Path, langs: &str) -> Result<String> {
    let tess = which("tesseract").ok_or_else(|| anyhow!("tesseract is not installed"))?;
    let out = Command::new(tess).arg(img).arg("stdout").args(["-l", langs])
        .env("OMP_THREAD_LIMIT", "1").stdin(Stdio::null()).stderr(Stdio::null()).output()?;
    if !out.status.success() { return Err(anyhow!("tesseract failed ({})", out.status)); }
    Ok(clean_ocr(&String::from_utf8_lossy(&out.stdout)))
}

fn worker_ocr() -> Result<Ocr> {
    if std::env::var("STASH_OCR").as_deref() != Ok("1") { return Err(anyhow!("OCR is off")); }
    Ok(Ocr {
        langs: std::env::var("STASH_OCR_LANGS").unwrap_or_else(|_| "eng".into()),
        max_pages: std::env::var("STASH_OCR_PAGES").ok().and_then(|v| v.parse().ok()).unwrap_or(20),
        pdf: which("pdftoppm").is_some(),
    })
}

fn extract_image(path: &Path) -> Result<Vec<Segment>> {
    let o = worker_ocr()?;
    let t = run_tesseract(path, &o.langs)?;
    Ok(vec![Segment { loc: "Image (OCR)".into(), text: t }])
}

/// Render a scanned PDF's pages to images with `pdftoppm`, then read each one.
fn ocr_pdf(path: &Path, o: &Ocr) -> Result<Vec<Segment>> {
    if !o.pdf { return Err(anyhow!("pdftoppm is not installed")); }
    let pp = which("pdftoppm").ok_or_else(|| anyhow!("pdftoppm is not installed"))?;
    let dir = std::env::temp_dir().join(format!("stash-ocr-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let _guard = DirGuard(dir.clone());
    let st = Command::new(pp).args(["-r", "150", "-gray", "-png", "-l"]).arg(o.max_pages.to_string())
        .arg(path).arg(dir.join("p")).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status()?;
    if !st.success() { return Err(anyhow!("pdftoppm failed ({st})")); }
    let mut pages: Vec<(u32, PathBuf)> = std::fs::read_dir(&dir)?.flatten().filter_map(|e| {
        let p = e.path();
        let n: u32 = p.file_stem()?.to_str()?.rsplit('-').next()?.parse().ok()?;
        Some((n, p))
    }).collect();
    pages.sort();
    let mut out = vec![];
    for (n, p) in pages {
        let t = run_tesseract(&p, &o.langs)?;
        out.push(Segment { loc: format!("Page {n} (OCR)"), text: t });
    }
    Ok(out)
}
struct DirGuard(PathBuf);
impl Drop for DirGuard { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }
pub fn is_text_ext(ext: &str) -> bool { TEXT_EXTS.contains(&ext.to_ascii_lowercase().as_str()) }

pub const MAX_TEXT_BYTES: usize = 2 * 1024 * 1024;

// ───────────── in-worker extraction ─────────────

pub fn extract_file(path: &Path, ext: &str) -> Result<Vec<Segment>> {
    let e = ext.to_ascii_lowercase();
    let mut segs = match e.as_str() {
        "pdf" => extract_pdf(path)?,
        "docx" => extract_docx(path)?,
        "xlsx" => extract_xlsx(path)?,
        "pptx" => extract_pptx(path)?,
        _ if is_image_ext(&e) => extract_image(path)?,
        _ => extract_plain(path, &e)?,
    };
    // global cap
    let mut total = 0usize;
    segs.retain_mut(|s| {
        if total >= MAX_TEXT_BYTES { return false; }
        if total + s.text.len() > MAX_TEXT_BYTES {
            let mut cut = MAX_TEXT_BYTES - total;
            while !s.text.is_char_boundary(cut) { cut -= 1; }
            s.text.truncate(cut);
        }
        total += s.text.len();
        !s.text.trim().is_empty()
    });
    Ok(segs)
}

fn read_capped(path: &Path, cap: usize) -> Result<Vec<u8>> {
    let mut f = std::fs::File::open(path)?;
    let mut buf = Vec::new();
    f.by_ref().take(cap as u64).read_to_end(&mut buf)?;
    Ok(buf)
}

fn extract_plain(path: &Path, ext: &str) -> Result<Vec<Segment>> {
    let bytes = read_capped(path, MAX_TEXT_BYTES + 4)?;
    if bytes.contains(&0) { return Err(anyhow!("binary file")); }
    let mut text = String::from_utf8_lossy(&bytes).into_owned();
    if matches!(ext, "html" | "htm" | "xml" | "svg") { text = strip_tags(&text); }
    let mut segs = vec![];
    let lines: Vec<&str> = text.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let end = (i + 40).min(lines.len());
        let chunk = lines[i..end].join("\n");
        segs.push(Segment { loc: if end - i == 1 { format!("Line {}", i + 1) } else { format!("Lines {}–{}", i + 1, end) }, text: chunk });
        i = end;
    }
    Ok(segs)
}

pub fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => { in_tag = true; out.push(' '); }
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    unescape(&out)
}
fn unescape(s: &str) -> String {
    s.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&#39;", "'")
}

fn extract_pdf(path: &Path) -> Result<Vec<Segment>> {
    let text = pdf_extract::extract_text_by_pages(path).map_err(|e| anyhow!("pdf: {e}"));
    let segs: Vec<Segment> = match &text {
        Ok(pages) => pages.iter().enumerate().map(|(i, t)| Segment { loc: format!("Page {}", i + 1), text: t.clone() }).collect(),
        Err(_) => vec![],
    };
    // A PDF with (almost) no text layer is a scan: read its pages as images instead.
    if segs.iter().map(|s| alnum(&s.text)).sum::<usize>() < 20 {
        if let Ok(o) = worker_ocr() {
            if let Ok(scanned) = ocr_pdf(path, &o) { if !scanned.is_empty() { return Ok(scanned); } }
        }
    }
    text.map(|_| segs)
}

fn zip_entry(z: &mut zip::ZipArchive<std::fs::File>, name: &str) -> Result<String> {
    let mut f = z.by_name(name)?;
    let mut s = String::new();
    f.by_ref().take(MAX_TEXT_BYTES as u64 * 4).read_to_string(&mut s)?;
    Ok(s)
}

/// Collect text of every `<tag>…</tag>` (tag name given without brackets, e.g. "w:t"); `para` ends add newline.
fn xml_texts(xml: &str, tag: &str, para_end: &str) -> String {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let mut out = String::new();
    let mut i = 0;
    let bytes = xml.as_bytes();
    while i < xml.len() {
        let next_open = xml[i..].find(&open).map(|x| x + i);
        let next_para = if para_end.is_empty() { None } else { xml[i..].find(para_end).map(|x| x + i) };
        match (next_open, next_para) {
            (Some(o), p) if p.map_or(true, |p| o < p) => {
                // ensure it's the exact tag (followed by '>' or ' ')
                let after = bytes.get(o + open.len()).copied().unwrap_or(b'>');
                if after != b'>' && after != b' ' && after != b'/' { i = o + open.len(); continue; }
                let Some(gt) = xml[o..].find('>').map(|x| x + o) else { break };
                if xml.as_bytes()[gt - 1] == b'/' { i = gt + 1; continue; }
                let Some(c) = xml[gt..].find(&close).map(|x| x + gt) else { break };
                out.push_str(&xml[gt + 1..c]);
                i = c + close.len();
            }
            (_, Some(p)) => { out.push('\n'); i = p + para_end.len(); }
            _ => break,
        }
    }
    unescape(&out)
}

fn extract_docx(path: &Path) -> Result<Vec<Segment>> {
    let mut z = zip::ZipArchive::new(std::fs::File::open(path)?)?;
    let xml = zip_entry(&mut z, "word/document.xml")?;
    Ok(vec![Segment { loc: "Document".into(), text: xml_texts(&xml, "w:t", "</w:p>") }])
}

fn extract_pptx(path: &Path) -> Result<Vec<Segment>> {
    let mut z = zip::ZipArchive::new(std::fs::File::open(path)?)?;
    let mut names: Vec<(usize, String)> = (0..z.len())
        .filter_map(|i| z.by_index(i).ok().map(|f| f.name().to_string()))
        .filter_map(|n| {
            let num = n.strip_prefix("ppt/slides/slide")?.strip_suffix(".xml")?.parse::<usize>().ok()?;
            Some((num, n))
        })
        .collect();
    names.sort();
    let mut out = vec![];
    for (n, name) in names.into_iter().take(500) {
        let xml = zip_entry(&mut z, &name)?;
        out.push(Segment { loc: format!("Slide {n}"), text: xml_texts(&xml, "a:t", "</a:p>") });
    }
    Ok(out)
}

fn extract_xlsx(path: &Path) -> Result<Vec<Segment>> {
    let mut z = zip::ZipArchive::new(std::fs::File::open(path)?)?;
    let shared: Vec<String> = match zip_entry(&mut z, "xl/sharedStrings.xml") {
        Ok(x) => x.split("<si").skip(1).map(|si| xml_texts(si, "t", "")).collect(),
        Err(_) => vec![],
    };
    let wb = zip_entry(&mut z, "xl/workbook.xml").unwrap_or_default();
    let mut sheet_names = vec![];
    for part in wb.split("<sheet ").skip(1) {
        if let Some(n) = part.split("name=\"").nth(1).and_then(|s| s.split('"').next()) {
            sheet_names.push(unescape(n));
        }
    }
    let mut out = vec![];
    for n in 1..=64usize {
        let Ok(xml) = zip_entry(&mut z, &format!("xl/worksheets/sheet{n}.xml")) else { break };
        let mut text = String::new();
        for row in xml.split("<row").skip(1) {
            let row = row.split("</row>").next().unwrap_or("");
            let mut cells = vec![];
            for cell in row.split("<c ").skip(1) {
                let head = cell.split('>').next().unwrap_or("");
                let is_shared = head.contains("t=\"s\"");
                let is_inline = head.contains("t=\"inlineStr\"");
                if is_inline {
                    cells.push(xml_texts(cell, "t", ""));
                } else if let Some(v) = cell.split("<v>").nth(1).and_then(|s| s.split("</v>").next()) {
                    if is_shared {
                        if let Some(s) = v.parse::<usize>().ok().and_then(|i| shared.get(i)) { cells.push(s.clone()); }
                    } else {
                        cells.push(v.to_string());
                    }
                }
            }
            if !cells.is_empty() { text.push_str(&cells.join("\t")); text.push('\n'); }
        }
        let nm = sheet_names.get(n - 1).cloned().unwrap_or_else(|| format!("Sheet{n}"));
        out.push(Segment { loc: format!("Sheet “{nm}”"), text });
    }
    Ok(out)
}

// ───────────── sandboxed parent side ─────────────

pub fn extract_sandboxed(path: &Path, ext: &str, timeout: Duration, mem_mb: u64) -> Result<Vec<Segment>> {
    use std::os::unix::process::CommandExt;
    let exe = std::env::current_exe()?;
    let mut cmd = Command::new(exe);
    cmd.arg("extract-worker").arg(path).arg(ext).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    // Own process group, so a timeout also stops the tesseract/pdftoppm children it started.
    cmd.process_group(0);
    if let Some(o) = ocr() {
        cmd.env("STASH_OCR", "1").env("STASH_OCR_LANGS", &o.langs).env("STASH_OCR_PAGES", o.max_pages.to_string());
    }
    let cpu = timeout.as_secs().max(1);
    unsafe {
        cmd.pre_exec(move || {
            let lim = |res, v: u64| {
                let r = libc::rlimit { rlim_cur: v as libc::rlim_t, rlim_max: v as libc::rlim_t };
                libc::setrlimit(res, &r);
            };
            lim(libc::RLIMIT_CPU as _, cpu);
            lim(libc::RLIMIT_CORE as _, 0);
            #[cfg(target_os = "linux")]
            {
                lim(libc::RLIMIT_AS as _, mem_mb * 1024 * 1024);
                libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0);
            }
            let _ = mem_mb;
            Ok(())
        });
    }
    let mut child = cmd.spawn()?;
    let mut stdout = child.stdout.take().ok_or_else(|| anyhow!("no stdout"))?;
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = (&mut stdout).take(16 * 1024 * 1024).read_to_end(&mut buf);
        buf
    });
    let start = Instant::now();
    let status = loop {
        match child.try_wait()? {
            Some(s) => break s,
            None => {
                if start.elapsed() > timeout {
                    unsafe { libc::kill(-(child.id() as i32), libc::SIGKILL); }
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = std::fs::remove_dir_all(std::env::temp_dir().join(format!("stash-ocr-{}", child.id())));
                    let _ = reader.join();
                    return Err(anyhow!("extractor timed out"));
                }
                std::thread::sleep(Duration::from_millis(15));
            }
        }
    };
    let buf = reader.join().map_err(|_| anyhow!("reader panicked"))?;
    if !status.success() { return Err(anyhow!("extractor failed ({status})")); }
    Ok(serde_json::from_slice(&buf)?)
}

/// Worker entrypoint: print JSON segments to stdout.
pub fn worker_main(path: &str, ext: &str) -> i32 {
    match extract_file(Path::new(path), ext) {
        Ok(s) => {
            let out = serde_json::to_vec(&s).unwrap_or_default();
            use std::io::Write;
            let _ = std::io::stdout().write_all(&out);
            0
        }
        Err(e) => { eprintln!("{e}"); 1 }
    }
}

// ───────────── chunker ─────────────

pub struct Chunk { pub loc: String, pub text: String }

/// ~220-word windows with 40-word overlap (≈300 tokens), keeping each segment's location label.
pub fn chunk_segments(segs: &[Segment]) -> Vec<Chunk> {
    const WIN: usize = 220;
    const OVERLAP: usize = 40;
    let mut out = vec![];
    for s in segs {
        let words: Vec<&str> = s.text.split_whitespace().collect();
        if words.is_empty() { continue; }
        let mut i = 0;
        while i < words.len() {
            let end = (i + WIN).min(words.len());
            out.push(Chunk { loc: s.loc.clone(), text: words[i..end].join(" ") });
            if end == words.len() { break; }
            i = end - OVERLAP;
        }
    }
    out
}
