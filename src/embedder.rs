//! Built-in CPU embedder + in-memory int8 vector index.
//!
//! The embedder is a deterministic *feature-hashing* model (word unigrams/bigrams + char n-grams,
//! signed-hashed into DIM buckets, sublinear TF, L2-normalised, quantised to int8). It needs no model
//! download, runs in microseconds, and gives fuzzy/subword similarity. It sits behind `embed()` so a
//! neural ONNX model can be dropped in later without touching the pipeline (see README).

use std::collections::HashMap;

/// Dimension of the built-in hashed fallback embedder.
pub const HASH_DIM: usize = 512;
const HASH_NAME: &str = "builtin-hash-512 (int8)";

// ---- backend selection: neural ONNX model when loaded, hashed fallback otherwise ----
static NEURAL: std::sync::OnceLock<crate::model::Neural> = std::sync::OnceLock::new();

pub fn install(n: crate::model::Neural) -> bool { NEURAL.set(n).is_ok() }
/// A neural model captures meaning without shared words; the hashed fallback does not,
/// so with the fallback semantic-only hits must also show lexical evidence (see search.rs).
pub fn neural() -> bool { NEURAL.get().is_some() }
pub fn dim() -> usize { NEURAL.get().map_or(HASH_DIM, |n| n.dim) }
pub fn model_name() -> String { NEURAL.get().map_or_else(|| HASH_NAME.to_string(), |n| n.name.clone()) }

/// Embed a document chunk.
pub fn embed(text: &str) -> Vec<i8> { embed_batch(&[text]).pop().unwrap_or_default() }
/// Embed a search query (models like bge/e5 use a different prefix for queries).
pub fn embed_query(q: &str) -> Vec<i8> {
    match NEURAL.get() {
        Some(n) => n.embed(&[q], true).ok().and_then(|mut v| v.pop()).unwrap_or_else(|| vec![0; n.dim]),
        None => quantize(&embed_f32(q)),
    }
}
pub fn embed_batch(texts: &[&str]) -> Vec<Vec<i8>> {
    if let Some(n) = NEURAL.get() {
        let mut out = Vec::with_capacity(texts.len());
        for part in texts.chunks(8) {
            match n.embed(part, false) {
                Ok(v) => out.extend(v),
                Err(e) => { tracing::warn!("embedding failed: {e}"); out.extend(part.iter().map(|_| vec![0i8; n.dim])); }
            }
        }
        return out;
    }
    texts.iter().map(|t| quantize(&embed_f32(t))).collect()
}

const STOP: &[&str] = &[
    "a", "an", "the", "and", "or", "but", "of", "to", "in", "on", "at", "for", "with", "by", "from", "is", "are", "was",
    "were", "be", "been", "it", "its", "this", "that", "these", "those", "as", "i", "you", "he", "she", "we", "they",
    "what", "which", "who", "whom", "how", "when", "where", "why", "do", "does", "did", "have", "has", "had", "my",
    "me", "your", "our", "their", "can", "could", "would", "should", "will", "about", "into", "than", "then", "so",
];

pub fn is_stop(w: &str) -> bool { STOP.contains(&w) }

fn stem(w: &str) -> String {
    let w = w.to_string();
    for suf in ["ingly", "edly", "ing", "ies", "ied", "ed", "es", "ly", "s"] {
        if w.len() > suf.len() + 3 && w.ends_with(suf) {
            let base = &w[..w.len() - suf.len()];
            return if suf.starts_with("ie") { format!("{base}y") } else { base.to_string() };
        }
    }
    w
}

pub fn tokens(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(|t| t.to_lowercase())
        .collect()
}

/// Query terms: lowercase, no stopwords.
pub fn query_terms(q: &str) -> Vec<String> {
    let t: Vec<String> = tokens(q).into_iter().filter(|w| !is_stop(w) && w.chars().count() > 1).collect();
    if t.is_empty() { tokens(q) } else { t }
}

fn fnv(s: &str, seed: u64) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325 ^ seed;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    // splitmix64 finalizer: FNV's low bits are weak, and we take h % DIM
    h = h.wrapping_add(0x9e3779b97f4a7c15);
    h = (h ^ (h >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94d049bb133111eb);
    h ^ (h >> 31)
}

pub fn embed_f32(text: &str) -> Vec<f32> {
    let mut acc: HashMap<usize, f32> = HashMap::new();
    let mut add = |feat: &str, seed: u64, w: f32| {
        let h = fnv(feat, seed);
        let idx = (h % HASH_DIM as u64) as usize;
        let sign = if (h >> 40) & 1 == 0 { 1.0 } else { -1.0 };
        *acc.entry(idx).or_insert(0.0) += sign * w;
    };
    let toks: Vec<String> = tokens(text).into_iter().filter(|t| !is_stop(t) && t.len() < 40).map(|t| stem(&t)).collect();
    for (i, t) in toks.iter().enumerate() {
        add(t, 1, 1.0);
        if i + 1 < toks.len() {
            add(&format!("{t} {}", toks[i + 1]), 2, 0.6);
        }
        if t.len() >= 4 {
            let cs: Vec<char> = t.chars().collect();
            if cs.len() >= 4 {
                for w in cs.windows(4) {
                    let g: String = w.iter().collect();
                    add(&g, 3, 0.25);
                }
            }
        }
    }
    let mut v = vec![0f32; HASH_DIM];
    for (i, x) in acc {
        v[i] = x.signum() * x.abs().sqrt(); // sublinear TF
    }
    let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if n > 0.0 { for x in v.iter_mut() { *x /= n; } }
    v
}

pub fn quantize(v: &[f32]) -> Vec<i8> {
    v.iter().map(|x| (x * 127.0).round().clamp(-127.0, 127.0) as i8).collect()
}

pub fn to_blob(v: &[i8]) -> Vec<u8> { v.iter().map(|x| *x as u8).collect() }
pub fn from_blob(b: &[u8]) -> Vec<i8> { b.iter().map(|x| *x as i8).collect() }

#[inline]
fn dot(a: &[i8], b: &[i8]) -> i32 {
    a.iter().zip(b.iter()).map(|(x, y)| (*x as i32) * (*y as i32)).sum()
}

/// Brute-force int8 cosine index kept in memory (256 B / chunk → ~256 MB per 1M chunks).
pub struct VecIndex {
    dim: usize,
    ids: Vec<i64>,
    files: Vec<i64>,
    data: Vec<i8>,
    pos: HashMap<i64, usize>,
}

impl Default for VecIndex {
    fn default() -> Self { VecIndex { dim: HASH_DIM, ids: vec![], files: vec![], data: vec![], pos: HashMap::new() } }
}

impl VecIndex {
    /// Drop everything and switch to a new vector dimension (embedding model changed).
    pub fn reset(&mut self, dim: usize) { *self = VecIndex { dim, ..Default::default() }; }
    pub fn len(&self) -> usize { self.ids.len() }
    pub fn add(&mut self, chunk_id: i64, file_id: i64, v: &[i8]) {
        if v.len() != self.dim { return; }
        if let Some(&p) = self.pos.get(&chunk_id) {
            self.data[p * self.dim..(p + 1) * self.dim].copy_from_slice(v);
            self.files[p] = file_id;
            return;
        }
        self.pos.insert(chunk_id, self.ids.len());
        self.ids.push(chunk_id);
        self.files.push(file_id);
        self.data.extend_from_slice(v);
    }
    pub fn remove(&mut self, chunk_id: i64) {
        let Some(p) = self.pos.remove(&chunk_id) else { return };
        let last = self.ids.len() - 1;
        if p != last {
            let (lid, lf) = (self.ids[last], self.files[last]);
            self.ids[p] = lid;
            self.files[p] = lf;
            self.pos.insert(lid, p);
            let (a, b) = self.data.split_at_mut(last * self.dim);
            a[p * self.dim..(p + 1) * self.dim].copy_from_slice(&b[..self.dim]);
        }
        self.ids.pop();
        self.files.pop();
        self.data.truncate(last * self.dim);
    }
    /// top-k by cosine similarity; returns (chunk_id, file_id, cosine)
    pub fn search(&self, q: &[i8], k: usize, allow: &dyn Fn(i64) -> bool) -> Vec<(i64, i64, f32)> {
        if q.len() != self.dim || self.ids.is_empty() { return vec![]; }
        let mut best: Vec<(i32, usize)> = Vec::with_capacity(k + 1);
        let mut floor = i32::MIN;
        for (i, row) in self.data.chunks_exact(self.dim).enumerate() {
            let s = dot(q, row);
            if s <= floor && best.len() >= k { continue; }
            if !allow(self.files[i]) { continue; }
            best.push((s, i));
            if best.len() > k * 2 {
                best.sort_unstable_by(|a, b| b.0.cmp(&a.0));
                best.truncate(k);
                floor = best.last().map(|x| x.0).unwrap_or(i32::MIN);
            }
        }
        best.sort_unstable_by(|a, b| b.0.cmp(&a.0));
        best.truncate(k);
        best.into_iter().map(|(s, i)| (self.ids[i], self.files[i], s as f32 / (127.0 * 127.0))).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn cos(a: &str, b: &str) -> f32 {
        let (x, y) = (embed_f32(a), embed_f32(b));
        x.iter().zip(y.iter()).map(|(p, q)| p * q).sum()
    }
    #[test]
    fn show() {
        let q = "What was the lowest roof quote?";
        for d in ["bulk file 224", "bulk file 1104", "Hartley 14,200 Summit 16,850 Ridgeline 18,400 Lowest Hartley", "Total for tear-off, underlayment and 25-year architectural shingles: $14,200. Quote valid through March 31.", "buy paint schedule gutter cleaning renew passport"] {
            println!("{:.3}  {d}", cos(q, d));
        }
        println!("self {:.3}", cos(q, q));
    }
}
