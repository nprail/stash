//! Text extraction. Parsing of untrusted files (PDF/Office) happens in a **sandboxed worker
//! process** (`stash extract-worker`): rlimits on memory/CPU, a hard wall-clock timeout, and the
//! parent only ever reads bounded JSON from its stdout. A crash/hang can't take the server down.

use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::Path;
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

pub fn can_extract(ext: &str) -> bool {
    let e = ext.to_ascii_lowercase();
    TEXT_EXTS.contains(&e.as_str()) || OFFICE_EXTS.contains(&e.as_str())
}
pub fn all_exts() -> Vec<&'static str> { TEXT_EXTS.iter().chain(OFFICE_EXTS.iter()).copied().collect() }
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
    let pages = pdf_extract::extract_text_by_pages(path).map_err(|e| anyhow!("pdf: {e}"))?;
    Ok(pages.into_iter().enumerate().map(|(i, t)| Segment { loc: format!("Page {}", i + 1), text: t }).collect())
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
                    let _ = child.kill();
                    let _ = child.wait();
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
