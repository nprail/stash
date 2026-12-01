use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct Config {
    pub server: ServerCfg,
    pub roots: Vec<RootCfg>,
    pub index: IndexCfg,
    pub ai: AiCfg,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct ServerCfg {
    pub listen: String,
    pub base_url: Option<String>,
    pub config_dir: PathBuf,
    pub trash_retention_days: u32,
    pub secure_cookies: bool,
    /// Reverse proxies (IP addresses or CIDR ranges, or the keyword `private`) whose X-Forwarded-For header is trusted.
    pub trusted_proxies: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct RootCfg {
    pub path: PathBuf,
    pub name: Option<String>,
    #[serde(default)]
    pub read_only: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct IndexCfg {
    pub semantic: bool,
    pub threads: usize,
    pub reconcile_interval: String,
    pub load_threshold: f64,
    pub extract_timeout_secs: u64,
    pub max_extract_mb: u64,
    pub watch: bool,
    /// Embedding model: "bge-small-en-v1.5" (default), "multilingual-e5-small", or "none" for the built-in hashed embedder.
    pub model: String,
    /// Fetch the model from huggingface.co on first start if it is not already in <config_dir>/models.
    pub download_model: bool,
    /// Read text from images and scanned PDFs with Tesseract (used only when `tesseract` is installed).
    pub ocr: bool,
    /// Tesseract language codes, e.g. "eng" or "eng+deu". Each needs its Tesseract language pack installed.
    pub ocr_languages: String,
    /// Scanned PDFs: read at most this many pages.
    pub ocr_max_pages: u32,
    /// Longest time one image or PDF may take to read, in seconds.
    pub ocr_timeout_secs: u64,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct AiCfg {
    pub provider: String,
    pub endpoint: Option<String>,
    pub model: Option<String>,
    pub local_only: bool,
    pub api_key: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        Config { server: Default::default(), roots: vec![], index: Default::default(), ai: Default::default() }
    }
}
impl Default for ServerCfg {
    fn default() -> Self {
        ServerCfg {
            listen: "0.0.0.0:8080".into(),
            base_url: None,
            config_dir: PathBuf::from("./stash-config"),
            trash_retention_days: 30,
            secure_cookies: false,
            trusted_proxies: vec![],
        }
    }
}
impl Default for IndexCfg {
    fn default() -> Self {
        IndexCfg {
            semantic: true,
            threads: 1,
            reconcile_interval: "6h".into(),
            load_threshold: 2.0,
            extract_timeout_secs: 30,
            max_extract_mb: 64,
            watch: true,
            model: "bge-small-en-v1.5".into(),
            download_model: true,
            ocr: true,
            ocr_languages: "eng".into(),
            ocr_max_pages: 20,
            ocr_timeout_secs: 120,
        }
    }
}
impl Default for AiCfg {
    fn default() -> Self {
        AiCfg { provider: "none".into(), endpoint: None, model: None, local_only: true, api_key: None }
    }
}

/// Parse durations like "90s", "30m", "6h", "2d".
pub fn parse_duration(s: &str) -> Option<std::time::Duration> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let (num, unit) = s.split_at(s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len()));
    let n: u64 = num.parse().ok()?;
    let mult = match unit.trim() {
        "" | "s" => 1,
        "m" => 60,
        "h" => 3600,
        "d" => 86400,
        _ => return None,
    };
    Some(std::time::Duration::from_secs(n * mult))
}
