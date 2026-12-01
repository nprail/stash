//! Tier-1 (filename trigram + BM25 content) and Tier-2 (semantic, RRF hybrid) search.
//! All results are ACL-filtered per principal.

use crate::app::*;
use crate::embedder;
use rusqlite::types::Value as SqlV;
use rusqlite::{params_from_iter, Connection};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::time::Instant;

#[derive(Debug, Default, Clone)]
pub struct Filters {
    pub types: Vec<String>,
    pub ext: Option<String>,
    pub folder: Option<String>,
    pub after: Option<i64>,
    pub before: Option<i64>,
    pub min_size: Option<i64>,
    pub max_size: Option<i64>,
    pub exclude_noai: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Seg { pub t: String, pub h: bool }

#[derive(Debug, Clone, Serialize)]
pub struct Hit {
    #[serde(flatten)]
    pub entry: Entry,
    pub score: f64,
    pub relevance: u32,
    pub kind: &'static str, // name | keyword | semantic | both
    pub loc: Option<String>,
    pub snippet: Option<Vec<Seg>>,
    pub chunk_id: Option<i64>,
    pub cos: Option<f32>,
    #[serde(skip)]
    pub text: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct SearchResult {
    pub mode: String,
    pub hits: Vec<Hit>,
    pub keyword_ms: u64,
    pub semantic_ms: u64,
    pub semantic: bool,
}

pub fn type_sql(t: &str) -> Option<String> {
    let exts = |l: &[&str]| l.iter().map(|e| format!("'{e}'")).collect::<Vec<_>>().join(",");
    Some(match t {
        "pdf" => "f.ext='pdf'".into(),
        "image" => "f.mime LIKE 'image/%'".into(),
        "video" => "f.mime LIKE 'video/%'".into(),
        "audio" => "f.mime LIKE 'audio/%'".into(),
        "markdown" => "f.ext IN ('md','markdown')".into(),
        "text" => "f.mime LIKE 'text/%'".into(),
        "document" => format!("f.ext IN ({})", exts(&["doc", "docx", "odt", "rtf", "pages", "txt", "md"])),
        "spreadsheet" => format!("f.ext IN ({})", exts(&["xls", "xlsx", "csv", "tsv", "ods", "numbers"])),
        "presentation" => format!("f.ext IN ({})", exts(&["ppt", "pptx", "key", "odp"])),
        "archive" => format!("f.ext IN ({})", exts(&["zip", "gz", "tar", "tgz", "7z", "rar", "bz2", "xz"])),
        "code" => format!("f.ext IN ({})", exts(&["rs", "py", "js", "ts", "tsx", "jsx", "go", "java", "c", "cpp", "h", "swift", "sh", "rb", "css", "html", "json", "yaml", "yml", "toml"])),
        _ => return None,
    })
}

fn where_clause(app: &App, f: &Filters, include_dirs: bool) -> R<(String, Vec<SqlV>)> {
    let mut conds: Vec<String> = vec![];
    let mut args: Vec<SqlV> = vec![];
    if !include_dirs { conds.push("f.is_dir=0".into()); }
    let tsql: Vec<String> = f.types.iter().filter_map(|t| type_sql(t)).collect();
    if !tsql.is_empty() { conds.push(format!("({})", tsql.join(" OR "))); }
    if let Some(e) = &f.ext { conds.push("f.ext=?".into()); args.push(SqlV::Text(e.trim_start_matches('.').to_lowercase())); }
    if let Some(a) = f.after { conds.push("f.mtime>=?".into()); args.push(SqlV::Integer(a)); }
    if let Some(b) = f.before { conds.push("f.mtime<=?".into()); args.push(SqlV::Integer(b)); }
    if let Some(s) = f.min_size { conds.push("f.size>=?".into()); args.push(SqlV::Integer(s)); }
    if let Some(s) = f.max_size { conds.push("f.size<=?".into()); args.push(SqlV::Integer(s)); }
    if f.exclude_noai { conds.push("f.noai=0".into()); }
    if let Some(folder) = &f.folder {
        if let Some((root, rel)) = split_vpath(app, folder)? {
            conds.push("f.root_id=?".into());
            args.push(SqlV::Integer(root.id));
            if rel != "/" {
                let (lo, hi) = below(&rel);
                conds.push("(f.path=? OR (f.path>=? AND f.path<?))".into());
                args.push(SqlV::Text(rel.clone()));
                args.push(SqlV::Text(lo));
                args.push(SqlV::Text(hi));
            }
        }
    }
    let s = if conds.is_empty() { String::new() } else { format!(" AND {}", conds.join(" AND ")) };
    Ok((s, args))
}

fn trigrams(s: &str) -> Vec<String> {
    let cs: Vec<char> = s.to_lowercase().chars().collect();
    let mut out: Vec<String> = vec![];
    if cs.len() < 3 { return out; }
    for w in cs.windows(3) {
        let g: String = w.iter().collect();
        if !out.contains(&g) { out.push(g); }
    }
    out
}

// ───────────────────────── names ─────────────────────────

pub fn names(app: &App, c: &Connection, p: &Principal, q: &str, f: &Filters, limit: usize) -> R<Vec<Hit>> {
    let q = q.trim();
    if q.is_empty() { return Ok(vec![]); }
    let (wsql, wargs) = where_clause(app, f, true)?;
    let ql = q.to_lowercase();
    let tg = trigrams(&ql);
    let mut rows: Vec<(Entry, f64)> = vec![];
    if ql.chars().count() < 3 {
        let sql = format!("SELECT {FILE_COLS} FROM files f WHERE f.name_lc LIKE ? ESCAPE '\\' AND f.parent_id IS NOT NULL{wsql} ORDER BY f.is_dir DESC, length(f.name) LIMIT 400");
        let esc = ql.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
        let mut args = vec![SqlV::Text(format!("%{esc}%"))];
        args.extend(wargs);
        let mut st = c.prepare(&sql)?;
        let mut it = st.query(params_from_iter(args.iter()))?;
        while let Some(r) = it.next()? {
            if let Some(e) = entry_from_row(app, p, r)? { rows.push((e, 0.0)); }
        }
    } else {
        // phase 1: exact substring (cheap index intersection); phase 2: fuzzy OR of trigrams if that finds too little
        let run_q = |fq: String, rows: &mut Vec<(Entry, f64)>, cap: usize| -> R<()> {
            let sql = format!("SELECT {FILE_COLS} FROM names_fts JOIN files f ON f.id=names_fts.rowid WHERE names_fts MATCH ? AND f.parent_id IS NOT NULL{wsql} ORDER BY rank LIMIT {cap}");
            let mut args = vec![SqlV::Text(fq)];
            args.extend(wargs.iter().cloned());
            let mut st = c.prepare(&sql)?;
            let mut it = st.query(params_from_iter(args.iter()))?;
            while let Some(r) = it.next()? {
                if let Some(e) = entry_from_row(app, p, r)? { rows.push((e, 0.0)); }
            }
            Ok(())
        };
        let phrase = format!("name : \"{}\"", ql.replace('"', "\"\""));
        run_q(phrase, &mut rows, 300)?;
        if rows.len() < limit.min(10) {
            rows.clear();
            let ors = tg.iter().take(40).map(|g| format!("\"{}\"", g.replace('"', "\"\""))).collect::<Vec<_>>().join(" OR ");
            run_q(format!("name : ({ors})"), &mut rows, 600)?;
        }
    }
    for (e, s) in rows.iter_mut() {
        let nl = e.name.to_lowercase();
        let ntg = trigrams(&nl);
        let sim = {
            let sa: HashSet<&String> = tg.iter().collect();
            let sb: HashSet<&String> = ntg.iter().collect();
            if sa.is_empty() || sb.is_empty() { 0.0 } else { sa.intersection(&sb).count() as f64 / sa.len() as f64 }
        };
        let mut score = sim;
        if nl.contains(&ql) { score += 1.0; }
        if nl.starts_with(&ql) { score += 0.4; }
        if nl.split(|c: char| !c.is_alphanumeric()).any(|w| w == ql) { score += 0.3; }
        if e.is_dir { score += 0.05; }
        score -= (nl.len() as f64) * 0.0005;
        *s = score;
    }
    rows.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    rows.truncate(limit);
    let top = rows.first().map(|r| r.1).unwrap_or(1.0).max(0.0001);
    Ok(rows
        .into_iter()
        .map(|(e, s)| Hit { entry: e, score: s, relevance: ((s / top).clamp(0.0, 1.0) * 100.0) as u32, kind: "name", loc: None, snippet: None, chunk_id: None, cos: None, text: None })
        .collect())
}

// ───────────────────────── content / hybrid ─────────────────────────

fn fts_query(terms: &[String]) -> Option<String> {
    let t: Vec<String> = terms.iter().filter(|t| !t.is_empty()).take(16).cloned().collect();
    if t.is_empty() { return None; }
    let last = t.len() - 1;
    Some(
        t.iter()
            .enumerate()
            .map(|(i, w)| {
                let w = w.replace('"', "");
                if i == last && w.len() >= 3 { format!("\"{w}\"*") } else { format!("\"{w}\"") }
            })
            .collect::<Vec<_>>()
            .join(" OR "),
    )
}

pub fn make_snippet(text: &str, terms: &[String]) -> Vec<Seg> {
    // find word spans
    let mut spans: Vec<(usize, usize, bool)> = vec![];
    let mut start: Option<usize> = None;
    let matches = |w: &str| {
        let wl = w.to_lowercase();
        terms.iter().any(|t| {
            t.len() >= 3 && (wl == *t || wl.starts_with(t.as_str()) || (wl.len() >= 4 && t.starts_with(&wl)) || (t.len() >= 5 && wl.len() >= 5 && wl[..4] == t[..4]))
        })
    };
    for (i, ch) in text.char_indices() {
        if ch.is_alphanumeric() {
            if start.is_none() { start = Some(i); }
        } else if let Some(s) = start.take() {
            spans.push((s, i, matches(&text[s..i])));
        }
    }
    if let Some(s) = start { spans.push((s, text.len(), matches(&text[s..]))); }
    let first = spans.iter().find(|s| s.2).map(|s| s.0).unwrap_or(0);
    let mut lo = first.saturating_sub(90);
    while lo > 0 && !text.is_char_boundary(lo) { lo -= 1; }
    // snap to previous whitespace
    if lo > 0 { if let Some(p) = text[lo..first].find(char::is_whitespace) { lo += p + 1; } }
    let mut hi = (first + 190).min(text.len());
    while hi < text.len() && !text.is_char_boundary(hi) { hi += 1; }
    let mut out: Vec<Seg> = vec![];
    if lo > 0 { out.push(Seg { t: "… ".into(), h: false }); }
    let mut cur = lo;
    for (s, e, hit) in spans.iter().filter(|s| s.1 > lo && s.0 < hi) {
        if *s > cur { out.push(Seg { t: text[cur..*s].to_string(), h: false }); }
        let s2 = (*s).max(lo);
        out.push(Seg { t: text[s2..*e.min(&hi)].to_string(), h: *hit });
        cur = (*e).min(hi);
    }
    if cur < hi { out.push(Seg { t: text[cur..hi].to_string(), h: false }); }
    if hi < text.len() { out.push(Seg { t: " …".into(), h: false }); }
    // merge adjacent non-hit segments
    let mut merged: Vec<Seg> = vec![];
    for s in out {
        match merged.last_mut() {
            Some(l) if !l.h && !s.h => l.t.push_str(&s.t),
            _ => merged.push(s),
        }
    }
    merged
}

/// Cosine floor for a semantic hit. Hashed vectors score low; neural vectors cluster higher.
fn sem_min() -> f32 { if embedder::neural() { 0.55 } else { 0.14 } }

struct Cand { id: i64, file_id: i64 }

fn keyword_chunks(c: &Connection, terms: &[String], wsql: &str, wargs: &[SqlV], n: usize) -> R<Vec<Cand>> {
    let Some(fq) = fts_query(terms) else { return Ok(vec![]) };
    let sql = format!(
        "SELECT ch.id, ch.file_id FROM chunks_fts JOIN chunks ch ON ch.id=chunks_fts.rowid JOIN files f ON f.id=ch.file_id WHERE chunks_fts MATCH ?{wsql} ORDER BY bm25(chunks_fts) LIMIT {n}"
    );
    let mut args = vec![SqlV::Text(fq)];
    args.extend(wargs.iter().cloned());
    let mut st = c.prepare(&sql)?;
    let rows = st.query_map(params_from_iter(args.iter()), |r| Ok(Cand { id: r.get(0)?, file_id: r.get(1)? }))?;
    Ok(rows.flatten().collect())
}

pub struct Searched { pub hits: Vec<Hit>, pub keyword_ms: u64, pub semantic_ms: u64 }

/// mode: "content" (BM25 only) or "hybrid" (BM25 + semantic via RRF).
pub fn content(app: &App, c: &Connection, p: &Principal, q: &str, f: &Filters, limit: usize, semantic: bool) -> R<Searched> {
    let terms = embedder::query_terms(q);
    let (wsql, wargs) = where_clause(app, f, false)?;
    let t0 = Instant::now();
    let kw = keyword_chunks(c, &terms, &wsql, &wargs, 120)?;
    let keyword_ms = t0.elapsed().as_millis() as u64;
    let mut sem: Vec<(i64, i64, f32)> = vec![];
    let mut semantic_ms = 0;
    if semantic && app.settings.read().semantic {
        let t1 = Instant::now();
        let qv = embedder::embed_query(q);
        // ACL / filter is applied after retrieval; oversample to compensate
        sem = app.vec.read().search(&qv, 160, &|_| true);
        let top = sem.first().map(|x| x.2).unwrap_or(0.0);
        // keep only genuinely similar chunks: absolute floor + relative to the best match
        let rel = if embedder::neural() { top - 0.10 } else { top * 0.6 };
        sem.retain(|(_, _, cos)| *cos >= sem_min() && *cos >= rel);
        semantic_ms = t1.elapsed().as_millis() as u64;
    }
    // reciprocal rank fusion
    let mut score: HashMap<i64, f64> = HashMap::new();
    let mut in_kw: HashSet<i64> = HashSet::new();
    let mut in_sem: HashSet<i64> = HashSet::new();
    let cos_map: HashMap<i64, f32> = sem.iter().map(|(id, _, c)| (*id, *c)).collect();
    for (i, k) in kw.iter().enumerate() { *score.entry(k.id).or_default() += 1.0 / (60.0 + i as f64); in_kw.insert(k.id); }
    for (i, (id, _, _)) in sem.iter().enumerate() { *score.entry(*id).or_default() += 1.0 / (60.0 + i as f64); in_sem.insert(*id); }
    let mut order: Vec<(i64, f64)> = score.into_iter().collect();
    order.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let _ = kw.iter().map(|k| k.file_id).count();
    // fetch rows for candidate chunks
    let ids: Vec<i64> = order.iter().take(200).map(|o| o.0).collect();
    if ids.is_empty() { return Ok(Searched { hits: vec![], keyword_ms, semantic_ms }); }
    let placeholders = vec!["?"; ids.len()].join(",");
    let sql = format!(
        "SELECT {FILE_COLS}, ch.id, ch.text, ch.loc FROM chunks ch JOIN files f ON f.id=ch.file_id WHERE ch.id IN ({placeholders}){wsql}"
    );
    let mut args: Vec<SqlV> = ids.iter().map(|i| SqlV::Integer(*i)).collect();
    args.extend(wargs.iter().cloned());
    let mut st = c.prepare(&sql)?;
    let mut rows_by_chunk: HashMap<i64, (Entry, String, Option<String>)> = HashMap::new();
    let mut it = st.query(params_from_iter(args.iter()))?;
    while let Some(r) = it.next()? {
        if let Some(e) = entry_from_row(app, p, r)? {
            let cid: i64 = r.get(9)?;
            rows_by_chunk.insert(cid, (e, r.get(10)?, r.get(11)?));
        }
    }
    let mut seen: HashSet<i64> = HashSet::new();
    let mut hits = vec![];
    let top = order.first().map(|o| o.1).unwrap_or(1.0);
    for (cid, sc) in order {
        let Some((e, text, loc)) = rows_by_chunk.remove(&cid) else { continue };
        if !seen.insert(e.id) { continue; }
        let kind = match (in_kw.contains(&cid), in_sem.contains(&cid)) { (true, true) => "both", (true, false) => "keyword", _ => "semantic" };
        let snippet = make_snippet(&text, &terms);
        if kind == "semantic" && !embedder::neural() && !snippet.iter().any(|s| s.h) { continue; }
        hits.push(Hit {
            snippet: Some(snippet),
            entry: e, score: sc, relevance: ((sc / top).clamp(0.0, 1.0) * 100.0) as u32, kind, loc, chunk_id: Some(cid), cos: cos_map.get(&cid).copied(), text: Some(text),
        });
        if hits.len() >= limit { break; }
    }
    Ok(Searched { hits, keyword_ms, semantic_ms })
}

pub fn parse_ts(s: &str) -> Option<i64> { s.parse::<i64>().ok() }

pub fn run(app: &App, c: &Connection, p: &Principal, q: &str, mode: &str, f: &Filters, limit: usize) -> R<SearchResult> {
    let semantic_on = app.settings.read().semantic;
    match mode {
        "names" => {
            let t = Instant::now();
            let hits = names(app, c, p, q, f, limit)?;
            Ok(SearchResult { mode: mode.into(), hits, keyword_ms: t.elapsed().as_millis() as u64, semantic_ms: 0, semantic: false })
        }
        "content" => {
            let s = content(app, c, p, q, f, limit, false)?;
            Ok(SearchResult { mode: mode.into(), hits: s.hits, keyword_ms: s.keyword_ms, semantic_ms: 0, semantic: false })
        }
        _ => {
            let s = content(app, c, p, q, f, limit, true)?;
            Ok(SearchResult { mode: "hybrid".into(), hits: s.hits, keyword_ms: s.keyword_ms, semantic_ms: s.semantic_ms, semantic: semantic_on })
        }
    }
}
