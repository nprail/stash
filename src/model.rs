//! Neural embedding model: ONNX Runtime session + HuggingFace tokenizer, plus first-run download.
//!
//! Models live in `<config_dir>/models/<name>/{model.onnx,tokenizer.json}`. Drop the two files there
//! yourself for air-gapped installs; otherwise they are fetched once from huggingface.co (only the
//! model files are downloaded — no file content or metadata ever leaves the machine).

use anyhow::{anyhow, Context, Result};
use ort::session::Session;
use ort::value::Tensor;
use parking_lot::Mutex;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use tokenizers::{PaddingParams, Tokenizer, TruncationParams};

pub struct Spec {
    pub name: &'static str,
    pub repo: &'static str,
    pub onnx: &'static str,
    pub dim: usize,
    pub query_prefix: &'static str,
    pub doc_prefix: &'static str,
    /// CLS-token pooling (BERT/bge) instead of masked mean pooling (e5).
    pub cls: bool,
}

pub const SPECS: &[Spec] = &[
    Spec {
        name: "bge-small-en-v1.5",
        repo: "Xenova/bge-small-en-v1.5",
        onnx: "onnx/model_quantized.onnx",
        dim: 384,
        query_prefix: "Represent this sentence for searching relevant passages: ",
        doc_prefix: "",
        cls: true,
    },
    Spec {
        name: "multilingual-e5-small",
        repo: "Xenova/multilingual-e5-small",
        onnx: "onnx/model_quantized.onnx",
        dim: 384,
        query_prefix: "query: ",
        doc_prefix: "passage: ",
        cls: false,
    },
];

pub fn spec(name: &str) -> Option<&'static Spec> { SPECS.iter().find(|s| s.name == name) }

/// Config value meaning "no neural model, use the built-in hashed embedder".
pub fn is_builtin(name: &str) -> bool { matches!(name.trim().to_ascii_lowercase().as_str(), "" | "none" | "builtin" | "hash") }

pub fn model_dir(config_dir: &Path, name: &str) -> PathBuf { config_dir.join("models").join(name) }

pub fn files_present(dir: &Path) -> bool { dir.join("model.onnx").is_file() && dir.join("tokenizer.json").is_file() }

// ---- download progress (read by the index status endpoint) ----
pub static DL_DONE: AtomicU64 = AtomicU64::new(0);
pub static DL_TOTAL: AtomicU64 = AtomicU64::new(0);
pub static STATE: Mutex<String> = parking_lot::const_mutex(String::new());
pub fn state() -> String {
    let s = STATE.lock().clone();
    if s.is_empty() { "builtin".into() } else { s }
}
pub fn set_state(s: impl Into<String>) { *STATE.lock() = s.into(); }

pub struct Neural {
    pub name: String,
    pub dim: usize,
    q_prefix: &'static str,
    d_prefix: &'static str,
    cls: bool,
    has_tti: bool,
    tok: Tokenizer,
    session: Mutex<Session>,
    _env: ort::environment::Environment,
}

impl Neural {
    pub fn load(sp: &'static Spec, dir: &Path, threads: usize) -> Result<Neural> {
        let env = ort::init().build().map_err(|e| anyhow!("onnx runtime: {e}"))?;
        let mut builder = Session::builder(&env).map_err(|e| anyhow!("onnx session: {e}"))?;
        builder = builder.with_intra_threads(threads.max(1)).map_err(|e| anyhow!("onnx threads: {e}"))?;
        builder = builder.with_inter_threads(1).map_err(|e| anyhow!("onnx threads: {e}"))?;
        let session = builder.commit_from_file(dir.join("model.onnx")).map_err(|e| anyhow!("loading model.onnx: {e}"))?;
        let has_tti = session.inputs().iter().any(|i| i.name() == "token_type_ids");
        let mut tok = Tokenizer::from_file(dir.join("tokenizer.json")).map_err(|e| anyhow!("loading tokenizer: {e}"))?;
        tok.with_truncation(Some(TruncationParams { max_length: 384, ..Default::default() })).map_err(|e| anyhow!("{e}"))?;
        tok.with_padding(Some(PaddingParams::default()));
        let n = Neural {
            name: format!("{} (onnx int8)", sp.name),
            dim: sp.dim,
            q_prefix: sp.query_prefix,
            d_prefix: sp.doc_prefix,
            cls: sp.cls,
            has_tti,
            tok,
            session: Mutex::new(session),
            _env: env,
        };
        // smoke test: dimension must match what the spec promises
        let v = n.embed(&["hello world"], false)?;
        if v.first().map(|x| x.len()) != Some(sp.dim) { return Err(anyhow!("model produced unexpected dimension")); }
        Ok(n)
    }

    /// Returns one L2-normalised, int8-quantised vector per input.
    pub fn embed(&self, texts: &[&str], query: bool) -> Result<Vec<Vec<i8>>> {
        if texts.is_empty() { return Ok(vec![]); }
        let prefix = if query { self.q_prefix } else { self.d_prefix };
        let inputs: Vec<String> = texts.iter().map(|t| format!("{prefix}{t}")).collect();
        let enc = self.tok.encode_batch(inputs, true).map_err(|e| anyhow!("tokenize: {e}"))?;
        let b = enc.len();
        let n = enc.iter().map(|e| e.get_ids().len()).max().unwrap_or(0).max(1);
        let mut ids = vec![0i64; b * n];
        let mut mask = vec![0i64; b * n];
        for (i, e) in enc.iter().enumerate() {
            for (j, (id, m)) in e.get_ids().iter().zip(e.get_attention_mask()).enumerate() {
                ids[i * n + j] = *id as i64;
                mask[i * n + j] = *m as i64;
            }
        }
        let shape = [b, n];
        let mut feed = vec![
            ("input_ids", Tensor::from_array((shape, ids)).map_err(|e| anyhow!("{e}"))?.into_dyn()),
            ("attention_mask", Tensor::from_array((shape, mask.clone())).map_err(|e| anyhow!("{e}"))?.into_dyn()),
        ];
        if self.has_tti {
            feed.push(("token_type_ids", Tensor::from_array((shape, vec![0i64; b * n])).map_err(|e| anyhow!("{e}"))?.into_dyn()));
        }
        let mut sess = self.session.lock();
        let out = sess.run(feed).map_err(|e| anyhow!("inference: {e}"))?;
        let (shp, data) = out[0].try_extract_tensor::<f32>().map_err(|e| anyhow!("output: {e}"))?;
        let dim = *shp.last().ok_or_else(|| anyhow!("empty output"))? as usize;
        if dim != self.dim { return Err(anyhow!("output dim {dim} != {}", self.dim)); }
        let mut res = Vec::with_capacity(b);
        for i in 0..b {
            let mut v = vec![0f32; dim];
            if self.cls {
                v.copy_from_slice(&data[i * n * dim..i * n * dim + dim]);
            } else {
                let mut cnt = 0f32;
                for j in 0..n {
                    if mask[i * n + j] == 0 { continue; }
                    cnt += 1.0;
                    let row = &data[(i * n + j) * dim..(i * n + j + 1) * dim];
                    for (a, x) in v.iter_mut().zip(row) { *a += *x; }
                }
                if cnt > 0.0 { for a in v.iter_mut() { *a /= cnt; } }
            }
            let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
            if norm > 0.0 { for a in v.iter_mut() { *a /= norm; } }
            res.push(crate::embedder::quantize(&v));
        }
        Ok(res)
    }
}

/// Load the configured model if its files are on disk. Returns Ok(false) when it isn't available.
pub fn try_load(name: &str, config_dir: &Path, threads: usize) -> Result<bool> {
    if is_builtin(name) { set_state("builtin"); return Ok(false); }
    let sp = spec(name).ok_or_else(|| anyhow!("unknown embedding model “{name}” (known: {}, or “none”)", SPECS.iter().map(|s| s.name).collect::<Vec<_>>().join(", ")))?;
    let dir = model_dir(config_dir, sp.name);
    if !files_present(&dir) { return Ok(false); }
    set_state("loading");
    let n = Neural::load(sp, &dir, threads).with_context(|| format!("model {}", sp.name))?;
    crate::embedder::install(n);
    set_state("ready");
    Ok(true)
}

/// Download model.onnx + tokenizer.json into the model directory (atomic: temp file + rename).
pub async fn download(name: &str, config_dir: &Path) -> Result<()> {
    let sp = spec(name).ok_or_else(|| anyhow!("unknown model {name}"))?;
    let dir = model_dir(config_dir, sp.name);
    std::fs::create_dir_all(&dir)?;
    let client = reqwest::Client::builder().user_agent("stash-model-fetch").connect_timeout(std::time::Duration::from_secs(20)).build()?;
    set_state("downloading");
    DL_DONE.store(0, Ordering::Relaxed);
    DL_TOTAL.store(0, Ordering::Relaxed);
    for (remote, local) in [("tokenizer.json", "tokenizer.json"), (sp.onnx, "model.onnx")] {
        let dest = dir.join(local);
        if dest.is_file() { continue; }
        let url = format!("https://huggingface.co/{}/resolve/main/{}", sp.repo, remote);
        let resp = client.get(&url).send().await?.error_for_status().with_context(|| format!("GET {url}"))?;
        DL_TOTAL.fetch_add(resp.content_length().unwrap_or(0), Ordering::Relaxed);
        let tmp = dir.join(format!("{local}.part"));
        let mut f = tokio::fs::File::create(&tmp).await?;
        let mut stream = resp.bytes_stream();
        use futures_util::StreamExt;
        use tokio::io::AsyncWriteExt;
        while let Some(chunk) = stream.next().await {
            let chunk = chunk?;
            DL_DONE.fetch_add(chunk.len() as u64, Ordering::Relaxed);
            f.write_all(&chunk).await?;
        }
        f.flush().await?;
        drop(f);
        tokio::fs::rename(&tmp, &dest).await?;
    }
    Ok(())
}
