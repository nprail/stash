//! Rich-text documents. One small document model that plain text, Markdown, HTML (what the editors speak) and
//! Word (.docx) all convert to and from. Everything the editor shows is regenerated from this model, so HTML from
//! a file is never passed through: only the tags and links below can come out.

use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use std::collections::HashMap;
use std::io::{Cursor, Read, Write};

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Inline {
    pub text: String,
    pub b: bool,
    pub i: bool,
    pub u: bool,
    pub s: bool,
    pub code: bool,
    pub link: Option<String>,
    /// A line break inside a paragraph (the text is empty).
    pub br: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    Heading(u8, Vec<Inline>),
    Para(Vec<Inline>),
    Quote(Vec<Block>),
    Code(String),
    List { ordered: bool, items: Vec<Vec<Block>> },
    Rule,
    Table(Vec<Vec<Vec<Block>>>),
}
pub type Doc = Vec<Block>;

/// What a conversion lost or changed, so the editor can say so before it overwrites a file.
#[derive(Debug, Default, Clone)]
pub struct Report { pub warnings: Vec<String> }
impl Report {
    fn warn(&mut self, w: &str) { if !self.warnings.iter().any(|x| x == w) { self.warnings.push(w.to_string()); } }
}

fn fmt_eq(a: &Inline, b: &Inline) -> bool {
    a.b == b.b && a.i == b.i && a.u == b.u && a.s == b.s && a.code == b.code && a.link == b.link && !a.br && !b.br
}
pub fn merge(v: Vec<Inline>) -> Vec<Inline> {
    let mut out: Vec<Inline> = vec![];
    for x in v {
        if !x.br && x.text.is_empty() { continue; }
        if let Some(last) = out.last_mut() { if fmt_eq(last, &x) { last.text.push_str(&x.text); continue; } }
        out.push(x);
    }
    out
}
fn plain(v: &[Inline]) -> String { v.iter().map(|x| if x.br { "\n" } else { x.text.as_str() }).collect() }

/// Only web, mail and relative links survive; `javascript:` and friends never do.
pub fn safe_url(u: &str) -> Option<String> {
    let t: String = u.trim().chars().filter(|c| !c.is_control()).collect();
    if t.is_empty() { return None; }
    let l = t.to_ascii_lowercase();
    let ok = ["http://", "https://", "mailto:", "tel:", "#", "/"].iter().any(|p| l.starts_with(p)) || !l.contains(':');
    ok.then_some(t)
}

// ───────────────────────────── HTML parsing (just enough) ─────────────────────────────

#[derive(Debug, Clone)]
pub enum Node { Text(String), El(El) }
#[derive(Debug, Clone, Default)]
pub struct El { pub tag: String, pub attrs: Vec<(String, String)>, pub kids: Vec<Node> }
impl El { fn attr(&self, k: &str) -> Option<&str> { self.attrs.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str()) } }

const VOID: &[&str] = &["br", "hr", "img", "input", "meta", "link", "col", "source", "area", "base", "wbr"];
const MAX_DEPTH: usize = 64;

fn decode_entities(s: &str) -> String {
    if !s.contains('&') { return s.to_string(); }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest.char_indices().take(12).find(|(_, c)| *c == ';').map(|(n, _)| n);
        let dec = end.and_then(|e| {
            let name = &rest[1..e];
            let c = match name {
                "amp" => Some('&'), "lt" => Some('<'), "gt" => Some('>'), "quot" => Some('"'), "apos" => Some('\''), "nbsp" => Some('\u{a0}'),
                n if n.starts_with("#x") || n.starts_with("#X") => u32::from_str_radix(&n[2..], 16).ok().and_then(char::from_u32),
                n if n.starts_with('#') => n[1..].parse::<u32>().ok().and_then(char::from_u32),
                _ => None,
            };
            c.map(|c| (c, e))
        });
        match dec { Some((c, e)) => { out.push(c); rest = &rest[e + 1..]; } None => { out.push('&'); rest = &rest[1..]; } }
    }
    out.push_str(rest);
    out
}

fn parse_start_tag(rest: &str) -> (El, bool, usize) {
    // rest starts with '<' followed by a letter
    let mut chars = rest.char_indices().peekable();
    chars.next();
    let mut name = String::new();
    while let Some(&(_, c)) = chars.peek() {
        if c.is_ascii_alphanumeric() || c == '-' { name.push(c.to_ascii_lowercase()); chars.next(); } else { break; }
    }
    let mut attrs = vec![];
    let mut self_close = false;
    let mut end = rest.len();
    loop {
        while let Some(&(_, c)) = chars.peek() { if c.is_whitespace() { chars.next(); } else { break; } }
        let Some(&(i, c)) = chars.peek() else { break };
        if c == '>' { end = i + 1; break; }
        if c == '/' { chars.next(); if let Some(&(j, '>')) = chars.peek() { self_close = true; end = j + 1; break; } continue; }
        let mut an = String::new();
        while let Some(&(_, c)) = chars.peek() {
            if c.is_whitespace() || c == '=' || c == '>' || c == '/' { break; }
            an.push(c.to_ascii_lowercase()); chars.next();
        }
        while let Some(&(_, c)) = chars.peek() { if c.is_whitespace() { chars.next(); } else { break; } }
        let mut val = String::new();
        if let Some(&(_, '=')) = chars.peek() {
            chars.next();
            while let Some(&(_, c)) = chars.peek() { if c.is_whitespace() { chars.next(); } else { break; } }
            match chars.peek().copied() {
                Some((_, q)) if q == '"' || q == '\'' => {
                    chars.next();
                    while let Some((_, c)) = chars.next() { if c == q { break; } val.push(c); }
                }
                _ => while let Some(&(_, c)) = chars.peek() { if c.is_whitespace() || c == '>' { break; } val.push(c); chars.next(); },
            }
        }
        if !an.is_empty() { attrs.push((an, decode_entities(&val))); }
    }
    (El { tag: name, attrs, kids: vec![] }, self_close, end)
}

pub fn parse_html(src: &str) -> Vec<Node> {
    let mut stack: Vec<El> = vec![El::default()];
    let mut text = String::new();
    let mut i = 0;
    fn flush(text: &mut String, stack: &mut [El]) {
        if !text.is_empty() { let t = decode_entities(text); stack.last_mut().unwrap().kids.push(Node::Text(t)); text.clear(); }
    }
    while i < src.len() {
        let rest = &src[i..];
        if rest.starts_with("<!--") { flush(&mut text, &mut stack); i += rest.find("-->").map(|n| n + 3).unwrap_or(rest.len()); continue; }
        if rest.starts_with("</") {
            flush(&mut text, &mut stack);
            let end = rest.find('>').unwrap_or(rest.len().saturating_sub(1));
            let name = rest[2..end.max(2)].trim().to_ascii_lowercase();
            if let Some(pos) = stack.iter().rposition(|e| e.tag == name) {
                if pos > 0 { while stack.len() > pos { let e = stack.pop().unwrap(); stack.last_mut().unwrap().kids.push(Node::El(e)); } }
            }
            i += end + 1;
            continue;
        }
        if rest.starts_with('<') && rest[1..].chars().next().map_or(false, |c| c.is_ascii_alphabetic()) {
            flush(&mut text, &mut stack);
            let (el, self_close, used) = parse_start_tag(rest);
            i += used;
            if el.tag == "script" || el.tag == "style" {
                let close = format!("</{}", el.tag);
                let r2 = &src[i.min(src.len())..];
                i += r2.to_ascii_lowercase().find(&close).and_then(|n| r2[n..].find('>').map(|m| n + m + 1)).unwrap_or(r2.len());
                continue;
            }
            if VOID.contains(&el.tag.as_str()) || self_close || stack.len() >= MAX_DEPTH { stack.last_mut().unwrap().kids.push(Node::El(el)); } else { stack.push(el); }
            continue;
        }
        let first = rest.chars().next().map_or(1, |c| c.len_utf8());
        let next = rest[first..].find('<').map(|n| n + first).unwrap_or(rest.len());
        text.push_str(&rest[..next]);
        i += next;
    }
    flush(&mut text, &mut stack);
    while stack.len() > 1 { let e = stack.pop().unwrap(); stack.last_mut().unwrap().kids.push(Node::El(e)); }
    stack.pop().unwrap().kids
}

// ───────────────────────────── HTML → Doc ─────────────────────────────

#[derive(Clone, Default)]
struct Fmt { b: bool, i: bool, u: bool, s: bool, code: bool, link: Option<String> }

fn inline_walk(nodes: &[Node], f: &Fmt, out: &mut Vec<Inline>) {
    for n in nodes {
        match n {
            Node::Text(t) => {
                let t: String = t.chars().map(|c| if c == '\n' || c == '\r' { ' ' } else { c }).collect();
                if !t.is_empty() { out.push(Inline { text: t, b: f.b, i: f.i, u: f.u, s: f.s, code: f.code, link: f.link.clone(), br: false }); }
            }
            Node::El(e) => {
                let mut g = f.clone();
                match e.tag.as_str() {
                    "strong" | "b" => g.b = true,
                    "em" | "i" => g.i = true,
                    "u" => g.u = true,
                    "s" | "strike" | "del" => g.s = true,
                    "code" => g.code = true,
                    "a" => g.link = e.attr("href").and_then(safe_url).or(g.link),
                    "br" => { out.push(Inline { br: true, ..Default::default() }); continue; }
                    "img" | "input" | "hr" => continue,
                    _ => {}
                }
                inline_walk(&e.kids, &g, out);
            }
        }
    }
}
fn inlines_of(kids: &[Node]) -> Vec<Inline> { let mut v = vec![]; inline_walk(kids, &Fmt::default(), &mut v); merge(v) }

fn text_of(nodes: &[Node], out: &mut String) {
    for n in nodes { match n { Node::Text(t) => out.push_str(t), Node::El(e) => { if e.tag == "br" { out.push('\n'); } else { text_of(&e.kids, out); } } } }
}

fn blocks_of(nodes: &[Node], out: &mut Vec<Block>) {
    let mut loose: Vec<Inline> = vec![];
    fn flush(loose: &mut Vec<Inline>, out: &mut Vec<Block>) {
        let v = merge(std::mem::take(loose));
        if v.iter().any(|x| x.br || !x.text.trim().is_empty()) { out.push(Block::Para(v)); }
    }
    for n in nodes {
        match n {
            Node::Text(_) => inline_walk(std::slice::from_ref(n), &Fmt::default(), &mut loose),
            Node::El(e) => match e.tag.as_str() {
                "p" => { flush(&mut loose, out); out.push(Block::Para(inlines_of(&e.kids))); }
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => { flush(&mut loose, out); out.push(Block::Heading(e.tag.as_bytes()[1] - b'0', inlines_of(&e.kids))); }
                "blockquote" => { flush(&mut loose, out); let mut inner = vec![]; blocks_of(&e.kids, &mut inner); out.push(Block::Quote(inner)); }
                "ul" | "ol" => {
                    flush(&mut loose, out);
                    let mut items = vec![];
                    for k in &e.kids { if let Node::El(li) = k { if li.tag == "li" {
                        let mut b = vec![]; blocks_of(&li.kids, &mut b);
                        if b.is_empty() { b.push(Block::Para(vec![])); }
                        items.push(b);
                    } } }
                    out.push(Block::List { ordered: e.tag == "ol", items });
                }
                "pre" => { flush(&mut loose, out); let mut t = String::new(); text_of(&e.kids, &mut t); out.push(Block::Code(t.trim_end_matches('\n').to_string())); }
                "hr" => { flush(&mut loose, out); out.push(Block::Rule); }
                "table" => {
                    flush(&mut loose, out);
                    let mut rows: Vec<Vec<Vec<Block>>> = vec![];
                    fn collect(nodes: &[Node], rows: &mut Vec<Vec<Vec<Block>>>) {
                        for k in nodes { if let Node::El(r) = k { match r.tag.as_str() {
                            "thead" | "tbody" | "tfoot" => collect(&r.kids, rows),
                            "tr" => {
                                let mut cells = vec![];
                                for c in &r.kids { if let Node::El(c) = c { if c.tag == "td" || c.tag == "th" {
                                    let mut b = vec![]; blocks_of(&c.kids, &mut b);
                                    if b.is_empty() { b.push(Block::Para(vec![])); }
                                    cells.push(b);
                                } } }
                                if !cells.is_empty() { rows.push(cells); }
                            }
                            _ => {}
                        } } }
                    }
                    collect(&e.kids, &mut rows);
                    if !rows.is_empty() { out.push(Block::Table(rows)); }
                }
                "div" | "section" | "article" | "body" | "html" | "main" | "header" | "footer" | "figure" | "li" | "tbody" | "thead" | "tr" | "td" | "th" => {
                    flush(&mut loose, out); blocks_of(&e.kids, out);
                }
                _ => inline_walk(std::slice::from_ref(n), &Fmt::default(), &mut loose),
            },
        }
    }
    flush(&mut loose, out);
}

pub fn from_html(src: &str) -> Doc { let mut out = vec![]; blocks_of(&parse_html(src), &mut out); out }

// ───────────────────────────── Doc → HTML ─────────────────────────────

pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() { match c { '&' => o.push_str("&amp;"), '<' => o.push_str("&lt;"), '>' => o.push_str("&gt;"), '"' => o.push_str("&quot;"), _ => o.push(c) } }
    o
}

fn html_inlines(v: &[Inline]) -> String {
    let mut o = String::new();
    for x in v {
        if x.br { o.push_str("<br>"); continue; }
        let mut t = esc(&x.text);
        if x.code { t = format!("<code>{t}</code>"); }
        if x.s { t = format!("<s>{t}</s>"); }
        if x.u { t = format!("<u>{t}</u>"); }
        if x.i { t = format!("<em>{t}</em>"); }
        if x.b { t = format!("<strong>{t}</strong>"); }
        if let Some(l) = &x.link { t = format!("<a href=\"{}\">{t}</a>", esc(l)); }
        o.push_str(&t);
    }
    o
}

pub fn to_html(doc: &[Block]) -> String {
    let mut o = String::new();
    for b in doc { html_block(b, &mut o); }
    o
}
fn html_block(b: &Block, o: &mut String) {
    match b {
        Block::Para(v) => { o.push_str("<p>"); o.push_str(&html_inlines(v)); o.push_str("</p>"); }
        Block::Heading(n, v) => { let n = (*n).clamp(1, 6); o.push_str(&format!("<h{n}>{}</h{n}>", html_inlines(v))); }
        Block::Quote(inner) => { o.push_str("<blockquote>"); for x in inner { html_block(x, o); } o.push_str("</blockquote>"); }
        Block::Code(t) => { o.push_str(&format!("<pre><code>{}</code></pre>", esc(t))); }
        Block::Rule => o.push_str("<hr>"),
        Block::List { ordered, items } => {
            let tag = if *ordered { "ol" } else { "ul" };
            o.push_str(&format!("<{tag}>"));
            for it in items { o.push_str("<li>"); for x in it { html_block(x, o); } o.push_str("</li>"); }
            o.push_str(&format!("</{tag}>"));
        }
        Block::Table(rows) => {
            o.push_str("<table><tbody>");
            for r in rows { o.push_str("<tr>"); for c in r { o.push_str("<td>"); for x in c { html_block(x, o); } o.push_str("</td>"); } o.push_str("</tr>"); }
            o.push_str("</tbody></table>");
        }
    }
}

// ───────────────────────────── plain text ─────────────────────────────

/// One paragraph per line, so a text file round-trips line for line.
pub fn from_text(s: &str) -> Doc {
    let s = s.strip_prefix('\u{feff}').unwrap_or(s);
    let body = s.strip_suffix('\n').unwrap_or(s);
    if s.is_empty() { return vec![Block::Para(vec![])]; }
    body.split('\n').map(|l| {
        let l = l.strip_suffix('\r').unwrap_or(l);
        Block::Para(if l.is_empty() { vec![] } else { vec![Inline { text: l.to_string(), ..Default::default() }] })
    }).collect()
}

fn text_lines(b: &Block, indent: &str, out: &mut Vec<String>) {
    match b {
        Block::Para(v) | Block::Heading(_, v) => { for l in plain(v).split('\n') { out.push(format!("{indent}{l}")); } }
        Block::Quote(inner) => { let mut tmp = vec![]; for x in inner { text_lines(x, "", &mut tmp); } for l in tmp { out.push(format!("{indent}> {l}")); } }
        Block::Code(t) => { for l in t.split('\n') { out.push(format!("{indent}{l}")); } }
        Block::Rule => out.push(format!("{indent}---")),
        Block::List { ordered, items } => {
            for (n, it) in items.iter().enumerate() {
                let marker = if *ordered { format!("{}. ", n + 1) } else { "- ".to_string() };
                let mut tmp = vec![];
                for x in it { text_lines(x, "", &mut tmp); }
                for (k, l) in tmp.iter().enumerate() {
                    if k == 0 { out.push(format!("{indent}{marker}{l}")); } else { out.push(format!("{indent}{}{l}", " ".repeat(marker.len()))); }
                }
                if tmp.is_empty() { out.push(format!("{indent}{marker}")); }
            }
        }
        Block::Table(rows) => {
            for r in rows {
                let cells: Vec<String> = r.iter().map(|c| { let mut t = vec![]; for x in c { text_lines(x, "", &mut t); } t.join(" ") }).collect();
                out.push(format!("{indent}{}", cells.join("\t")));
            }
        }
    }
}
pub fn to_text(doc: &[Block]) -> String {
    let mut lines = vec![];
    for b in doc { text_lines(b, "", &mut lines); }
    while lines.last().map_or(false, |l| l.is_empty()) && lines.len() > 1 { lines.pop(); }
    let t = lines.join("\n").replace('\u{a0}', " ");
    if t.is_empty() { t } else { t + "\n" }
}

// ───────────────────────────── Markdown ─────────────────────────────

fn md_escape(s: &str) -> String {
    let cs: Vec<char> = s.chars().collect();
    let mut o = String::with_capacity(s.len());
    for (i, &c) in cs.iter().enumerate() {
        let prev = if i > 0 { Some(cs[i - 1]) } else { None };
        let next = cs.get(i + 1).copied();
        let ws = |c: Option<char>| c.map_or(true, |c| c.is_whitespace());
        match c {
            '\\' | '`' | '[' | ']' => { o.push('\\'); o.push(c); }
            '*' if !(ws(prev) && ws(next)) => { o.push('\\'); o.push(c); }
            '_' if !(prev.map_or(false, |p| p.is_alphanumeric()) && next.map_or(false, |n| n.is_alphanumeric())) && !(ws(prev) && ws(next)) => { o.push('\\'); o.push(c); }
            '~' if next == Some('~') || prev == Some('~') => { o.push('\\'); o.push(c); }
            _ => o.push(c),
        }
    }
    o
}
fn md_line_start(mut l: String) -> String {
    let t = l.trim_start();
    let digits = t.chars().take_while(|c| c.is_ascii_digit()).count();
    let needs = t.starts_with("# ") || t.starts_with("## ") || t.starts_with("### ") || t.starts_with("#### ") || t.starts_with('>')
        || t.starts_with("- ") || t.starts_with("+ ") || t == "-" || t == "---" || t == "***" || t.starts_with("```") || t.starts_with("~~~")
        || (digits > 0 && (t[digits..].starts_with(". ") || t[digits..].starts_with(") ")));
    if needs { let pad = l.len() - l.trim_start().len(); l.insert(pad, '\\'); }
    l
}
fn md_run(x: &Inline) -> String {
    if x.code {
        let longest = x.text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
        let fence = "`".repeat(longest + 1);
        let pad = if x.text.starts_with('`') || x.text.ends_with('`') { " " } else { "" };
        let t = format!("{fence}{pad}{}{pad}{fence}", x.text);
        return match &x.link { Some(l) => format!("[{t}]({})", md_url(l)), None => t };
    }
    let trimmed = x.text.trim();
    if trimmed.is_empty() { return x.text.clone(); }
    let lead = &x.text[..x.text.len() - x.text.trim_start().len()];
    let trail = &x.text[x.text.trim_end().len()..];
    let mut t = md_escape(trimmed);
    if x.b && x.i { t = format!("***{t}***"); } else if x.b { t = format!("**{t}**"); } else if x.i { t = format!("*{t}*"); }
    if x.s { t = format!("~~{t}~~"); }
    if x.u { t = format!("<u>{t}</u>"); }
    if let Some(l) = &x.link { t = format!("[{t}]({})", md_url(l)); }
    format!("{lead}{t}{trail}")
}
fn md_url(u: &str) -> String { u.replace(' ', "%20").replace('(', "%28").replace(')', "%29") }
fn md_inlines(v: &[Inline]) -> String {
    let mut o = String::new();
    for x in v { if x.br { o.push_str("\\\n"); } else { o.push_str(&md_run(x)); } }
    o
}

fn md_block(b: &Block) -> String {
    match b {
        Block::Para(v) => md_line_start(md_inlines(v)),
        Block::Heading(n, v) => format!("{} {}", "#".repeat((*n).clamp(1, 6) as usize), md_inlines(v).replace("\\\n", " ")),
        Block::Quote(inner) => md_blocks(inner).lines().map(|l| if l.is_empty() { ">".to_string() } else { format!("> {l}") }).collect::<Vec<_>>().join("\n"),
        Block::Code(t) => {
            let longest = t.lines().map(|l| l.chars().take_while(|c| *c == '`').count()).max().unwrap_or(0).max(2);
            let f = "`".repeat(longest + 1);
            format!("{f}\n{t}\n{f}")
        }
        Block::Rule => "---".to_string(),
        Block::List { ordered, items } => {
            let loose = items.iter().any(|it| it.iter().filter(|b| matches!(b, Block::Para(_))).count() > 1);
            let mut parts = vec![];
            for (n, it) in items.iter().enumerate() {
                let marker = if *ordered { format!("{}. ", n + 1) } else { "- ".to_string() };
                let mut body = String::new();
                let mut prev: Option<&Block> = None;
                for x in it {
                    let r = md_block(x);
                    if prev.is_some() { body.push_str(if matches!(prev, Some(Block::Para(_))) && matches!(x, Block::List { .. }) { "\n" } else { "\n\n" }); }
                    body.push_str(&r);
                    prev = Some(x);
                }
                let mut o = String::new();
                for (k, l) in body.split('\n').enumerate() {
                    if k == 0 { o.push_str(&marker); o.push_str(l); } else { o.push('\n'); if !l.is_empty() { o.push_str(&" ".repeat(marker.len())); o.push_str(l); } }
                }
                parts.push(o);
            }
            parts.join(if loose { "\n\n" } else { "\n" })
        }
        Block::Table(rows) => {
            let cell = |c: &Vec<Block>| { let mut t = vec![]; for x in c { text_lines(x, "", &mut t); } t.join(" ").replace('|', "\\|") };
            let width = rows.iter().map(|r| r.len()).max().unwrap_or(1);
            let line = |r: &Vec<Vec<Block>>| { let mut cells: Vec<String> = r.iter().map(cell).collect(); cells.resize(width, String::new()); format!("| {} |", cells.join(" | ")) };
            let mut out = vec![line(&rows[0]), format!("|{}|", vec![" --- "; width].join("|"))];
            for r in &rows[1..] { out.push(line(r)); }
            out.join("\n")
        }
    }
}
fn md_blocks(doc: &[Block]) -> String {
    let parts: Vec<String> = doc.iter().filter(|b| !matches!(b, Block::Para(v) if v.is_empty())).map(md_block).collect();
    parts.join("\n\n")
}
pub fn to_markdown(doc: &[Block]) -> String { let t = md_blocks(doc); if t.is_empty() { t } else { t + "\n" } }

pub fn from_markdown(src: &str, rep: &mut Report) -> Doc {
    enum C { Root, Quote, Item, List(bool), Table, Row, Cell }
    struct Frame { c: C, blocks: Vec<Block>, items: Vec<Vec<Block>>, rows: Vec<Vec<Vec<Block>>>, cells: Vec<Vec<Block>> }
    let new = |c: C| Frame { c, blocks: vec![], items: vec![], rows: vec![], cells: vec![] };
    let src = src.strip_prefix('\u{feff}').unwrap_or(src);
    let mut stack = vec![new(C::Root)];
    let mut inl: Vec<Inline> = vec![];
    let mut f = Fmt::default();
    let (mut bold, mut ital, mut strike, mut under) = (0u32, 0u32, 0u32, 0u32);
    let mut code_text: Option<String> = None;
    let mut heading: Option<u8> = None;
    let mut in_image = 0u32;
    let opts = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH;
    macro_rules! push_inline { ($t:expr) => {{ let t: String = $t; if !t.is_empty() { inl.push(Inline { text: t, b: bold > 0, i: ital > 0, u: under > 0, s: strike > 0, code: false, link: f.link.clone(), br: false }); } }}; }
    fn close_para(inl: &mut Vec<Inline>, stack: &mut [Frame], heading: &mut Option<u8>) {
        let v = merge(std::mem::take(inl));
        let top = stack.last_mut().unwrap();
        match heading.take() { Some(n) => top.blocks.push(Block::Heading(n, v)), None => top.blocks.push(Block::Para(v)) }
    }
    for ev in Parser::new_ext(src, opts) {
        match ev {
            Event::Start(t) => {
                if matches!(t, Tag::List(_) | Tag::BlockQuote(_) | Tag::CodeBlock(_) | Tag::Table(_)) && !inl.is_empty() && matches!(stack.last().map(|f| &f.c), Some(C::Item)) {
                    close_para(&mut inl, &mut stack, &mut heading);
                }
                match t {
                Tag::Paragraph => {}
                Tag::Heading { level, .. } => heading = Some(match level { HeadingLevel::H1 => 1, HeadingLevel::H2 => 2, HeadingLevel::H3 => 3, HeadingLevel::H4 => 4, HeadingLevel::H5 => 5, HeadingLevel::H6 => 6 }),
                Tag::BlockQuote(_) => stack.push(new(C::Quote)),
                Tag::CodeBlock(_) => code_text = Some(String::new()),
                Tag::List(start) => stack.push(new(C::List(start.is_some()))),
                Tag::Item => stack.push(new(C::Item)),
                Tag::Emphasis => ital += 1,
                Tag::Strong => bold += 1,
                Tag::Strikethrough => strike += 1,
                Tag::Link { dest_url, .. } => f.link = safe_url(&dest_url),
                Tag::Image { .. } => { in_image += 1; rep.warn("images"); }
                Tag::Table(_) => stack.push(new(C::Table)),
                Tag::TableHead | Tag::TableRow => stack.push(new(C::Row)),
                Tag::TableCell => stack.push(new(C::Cell)),
                _ => {}
                }
            }
            Event::End(t) => match t {
                TagEnd::Paragraph | TagEnd::Heading(_) => close_para(&mut inl, &mut stack, &mut heading),
                TagEnd::BlockQuote(_) => { let fr = stack.pop().unwrap(); stack.last_mut().unwrap().blocks.push(Block::Quote(fr.blocks)); }
                TagEnd::CodeBlock => { let t = code_text.take().unwrap_or_default(); stack.last_mut().unwrap().blocks.push(Block::Code(t.trim_end_matches('\n').to_string())); }
                TagEnd::List(_) => { let fr = stack.pop().unwrap(); let ordered = matches!(fr.c, C::List(true)); stack.last_mut().unwrap().blocks.push(Block::List { ordered, items: fr.items }); }
                TagEnd::Item => {
                    if !inl.is_empty() { close_para(&mut inl, &mut stack, &mut heading); }
                    let mut fr = stack.pop().unwrap();
                    if fr.blocks.is_empty() { fr.blocks.push(Block::Para(vec![])); }
                    stack.last_mut().unwrap().items.push(fr.blocks);
                }
                TagEnd::Emphasis => ital = ital.saturating_sub(1),
                TagEnd::Strong => bold = bold.saturating_sub(1),
                TagEnd::Strikethrough => strike = strike.saturating_sub(1),
                TagEnd::Link => f.link = None,
                TagEnd::Image => in_image = in_image.saturating_sub(1),
                TagEnd::TableCell => {
                    let v = merge(std::mem::take(&mut inl));
                    stack.pop();
                    stack.last_mut().unwrap().cells.push(vec![Block::Para(v)]);
                }
                TagEnd::TableHead | TagEnd::TableRow => { let fr = stack.pop().unwrap(); stack.last_mut().unwrap().rows.push(fr.cells); }
                TagEnd::Table => { let fr = stack.pop().unwrap(); stack.last_mut().unwrap().blocks.push(Block::Table(fr.rows)); }
                _ => {}
            },
            Event::Text(t) => { if let Some(c) = code_text.as_mut() { c.push_str(&t); } else if in_image == 0 { push_inline!(t.to_string()); } else { push_inline!(t.to_string()); } }
            Event::Code(t) => inl.push(Inline { text: t.to_string(), code: true, link: f.link.clone(), ..Default::default() }),
            Event::SoftBreak => push_inline!(" ".into()),
            Event::HardBreak => inl.push(Inline { br: true, ..Default::default() }),
            Event::Rule => stack.last_mut().unwrap().blocks.push(Block::Rule),
            Event::Html(t) | Event::InlineHtml(t) => {
                let tag = t.trim().to_ascii_lowercase();
                if tag == "<u>" { under += 1; } else if tag == "</u>" { under = under.saturating_sub(1); }
                else { rep.warn("raw HTML in the Markdown (it is shown as plain text)"); push_inline!(t.to_string()); }
            }
            _ => {}
        }
    }
    if !inl.is_empty() { close_para(&mut inl, &mut stack, &mut heading); }
    while stack.len() > 1 { let fr = stack.pop().unwrap(); stack.last_mut().unwrap().blocks.extend(fr.blocks); }
    let mut d = stack.pop().unwrap().blocks;
    if d.is_empty() { d.push(Block::Para(vec![])); }
    d
}

// ───────────────────────────── docx: reading ─────────────────────────────

#[derive(Default, Debug)]
struct X { name: String, attrs: Vec<(String, String)>, kids: Vec<X>, text: String }
impl X {
    fn attr(&self, k: &str) -> Option<&str> { self.attrs.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str()) }
    fn child(&self, n: &str) -> Option<&X> { self.kids.iter().find(|k| k.name == n) }
    fn find_all<'a>(&'a self, n: &str, out: &mut Vec<&'a X>) { for k in &self.kids { if k.name == n { out.push(k); } k.find_all(n, out); } }
}

fn parse_xml(bytes: &[u8]) -> Option<X> {
    use quick_xml::events::Event as E;
    let mut r = quick_xml::Reader::from_reader(bytes);
    let mut buf = vec![];
    let mut stack: Vec<X> = vec![X::default()];
    let mk = |e: &quick_xml::events::BytesStart| -> X {
        let name = String::from_utf8_lossy(e.local_name().as_ref()).to_string();
        let attrs = e.attributes().flatten().map(|a| (String::from_utf8_lossy(a.key.local_name().as_ref()).to_string(), a.unescape_value().map(|v| v.to_string()).unwrap_or_default())).collect();
        X { name, attrs, kids: vec![], text: String::new() }
    };
    loop {
        match r.read_event_into(&mut buf) {
            Ok(E::Start(e)) => { if stack.len() > 200 { return None; } stack.push(mk(&e)); }
            Ok(E::Empty(e)) => { let x = mk(&e); stack.last_mut()?.kids.push(x); }
            Ok(E::End(_)) => { if stack.len() < 2 { return None; } let x = stack.pop()?; stack.last_mut()?.kids.push(x); }
            Ok(E::Text(t)) => { if let Ok(s) = t.unescape() { stack.last_mut()?.text.push_str(&s); } }
            Ok(E::CData(t)) => { stack.last_mut()?.text.push_str(&String::from_utf8_lossy(&t)); }
            Ok(E::Eof) => break,
            Err(_) => return None,
            _ => {}
        }
        buf.clear();
    }
    while stack.len() > 1 { let x = stack.pop()?; stack.last_mut()?.kids.push(x); }
    stack.pop()?.kids.into_iter().next()
}

struct Docx<'a> {
    rels: HashMap<String, String>,
    styles: HashMap<String, (String, Option<(String, u8)>)>, // id -> (lowercase name, numPr)
    num_abs: HashMap<String, String>,                       // numId -> abstractNumId
    abs_fmt: HashMap<String, Vec<String>>,                  // abstractNumId -> numFmt per level
    rep: &'a mut Report,
    stash_made: bool,
    style_loss: bool,
}

fn on(x: &X, n: &str) -> bool { x.child(n).map_or(false, |c| !matches!(c.attr("val"), Some("0") | Some("false") | Some("none"))) }

impl<'a> Docx<'a> {
    fn run(&mut self, r: &X, link: &Option<String>, out: &mut Vec<Inline>) {
        let (mut b, mut i, mut u, mut s, mut code) = (false, false, false, false, false);
        if let Some(p) = r.child("rPr") {
            b = on(p, "b"); i = on(p, "i"); u = on(p, "u"); s = on(p, "strike") || on(p, "dstrike");
            if let Some(f) = p.child("rFonts") {
                let name = f.attr("ascii").unwrap_or("").to_ascii_lowercase();
                code = ["courier", "consolas", "mono", "menlo"].iter().any(|m| name.contains(m));
                if !code && !name.is_empty() { self.style_loss = true; }
            }
            if let Some(c) = p.child("color") { if !matches!(c.attr("val"), Some("auto") | Some("000000") | None) { self.style_loss = true; } }
            if p.child("highlight").is_some() || p.child("sz").is_some() { self.style_loss = true; }
            if let Some(st) = p.child("rStyle") { if st.attr("val").map_or(false, |v| v.to_ascii_lowercase().contains("code")) { code = true; } }
        }
        for k in &r.kids {
            let mut push = |t: String| out.push(Inline { text: t, b, i, u, s, code, link: link.clone(), br: false });
            match k.name.as_str() {
                "t" => push(k.text.clone()),
                "tab" => push("\t".into()),
                "noBreakHyphen" => push("-".into()),
                "br" | "cr" => { if k.attr("type") != Some("page") { out.push(Inline { br: true, ..Default::default() }); } }
                "drawing" | "pict" | "object" | "AlternateContent" => self.rep.warn("images, drawings or text boxes"),
                "footnoteReference" | "endnoteReference" => self.rep.warn("footnotes"),
                _ => {}
            }
        }
    }
    fn inline_children(&mut self, p: &X, link: &Option<String>, out: &mut Vec<Inline>) {
        for k in &p.kids {
            match k.name.as_str() {
                "r" => self.run(k, link, out),
                "hyperlink" => {
                    let l = k.attr("id").and_then(|id| self.rels.get(id)).and_then(|t| safe_url(t)).or_else(|| link.clone());
                    self.inline_children(k, &l, out);
                }
                "ins" => { self.rep.warn("tracked changes"); self.inline_children(k, link, out); }
                "del" => self.rep.warn("tracked changes"),
                "smartTag" | "fldSimple" | "sdtContent" | "sdt" => self.inline_children(k, link, out),
                _ => {}
            }
        }
    }
    fn list_info(&self, p: &X) -> Option<(bool, u8, String)> {
        let ppr = p.child("pPr");
        let mut np: Option<(String, u8)> = ppr.and_then(|q| q.child("numPr")).map(|n| (n.child("numId").and_then(|x| x.attr("val")).unwrap_or("0").to_string(), n.child("ilvl").and_then(|x| x.attr("val")).and_then(|v| v.parse().ok()).unwrap_or(0)));
        if np.is_none() {
            if let Some(st) = ppr.and_then(|q| q.child("pStyle")).and_then(|s| s.attr("val")) { np = self.styles.get(st).and_then(|(_, n)| n.clone()); }
        }
        let (id, lvl) = np?;
        if id == "0" || id.is_empty() { return None; }
        let abs = self.num_abs.get(&id)?;
        let fmt = self.abs_fmt.get(abs).and_then(|v| v.get(lvl as usize)).map(String::as_str).unwrap_or("decimal");
        Some((fmt != "bullet" && fmt != "none", lvl.min(8), id))
    }
    fn paragraph(&mut self, p: &X) -> Block {
        let mut inl = vec![];
        self.inline_children(p, &None, &mut inl);
        let inl = merge(inl);
        let style = p.child("pPr").and_then(|q| q.child("pStyle")).and_then(|s| s.attr("val")).unwrap_or("");
        let name = self.styles.get(style).map(|(n, _)| n.as_str()).unwrap_or("").to_string();
        let sl = style.to_ascii_lowercase();
        let level = |s: &str| -> Option<u8> { s.strip_prefix("heading").map(|r| r.trim()).and_then(|r| r.parse::<u8>().ok()) };
        if let Some(n) = level(&name).or_else(|| level(&sl)) { return Block::Heading(n.clamp(1, 6), inl); }
        if name == "title" || sl == "title" { return Block::Heading(1, inl); }
        if name == "subtitle" || sl == "subtitle" { return Block::Heading(2, inl); }
        if ["code", "source code", "preformatted text", "html preformatted"].contains(&name.as_str()) || sl == "code" {
            return Block::Code(plain(&inl));
        }
        if ["quote", "intense quote", "block text"].contains(&name.as_str()) || sl == "quote" { return Block::Quote(vec![Block::Para(inl)]); }
        Block::Para(inl)
    }
    fn blocks(&mut self, parent: &X, out: &mut Vec<Block>) {
        let mut lists: Vec<(bool, Vec<Vec<Block>>, String)> = vec![];
        fn close_to(lists: &mut Vec<(bool, Vec<Vec<Block>>, String)>, keep: usize, out: &mut Vec<Block>) {
            while lists.len() > keep {
                let (ordered, items, _) = lists.pop().unwrap();
                let b = Block::List { ordered, items };
                match lists.last_mut() { Some(parent) => { if parent.1.is_empty() { parent.1.push(vec![]); } parent.1.last_mut().unwrap().push(b); } None => out.push(b) }
            }
        }
        for k in &parent.kids {
            match k.name.as_str() {
                "p" => {
                    if let Some((ordered, lvl, num)) = self.list_info(k) {
                        let lvl = lvl as usize;
                        close_to(&mut lists, lvl + 1, out);
                        while lists.len() < lvl + 1 { lists.push((ordered, vec![], num.clone())); }
                        // a different list (another numId) or another kind starts a new list, so numbering restarts
                        if lists[lvl].0 != ordered || lists[lvl].2 != num { close_to(&mut lists, lvl, out); lists.push((ordered, vec![], num.clone())); }
                        let b = self.paragraph(k);
                        let b = match b { Block::Heading(_, v) => Block::Para(v), o => o };
                        lists[lvl].1.push(vec![b]);
                    } else {
                        close_to(&mut lists, 0, out);
                        let empty = !k.kids.iter().any(|c| c.name != "pPr");
                        // Word needs a paragraph after a table; ours is a spacer, not content
                        if empty && matches!(out.last(), Some(Block::Table(_))) { continue; }
                        let b = self.paragraph(k);
                        match (out.last_mut(), b) {
                            (Some(Block::Code(prev)), Block::Code(t)) => { prev.push('\n'); prev.push_str(&t); }
                            (_, b) => out.push(b),
                        }
                    }
                }
                "tbl" => {
                    close_to(&mut lists, 0, out);
                    let mut rows = vec![];
                    for tr in k.kids.iter().filter(|x| x.name == "tr") {
                        let mut cells = vec![];
                        for tc in tr.kids.iter().filter(|x| x.name == "tc") {
                            if let Some(pr) = tc.child("tcPr") { if pr.child("vMerge").is_some() || pr.child("gridSpan").is_some() { self.rep.warn("merged table cells"); } }
                            let mut b = vec![]; self.blocks(tc, &mut b);
                            if b.is_empty() { b.push(Block::Para(vec![])); }
                            cells.push(b);
                        }
                        if !cells.is_empty() { rows.push(cells); }
                    }
                    if !rows.is_empty() { out.push(Block::Table(rows)); }
                }
                "sdt" | "sdtContent" | "ins" => { close_to(&mut lists, 0, out); self.blocks(k, out); }
                _ => {}
            }
        }
        close_to(&mut lists, 0, out);
    }
}

pub struct Opened { pub doc: Doc, pub report: Report }

pub fn from_docx(bytes: &[u8]) -> Result<Opened, String> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| "not a Word document".to_string())?;
    let names: Vec<String> = zip.file_names().map(String::from).collect();
    let mut read = |n: &str| -> Option<Vec<u8>> {
        let f = zip.by_name(n).ok()?;
        let mut v = vec![];
        f.take(64 * 1024 * 1024).read_to_end(&mut v).ok()?;
        Some(v)
    };
    let main = read("word/document.xml").ok_or("this file has no document body")?;
    let root = parse_xml(&main).ok_or("the document could not be read")?;
    let body = root.child("body").ok_or("the document has no body")?;
    let mut rep = Report::default();
    if names.iter().any(|n| n.starts_with("word/media/")) { rep.warn("images, drawings or text boxes"); }
    if names.iter().any(|n| n.starts_with("word/header") || n.starts_with("word/footer")) { rep.warn("headers and footers"); }
    if names.iter().any(|n| n == "word/comments.xml") { rep.warn("comments"); }
    if names.iter().any(|n| n.starts_with("word/charts/")) { rep.warn("charts"); }
    let mut d = Docx { rels: HashMap::new(), styles: HashMap::new(), num_abs: HashMap::new(), abs_fmt: HashMap::new(), rep: &mut rep, stash_made: false, style_loss: false };
    if let Some(app) = read("docProps/app.xml") { d.stash_made = String::from_utf8_lossy(&app).contains("<Application>Stash"); }
    if let Some(x) = read("word/_rels/document.xml.rels").and_then(|b| parse_xml(&b)) {
        for r in x.kids.iter().filter(|k| k.name == "Relationship") {
            if let (Some(id), Some(t)) = (r.attr("Id"), r.attr("Target")) { d.rels.insert(id.to_string(), t.to_string()); }
        }
    }
    if let Some(x) = read("word/styles.xml").and_then(|b| parse_xml(&b)) {
        for s in x.kids.iter().filter(|k| k.name == "style") {
            let id = s.attr("styleId").unwrap_or("").to_string();
            let name = s.child("name").and_then(|n| n.attr("val")).unwrap_or("").to_ascii_lowercase();
            let np = s.child("pPr").and_then(|p| p.child("numPr")).map(|n| (n.child("numId").and_then(|x| x.attr("val")).unwrap_or("0").to_string(), n.child("ilvl").and_then(|x| x.attr("val")).and_then(|v| v.parse().ok()).unwrap_or(0u8)));
            d.styles.insert(id, (name, np));
        }
    }
    if let Some(x) = read("word/numbering.xml").and_then(|b| parse_xml(&b)) {
        for a in x.kids.iter().filter(|k| k.name == "abstractNum") {
            let id = a.attr("abstractNumId").unwrap_or("").to_string();
            let mut lv: Vec<(usize, String)> = a.kids.iter().filter(|k| k.name == "lvl").map(|l| (l.attr("ilvl").and_then(|v| v.parse().ok()).unwrap_or(0), l.child("numFmt").and_then(|n| n.attr("val")).unwrap_or("decimal").to_string())).collect();
            lv.sort_by_key(|x| x.0);
            d.abs_fmt.insert(id, lv.into_iter().map(|x| x.1).collect());
        }
        for n in x.kids.iter().filter(|k| k.name == "num") {
            if let (Some(id), Some(a)) = (n.attr("numId"), n.child("abstractNumId").and_then(|a| a.attr("val"))) { d.num_abs.insert(id.to_string(), a.to_string()); }
        }
    }
    let mut doc = vec![];
    d.blocks(body, &mut doc);
    let (stash_made, style_loss) = (d.stash_made, d.style_loss);
    if style_loss && !stash_made { rep.warn("fonts, sizes and colours"); }
    let mut all = vec![]; root.find_all("footnoteReference", &mut all);
    if !all.is_empty() { rep.warn("footnotes"); }
    if doc.is_empty() { doc.push(Block::Para(vec![])); }
    Ok(Opened { doc, report: rep })
}

// ───────────────────────────── docx: writing ─────────────────────────────

struct Writer { rels: Vec<(String, String)>, nums: Vec<u32>, next_num: u32 }

fn xesc(s: &str) -> String { esc(s) }

impl Writer {
    fn runs(&mut self, v: &[Inline]) -> String {
        let mut o = String::new();
        for x in v {
            if x.br { o.push_str("<w:r><w:br/></w:r>"); continue; }
            let mut rpr = String::new();
            if x.link.is_some() { rpr.push_str("<w:rStyle w:val=\"Hyperlink\"/>"); }
            if x.code { rpr.push_str("<w:rFonts w:ascii=\"Courier New\" w:hAnsi=\"Courier New\" w:cs=\"Courier New\"/>"); }
            if x.b { rpr.push_str("<w:b/>"); }
            if x.i { rpr.push_str("<w:i/>"); }
            if x.s { rpr.push_str("<w:strike/>"); }
            if x.u { rpr.push_str("<w:u w:val=\"single\"/>"); }
            let rpr = if rpr.is_empty() { String::new() } else { format!("<w:rPr>{rpr}</w:rPr>") };
            let mut body = String::new();
            for (n, part) in x.text.split('\n').enumerate() {
                if n > 0 { body.push_str("<w:br/>"); }
                for (m, seg) in part.split('\t').enumerate() {
                    if m > 0 { body.push_str("<w:tab/>"); }
                    if !seg.is_empty() { body.push_str(&format!("<w:t xml:space=\"preserve\">{}</w:t>", xesc(seg))); }
                }
            }
            let run = format!("<w:r>{rpr}{body}</w:r>");
            match &x.link {
                Some(l) if !l.starts_with('#') => {
                    let id = format!("rId{}", 10 + self.rels.len());
                    self.rels.push((id.clone(), l.clone()));
                    o.push_str(&format!("<w:hyperlink r:id=\"{id}\">{run}</w:hyperlink>"));
                }
                _ => o.push_str(&run),
            }
        }
        o
    }
    fn para(&mut self, style: Option<&str>, num: Option<(u32, u8)>, v: &[Inline], extra: &str) -> String {
        let mut ppr = String::new();
        if let Some(s) = style { ppr.push_str(&format!("<w:pStyle w:val=\"{s}\"/>")); }
        if let Some((id, lvl)) = num { ppr.push_str(&format!("<w:numPr><w:ilvl w:val=\"{lvl}\"/><w:numId w:val=\"{id}\"/></w:numPr>")); }
        ppr.push_str(extra);
        let ppr = if ppr.is_empty() { String::new() } else { format!("<w:pPr>{ppr}</w:pPr>") };
        format!("<w:p>{ppr}{}</w:p>", self.runs(v))
    }
    fn block(&mut self, b: &Block, depth: u8, list: Option<(u32, u8)>, quote: bool, out: &mut String) {
        match b {
            Block::Para(v) => {
                let style = if quote { Some("Quote") } else if list.is_some() { Some("ListParagraph") } else { None };
                let s = self.para(style, list, v, "");
                out.push_str(&s);
            }
            Block::Heading(n, v) => { let st = format!("Heading{}", (*n).clamp(1, 6)); let s = self.para(Some(&st), None, v, ""); out.push_str(&s); }
            Block::Quote(inner) => { for x in inner { self.block(x, depth, list, true, out); } }
            Block::Code(t) => {
                for line in t.split('\n') {
                    let v = if line.is_empty() { vec![] } else { vec![Inline { text: line.to_string(), code: true, ..Default::default() }] };
                    let s = self.para(Some("Code"), None, &v, "");
                    out.push_str(&s);
                }
            }
            Block::Rule => out.push_str("<w:p><w:pPr><w:pBdr><w:bottom w:val=\"single\" w:sz=\"6\" w:space=\"1\" w:color=\"A6A6A6\"/></w:pBdr></w:pPr></w:p>"),
            Block::List { ordered, items } => {
                let id = if *ordered { self.next_num += 1; self.nums.push(self.next_num); self.next_num } else { 1 };
                let lvl = list.map_or(0, |(_, l)| l + 1).min(8);
                for it in items {
                    if it.is_empty() { let s = self.para(Some("ListParagraph"), Some((id, lvl)), &[], ""); out.push_str(&s); }
                    for (k, x) in it.iter().enumerate() {
                        match x {
                            Block::Para(_) if k == 0 => self.block(x, depth, Some((id, lvl)), false, out),
                            Block::Para(_) => self.block(x, depth, Some((id, lvl)), false, out),
                            Block::List { .. } => self.block(x, depth + 1, Some((id, lvl)), false, out),
                            other => self.block(other, depth, Some((id, lvl)), false, out),
                        }
                    }
                }
            }
            Block::Table(rows) => {
                let cols = rows.iter().map(|r| r.len()).max().unwrap_or(1);
                let w = 9360 / cols.max(1);
                out.push_str("<w:tbl><w:tblPr><w:tblStyle w:val=\"TableGrid\"/><w:tblW w:w=\"5000\" w:type=\"pct\"/></w:tblPr><w:tblGrid>");
                for _ in 0..cols { out.push_str(&format!("<w:gridCol w:w=\"{w}\"/>")); }
                out.push_str("</w:tblGrid>");
                for r in rows {
                    out.push_str("<w:tr>");
                    for c in r {
                        out.push_str(&format!("<w:tc><w:tcPr><w:tcW w:w=\"{w}\" w:type=\"dxa\"/></w:tcPr>"));
                        let mut inner = String::new();
                        for x in c { self.block(x, depth, None, false, &mut inner); }
                        if inner.is_empty() { inner.push_str("<w:p/>"); }
                        out.push_str(&inner);
                        out.push_str("</w:tc>");
                    }
                    for _ in r.len()..cols { out.push_str(&format!("<w:tc><w:tcPr><w:tcW w:w=\"{w}\" w:type=\"dxa\"/></w:tcPr><w:p/></w:tc>")); }
                    out.push_str("</w:tr>");
                }
                out.push_str("</w:tbl><w:p/>");
            }
        }
    }
}

const NS: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"";

fn styles_xml() -> String {
    let heading = |n: u32, sz: u32, before: u32| format!(
        "<w:style w:type=\"paragraph\" w:styleId=\"Heading{n}\"><w:name w:val=\"heading {n}\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:qFormat/><w:pPr><w:keepNext/><w:spacing w:before=\"{before}\" w:after=\"80\"/><w:outlineLvl w:val=\"{}\"/></w:pPr><w:rPr><w:b/><w:sz w:val=\"{sz}\"/></w:rPr></w:style>", n - 1);
    let mut s = format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><w:styles {NS}>");
    s.push_str("<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii=\"Calibri\" w:hAnsi=\"Calibri\" w:eastAsia=\"Calibri\" w:cs=\"Calibri\"/><w:sz w:val=\"22\"/><w:szCs w:val=\"22\"/><w:lang w:val=\"en-US\"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after=\"160\" w:line=\"259\" w:lineRule=\"auto\"/></w:pPr></w:pPrDefault></w:docDefaults>");
    s.push_str("<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/><w:qFormat/></w:style>");
    s.push_str("<w:style w:type=\"character\" w:default=\"1\" w:styleId=\"DefaultParagraphFont\"><w:name w:val=\"Default Paragraph Font\"/><w:uiPriority w:val=\"1\"/><w:semiHidden/></w:style>");
    for (n, sz, before) in [(1, 40, 360), (2, 32, 280), (3, 28, 240), (4, 24, 200), (5, 22, 200), (6, 22, 200)] { s.push_str(&heading(n, sz, before)); }
    s.push_str("<w:style w:type=\"paragraph\" w:styleId=\"ListParagraph\"><w:name w:val=\"List Paragraph\"/><w:basedOn w:val=\"Normal\"/><w:qFormat/><w:pPr><w:spacing w:after=\"60\"/><w:contextualSpacing/></w:pPr></w:style>");
    s.push_str("<w:style w:type=\"paragraph\" w:styleId=\"Quote\"><w:name w:val=\"Quote\"/><w:basedOn w:val=\"Normal\"/><w:qFormat/><w:pPr><w:pBdr><w:left w:val=\"single\" w:sz=\"18\" w:space=\"8\" w:color=\"A6A6A6\"/></w:pBdr><w:ind w:left=\"360\"/></w:pPr><w:rPr><w:i/><w:color w:val=\"595959\"/></w:rPr></w:style>");
    s.push_str("<w:style w:type=\"paragraph\" w:styleId=\"Code\"><w:name w:val=\"Code\"/><w:basedOn w:val=\"Normal\"/><w:qFormat/><w:pPr><w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"F2F2F2\"/><w:spacing w:after=\"0\" w:line=\"240\" w:lineRule=\"auto\"/></w:pPr><w:rPr><w:rFonts w:ascii=\"Courier New\" w:hAnsi=\"Courier New\" w:cs=\"Courier New\"/><w:sz w:val=\"20\"/></w:rPr></w:style>");
    s.push_str("<w:style w:type=\"character\" w:styleId=\"Hyperlink\"><w:name w:val=\"Hyperlink\"/><w:basedOn w:val=\"DefaultParagraphFont\"/><w:rPr><w:color w:val=\"0563C1\"/><w:u w:val=\"single\"/></w:rPr></w:style>");
    s.push_str("<w:style w:type=\"table\" w:default=\"1\" w:styleId=\"TableNormal\"><w:name w:val=\"Normal Table\"/><w:uiPriority w:val=\"99\"/><w:semiHidden/><w:tblPr><w:tblInd w:w=\"0\" w:type=\"dxa\"/><w:tblCellMar><w:top w:w=\"0\" w:type=\"dxa\"/><w:left w:w=\"108\" w:type=\"dxa\"/><w:bottom w:w=\"0\" w:type=\"dxa\"/><w:right w:w=\"108\" w:type=\"dxa\"/></w:tblCellMar></w:tblPr></w:style>");
    s.push_str("<w:style w:type=\"table\" w:styleId=\"TableGrid\"><w:name w:val=\"Table Grid\"/><w:basedOn w:val=\"TableNormal\"/><w:tblPr><w:tblBorders><w:top w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"A6A6A6\"/><w:left w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"A6A6A6\"/><w:bottom w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"A6A6A6\"/><w:right w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"A6A6A6\"/><w:insideH w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"A6A6A6\"/><w:insideV w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"A6A6A6\"/></w:tblBorders></w:tblPr></w:style>");
    s.push_str("</w:styles>");
    s
}

fn numbering_xml(ordered_ids: &[u32]) -> String {
    let mut s = format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><w:numbering {NS}>");
    for (abs, bullet) in [(0u32, true), (1, false)] {
        s.push_str(&format!("<w:abstractNum w:abstractNumId=\"{abs}\"><w:nsid w:val=\"5A5A000{abs}\"/><w:multiLevelType w:val=\"hybridMultilevel\"/><w:tmpl w:val=\"5A5B000{abs}\"/>"));
        for lvl in 0..9u32 {
            let (fmt, text) = if bullet { ("bullet".to_string(), "\u{2022}".to_string()) } else {
                (["decimal", "lowerLetter", "lowerRoman"][(lvl % 3) as usize].to_string(), format!("%{}.", lvl + 1))
            };
            s.push_str(&format!("<w:lvl w:ilvl=\"{lvl}\"><w:start w:val=\"1\"/><w:numFmt w:val=\"{fmt}\"/><w:lvlText w:val=\"{text}\"/><w:lvlJc w:val=\"left\"/><w:pPr><w:ind w:left=\"{}\" w:hanging=\"360\"/></w:pPr></w:lvl>", 720 * (lvl + 1)));
        }
        s.push_str("</w:abstractNum>");
    }
    s.push_str("<w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num>");
    for id in ordered_ids {
        s.push_str(&format!("<w:num w:numId=\"{id}\"><w:abstractNumId w:val=\"1\"/>"));
        for lvl in 0..9 { s.push_str(&format!("<w:lvlOverride w:ilvl=\"{lvl}\"><w:startOverride w:val=\"1\"/></w:lvlOverride>")); }
        s.push_str("</w:num>");
    }
    s.push_str("</w:numbering>");
    s
}

pub fn to_docx(doc: &[Block]) -> Vec<u8> {
    let mut w = Writer { rels: vec![], nums: vec![], next_num: 1 };
    let mut body = String::new();
    for b in doc { w.block(b, 0, None, false, &mut body); }
    if body.is_empty() { body.push_str("<w:p/>"); }
    let document = format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><w:document {NS}><w:body>{body}<w:sectPr><w:pgSz w:w=\"12240\" w:h=\"15840\"/><w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/></w:sectPr></w:body></w:document>");
    let mut rels = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/><Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering\" Target=\"numbering.xml\"/>");
    for (id, target) in &w.rels {
        rels.push_str(&format!("<Relationship Id=\"{id}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink\" Target=\"{}\" TargetMode=\"External\"/>", xesc(target)));
    }
    rels.push_str("</Relationships>");
    let content_types = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/><Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/><Override PartName=\"/word/numbering.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml\"/><Override PartName=\"/docProps/app.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.extended-properties+xml\"/></Types>";
    let root_rels = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/><Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/extended-properties\" Target=\"docProps/app.xml\"/></Relationships>";
    let app = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Properties xmlns=\"http://schemas.openxmlformats.org/officeDocument/2006/extended-properties\"><Application>Stash</Application></Properties>";
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, data) in [("[Content_Types].xml", content_types.to_string()), ("_rels/.rels", root_rels.to_string()), ("docProps/app.xml", app.to_string()),
        ("word/document.xml", document), ("word/_rels/document.xml.rels", rels), ("word/styles.xml", styles_xml()), ("word/numbering.xml", numbering_xml(&w.nums))] {
        let _ = z.start_file(name, opts);
        let _ = z.write_all(data.as_bytes());
    }
    z.finish().map(|c| c.into_inner()).unwrap_or_default()
}

// ───────────────────────────── tests ─────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn rt_html(h: &str) -> String { to_html(&from_html(h)) }

    #[test]
    fn html_is_rebuilt_from_a_safe_whitelist() {
        let h = rt_html("<p>hi <script>alert(1)</script><b onclick=\"x()\">bold</b> <a href=\"javascript:alert(1)\">bad</a> <a href=\"https://e.com/?a=1&amp;b=2\">ok</a></p><img src=x onerror=y><iframe src=z></iframe>");
        assert!(!h.contains("script") && !h.contains("onclick") && !h.contains("javascript") && !h.contains("img") && !h.contains("iframe"), "{h}");
        assert!(h.contains("<strong>bold</strong>") && h.contains("href=\"https://e.com/?a=1&amp;b=2\""), "{h}");
    }

    #[test]
    fn html_round_trips_the_editor_subset() {
        let h = "<h1>Title</h1><p>A <strong>bold</strong>, <em>italic</em>, <u>under</u> and <s>strike</s> with <code>code</code>.</p><ul><li><p>one</p><ul><li><p>nested</p></li></ul></li><li><p>two</p></li></ul><ol><li><p>a</p></li></ol><blockquote><p>q</p></blockquote><pre><code>let x = 1;\nlet y = 2;</code></pre><hr><table><tbody><tr><td><p>a</p></td><td><p>b</p></td></tr></tbody></table><p></p>";
        assert_eq!(rt_html(h), h);
    }

    #[test]
    fn text_round_trips_line_for_line() {
        for t in ["one\ntwo\n\nthree\n", "single", "\n\nlead\n", "  indented\n\tTabbed\n"] {
            let want = if t.ends_with('\n') { t.to_string() } else { format!("{t}\n") };
            assert_eq!(to_text(&from_text(t)), want, "{t:?}");
        }
        assert_eq!(to_text(&from_html("<p>a</p><p></p><p>b</p>")), "a\n\nb\n");
        assert_eq!(to_text(&from_html("<ul><li><p>x</p><ul><li><p>y</p></li></ul></li></ul><ol><li><p>z</p></li></ol>")), "- x\n  - y\n1. z\n");
    }

    #[test]
    fn markdown_round_trips_common_documents() {
        let md = "# Notes\n\nSome **bold**, *italic* and ~~gone~~ text with `code` and a [link](https://example.com).\n\n## List\n\n- one\n  - nested\n- two\n\n1. first\n2. second\n\n> quoted\n\n```\nfn main() {}\n```\n\n---\n\n| a | b |\n| --- | --- |\n| 1 | 2 |\n";
        let mut r = Report::default();
        let d = from_markdown(md, &mut r);
        assert_eq!(to_markdown(&d), md);
        assert!(r.warnings.is_empty());
        // and what the editor makes of it
        let h = to_html(&d);
        assert!(h.contains("<h1>Notes</h1>") && h.contains("<strong>bold</strong>") && h.contains("<ol>") && h.contains("<table>"), "{h}");
    }

    #[test]
    fn markdown_edge_cases() {
        let mut r = Report::default();
        // literal markup characters are escaped, snake_case and arithmetic are left alone
        let d = from_html("<p>2 * 3 = 6, snake_case_name, *not italic*, # not a heading, 1. not a list</p>");
        let md = to_markdown(&d);
        let back = from_markdown(&md, &mut r);
        assert_eq!(plain(match &back[0] { Block::Para(v) => v, _ => panic!() }), "2 * 3 = 6, snake_case_name, *not italic*, # not a heading, 1. not a list", "{md}");
        // spaces move outside emphasis so it stays valid Markdown
        let d = from_html("<p>x<strong> bold </strong>y</p>");
        assert_eq!(to_markdown(&d), "x **bold** y\n");
        // underline survives as inline HTML
        let d = from_markdown("a <u>under</u> b", &mut r);
        assert!(matches!(&d[0], Block::Para(v) if v.iter().any(|x| x.u && x.text == "under")));
        // raw HTML is shown as text and reported
        let mut r2 = Report::default();
        from_markdown("<div>hi</div>\n", &mut r2);
        assert!(!r2.warnings.is_empty());
        // dangerous links are dropped
        let d = from_markdown("[x](javascript:alert(1))", &mut Report::default());
        assert!(!to_html(&d).contains("javascript"));
        assert_eq!(to_markdown(&from_html("")), "");
    }

    #[test]
    fn docx_round_trips_and_is_a_valid_package() {
        let h = "<h1>Title</h1><h2>Sub</h2><p>A <strong>bold</strong> <em>italic</em> <u>u</u> <s>s</s> <code>c</code> <a href=\"https://example.com/a?b=1&amp;c=2\">link</a><br>after break</p><ul><li><p>one</p><ul><li><p>nested</p></li></ul></li><li><p>two</p></li></ul><ol><li><p>a</p></li><li><p>b</p></li></ol><ol><li><p>restart</p></li></ol><blockquote><p>quote</p></blockquote><pre><code>x = 1\ny = 2</code></pre><table><tbody><tr><td><p>a</p></td><td><p>b</p></td></tr><tr><td><p>c</p></td><td><p>d</p></td></tr></tbody></table><p>end &amp; &lt;done&gt;</p>";
        let bytes = to_docx(&from_html(h));
        let opened = from_docx(&bytes).expect("our own docx opens");
        assert!(opened.report.warnings.is_empty(), "{:?}", opened.report.warnings);
        let back = to_html(&opened.doc);
        // table cells and the rest come back identical
        assert_eq!(back, to_html(&from_html(h)), "\n{back}");
        // package essentials
        let z = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
        let names: Vec<&str> = z.file_names().collect();
        for n in ["[Content_Types].xml", "_rels/.rels", "word/document.xml", "word/styles.xml", "word/numbering.xml", "word/_rels/document.xml.rels"] { assert!(names.contains(&n), "{n} in {names:?}"); }
    }

    #[test]
    fn docx_reading_flags_what_it_cannot_keep() {
        // a hand-made document with an image reference, a comment part, merged cells and tracked changes
        let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let o = zip::write::SimpleFileOptions::default();
        z.start_file("word/document.xml", o).unwrap();
        z.write_all(format!("<?xml version=\"1.0\"?><w:document {NS}><w:body><w:p><w:r><w:rPr><w:color w:val=\"FF0000\"/></w:rPr><w:t>red</w:t></w:r><w:r><w:drawing/></w:r></w:p><w:tbl><w:tr><w:tc><w:tcPr><w:gridSpan w:val=\"2\"/></w:tcPr><w:p><w:r><w:t>wide</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p><w:ins><w:r><w:t>new</w:t></w:r></w:ins><w:del><w:r><w:delText>old</w:delText></w:r></w:del></w:p></w:body></w:document>").as_bytes()).unwrap();
        z.start_file("word/comments.xml", o).unwrap(); z.write_all(b"<w:comments/>").unwrap();
        z.start_file("word/media/image1.png", o).unwrap(); z.write_all(b"x").unwrap();
        let bytes = z.finish().unwrap().into_inner();
        let r = from_docx(&bytes).unwrap();
        let w = r.report.warnings.join("|");
        for k in ["images", "comments", "merged table cells", "tracked changes", "fonts, sizes and colours"] { assert!(w.contains(k), "{k} in {w}"); }
        assert!(to_html(&r.doc).contains("new") && !to_html(&r.doc).contains("old"));
        assert!(from_docx(b"not a zip").is_err());
    }

    #[test]
    fn docx_headings_and_lists_from_word_style_ids() {
        let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let o = zip::write::SimpleFileOptions::default();
        z.start_file("word/document.xml", o).unwrap();
        z.write_all(format!("<w:document {NS}><w:body><w:p><w:pPr><w:pStyle w:val=\"Heading2\"/></w:pPr><w:r><w:t>H</w:t></w:r></w:p><w:p><w:pPr><w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"3\"/></w:numPr></w:pPr><w:r><w:t>item</w:t></w:r></w:p></w:body></w:document>").as_bytes()).unwrap();
        z.start_file("word/numbering.xml", o).unwrap();
        z.write_all(format!("<w:numbering {NS}><w:abstractNum w:abstractNumId=\"7\"><w:lvl w:ilvl=\"0\"><w:numFmt w:val=\"decimal\"/></w:lvl></w:abstractNum><w:num w:numId=\"3\"><w:abstractNumId w:val=\"7\"/></w:num></w:numbering>").as_bytes()).unwrap();
        let r = from_docx(&z.finish().unwrap().into_inner()).unwrap();
        assert_eq!(to_html(&r.doc), "<h2>H</h2><ol><li><p>item</p></li></ol>");
    }

    #[test]
    fn hostile_html_does_not_panic_or_run_away() {
        let deep = "<div>".repeat(5000) + "x" + &"</div>".repeat(5000);
        let _ = to_html(&from_html(&deep));
        for s in ["<", "<<<>>>", "<p", "<a href=\"", "&#xFFFFFFFF;&#;&;", "<!-- unterminated", "</", "<p></p></p></p>", "<ü>é</ü>", "<table><tr><td>x"] { let _ = to_html(&from_html(s)); }
        assert_eq!(decode_entities("a &amp; b &lt;c&gt; &#65;&#x42; &bogus; &"), "a & b <c> AB &bogus; &");
    }
}
