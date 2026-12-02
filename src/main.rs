#![recursion_limit = "512"]
mod admin;
mod api;
mod app;
mod ask;
mod auth;
mod config;
mod db;
mod docs;
mod editor;
mod embedder;
mod extract;
mod fs_api;
mod hooks;
mod indexer;
mod mcp;
mod passkeys;
mod usershares;
mod model;
mod scan;
mod search;
mod shares;
mod zipstream;

use anyhow::{anyhow, Context, Result};
use app::*;
use clap::{Parser, Subcommand};
use config::Config;
use parking_lot::{Mutex, RwLock};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Parser)]
#[command(name = "stash", version, about = "Self-hosted Drive for NAS & Pi: point it at a directory.")]
struct Cli {
    /// Path to stash.toml
    #[arg(long, env = "STASH_CONFIG", global = true)]
    config: Option<PathBuf>,
    /// Directory to serve (repeatable; separate with ':' in the env var)
    #[arg(long, env = "STASH_ROOT", value_delimiter = ':', global = true)]
    root: Vec<PathBuf>,
    /// Serve --root directories read-only
    #[arg(long, env = "STASH_READ_ONLY", global = true)]
    read_only: bool,
    /// Public URL people use to reach Stash (used in share links), e.g. https://files.example.com
    #[arg(long, env = "STASH_BASE_URL", global = true)]
    base_url: Option<String>,
    /// Reverse proxies whose X-Forwarded-For is trusted: IPs, CIDR ranges or `private` (comma-separated)
    #[arg(long, env = "STASH_TRUSTED_PROXIES", value_delimiter = ',', global = true)]
    trusted_proxies: Vec<String>,
    /// Mark session cookies Secure (set when you serve over HTTPS, e.g. behind a reverse proxy)
    #[arg(long, env = "STASH_SECURE_COOKIES", global = true, value_parser = clap::builder::BoolishValueParser::new())]
    secure_cookies: Option<bool>,
    /// Indexing threads
    #[arg(long, env = "STASH_THREADS", global = true)]
    threads: Option<usize>,
    /// Semantic search on/off
    #[arg(long, env = "STASH_SEMANTIC", global = true, value_parser = clap::builder::BoolishValueParser::new())]
    semantic: Option<bool>,
    /// Embedding model: bge-small-en-v1.5, multilingual-e5-small, or none
    #[arg(long, env = "STASH_MODEL", global = true)]
    model: Option<String>,
    /// Days to keep deleted files in the trash
    #[arg(long, env = "STASH_TRASH_RETENTION_DAYS", global = true)]
    trash_retention_days: Option<u32>,
    /// Listen address, e.g. 0.0.0.0:8080
    #[arg(long, env = "STASH_LISTEN", global = true)]
    listen: Option<String>,
    /// Where the database, thumbnails and upload scratch live
    #[arg(long, env = "STASH_CONFIG_DIR", global = true)]
    config_dir: Option<PathBuf>,
    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Run the server (default)
    Serve,
    /// Snapshot users, grants, shares, tokens, webhooks and settings (SQLite online backup)
    Backup { out: PathBuf },
    /// Restore a backup made by `stash backup` into the current config dir
    Restore { file: PathBuf },
    /// Manage users from the command line
    #[command(subcommand)]
    User(UserCmd),
    #[command(hide = true)]
    ExtractWorker { path: String, ext: String },
}

#[derive(Subcommand)]
enum UserCmd {
    Add { name: String, #[arg(long)] password: Option<String>, #[arg(long, default_value = "user")] role: String },
    Passwd { name: String, #[arg(long)] password: Option<String> },
    /// Turn off two-factor authentication for a user who lost their authenticator
    #[command(name = "reset-2fa")]
    Reset2fa { name: String },
    List,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    if let Some(Cmd::ExtractWorker { path, ext }) = &cli.cmd {
        std::process::exit(extract::worker_main(path, ext));
    }
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "stash=info,warn".into()))
        .with_writer(std::io::stderr)
        .init();
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
    rt.block_on(run(cli))
}

fn load_config(cli: &Cli) -> Result<Config> {
    let mut cfg: Config = match &cli.config {
        Some(p) => toml::from_str(&std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))?)?,
        None => match std::fs::read_to_string("stash.toml") { Ok(s) => toml::from_str(&s)?, Err(_) => Config::default() },
    };
    if !cli.root.is_empty() {
        cfg.roots = cli.root.iter().map(|p| config::RootCfg { path: p.clone(), name: None, read_only: cli.read_only }).collect();
    }
    if let Some(l) = &cli.listen { cfg.server.listen = l.clone(); }
    if let Some(d) = &cli.config_dir { cfg.server.config_dir = d.clone(); }
    if let Some(u) = &cli.base_url { cfg.server.base_url = Some(u.trim_end_matches('/').to_string()); }
    if let Some(b) = cli.secure_cookies { cfg.server.secure_cookies = b; }
    if !cli.trusted_proxies.is_empty() { cfg.server.trusted_proxies = cli.trusted_proxies.clone(); }
    app::set_trusted_proxies(app::parse_trusted_proxies(&cfg.server.trusted_proxies).map_err(|e| anyhow!("trusted_proxies: {e}"))?);
    if let Some(n) = cli.threads { cfg.index.threads = n.max(1); }
    if let Some(b) = cli.semantic { cfg.index.semantic = b; }
    if let Some(m) = &cli.model { cfg.index.model = m.clone(); }
    if let Some(d) = cli.trash_retention_days { cfg.server.trash_retention_days = d; }
    Ok(cfg)
}

fn open_state(cfg: Config, need_roots: bool) -> Result<(App, tokio::sync::mpsc::UnboundedReceiver<Event>)> {
    std::fs::create_dir_all(&cfg.server.config_dir)?;
    let config_dir = std::fs::canonicalize(&cfg.server.config_dir)?;
    let db = db::Db::open(&config_dir.join("stash.db"))?;
    if need_roots {
        match extract::init_ocr(&cfg.index) {
            Some(o) => tracing::info!("OCR on (languages: {}{})", o.langs, if o.pdf { "" } else { "; scanned PDFs need pdftoppm, which is not installed" }),
            None if cfg.index.ocr => tracing::info!("OCR off: tesseract is not installed"),
            None => {}
        }
    }
    if need_roots && cfg.index.semantic {
        match model::try_load(&cfg.index.model, &config_dir, cfg.index.threads) {
            Ok(true) => tracing::info!("embedding model: {}", embedder::model_name()),
            Ok(false) => {}
            Err(e) => { tracing::warn!("neural embedder unavailable ({e:#}); using the built-in hashed embedder"); model::set_state("error"); }
        }
    }
    // roots
    let mut infos: Vec<RootInfo> = vec![];
    if need_roots {
        if cfg.roots.is_empty() { return Err(anyhow!("no roots configured: pass --root /path/to/dir or add [[roots]] to stash.toml")); }
        let mut names = std::collections::HashSet::new();
        for r in &cfg.roots {
            let path = std::fs::canonicalize(&r.path).with_context(|| format!("root {} does not exist", r.path.display()))?;
            if !path.is_dir() { return Err(anyhow!("root {} is not a directory", path.display())); }
            if path.starts_with(&config_dir) || config_dir.starts_with(&path) {
                tracing::warn!("config dir {} overlaps root {}; use a separate --config-dir to keep Stash's files out of your data", config_dir.display(), path.display());
            }
            let base = r.name.clone().unwrap_or_else(|| path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Drive".into()));
            let mut name = base.replace('/', "-");
            let mut i = 2;
            while !names.insert(name.clone()) { name = format!("{base} {i}"); i += 1; }
            let (p2, n2, ro) = (path.to_string_lossy().to_string(), name.clone(), r.read_only);
            let id = db.write(|c| -> rusqlite::Result<i64> {
                c.execute("INSERT INTO roots(path,name,read_only) VALUES(?,?,?) ON CONFLICT(path) DO UPDATE SET name=excluded.name, read_only=excluded.read_only", rusqlite::params![p2, n2, ro as i64])?;
                c.query_row("SELECT id FROM roots WHERE path=?", [p2], |r| r.get(0))
            })?;
            infos.push(RootInfo { id, name, path, read_only: r.read_only });
        }
        // drop roots that are no longer configured (index is rebuildable)
        let keep: Vec<i64> = infos.iter().map(|r| r.id).collect();
        db.write(|c| -> rusqlite::Result<()> {
            let ids: Vec<i64> = c.prepare("SELECT id FROM roots")?.query_map([], |r| r.get(0))?.flatten().collect();
            for id in ids { if !keep.contains(&id) { c.execute("DELETE FROM roots WHERE id=?", [id])?; } }
            Ok(())
        })?;
    } else {
        let rows: Vec<RootInfo> = db.read(|c| -> rusqlite::Result<Vec<RootInfo>> {
            let mut st = c.prepare("SELECT id,path,name,read_only FROM roots")?;
            let v = st.query_map([], |r| Ok(RootInfo { id: r.get(0)?, path: PathBuf::from(r.get::<_, String>(1)?), name: r.get(2)?, read_only: r.get::<_, i64>(3)? != 0 }))?;
            Ok(v.flatten().collect())
        })?;
        infos = rows;
    }
    // secret
    let secret_hex: String = db.write(|c| -> rusqlite::Result<String> {
        if let Ok(s) = c.query_row("SELECT value FROM meta WHERE key='secret'", [], |r| r.get::<_, String>(0)) { return Ok(s); }
        let s = rand_token(32);
        c.execute("INSERT INTO meta(key,value) VALUES('secret',?)", [&s])?;
        Ok(s)
    })?;
    let settings = admin::load_settings(&cfg, &db);
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let app: App = Arc::new(Inner {
        cfg, db, roots: RwLock::new(infos), settings: RwLock::new(settings), ev_tx: tx, idx: Default::default(),
        vec: RwLock::new(Default::default()), limiter: Mutex::new(Default::default()), secret: secret_hex.into_bytes(), config_dir,
        http: reqwest::Client::builder().user_agent("Stash").build()?, started: std::time::Instant::now(), scan_lock: Mutex::new(()),
    });
    Ok((app, rx))
}

async fn run(cli: Cli) -> Result<()> {
    let cfg = load_config(&cli)?;
    match cli.cmd {
        None | Some(Cmd::Serve) => serve(cfg).await,
        Some(Cmd::Backup { out }) => backup(cfg, out),
        Some(Cmd::Restore { file }) => restore(cfg, file),
        Some(Cmd::User(u)) => user_cmd(cfg, u),
        Some(Cmd::ExtractWorker { .. }) => unreachable!(),
    }
}

async fn serve(cfg: Config) -> Result<()> {
    let listen: SocketAddr = cfg.server.listen.parse().with_context(|| format!("invalid listen address {}", cfg.server.listen))?;
    let (app, rx) = open_state(cfg, true)?;
    for r in app.roots.read().iter() { tracing::info!("drive “{}” → {}{}", r.name, r.path.display(), if r.read_only { " (read-only)" } else { "" }); }
    hooks::spawn(app.clone(), rx);
    // vectors → memory, in the background so startup stays instant
    indexer::ensure_model(&app)?;
    indexer::ensure_ocr(&app)?;
    { let a = app.clone(); std::thread::spawn(move || match indexer::load_vectors(&a) { Ok(n) => tracing::info!("loaded {n} vectors"), Err(e) => tracing::warn!("vector load failed: {e}") }); }
    indexer::spawn_workers(app.clone());
    // first run: fetch the neural model in the background, then swap it in and re-embed
    if app.cfg.index.semantic && app.cfg.index.download_model && !embedder::neural() && model::spec(&app.cfg.index.model).is_some()
        && !model::files_present(&model::model_dir(&app.config_dir, &app.cfg.index.model)) {
        let a = app.clone();
        tokio::spawn(async move {
            let name = a.cfg.index.model.clone();
            tracing::info!("downloading embedding model {name} …");
            let r = async {
                model::download(&name, &a.config_dir).await?;
                let (cd, th) = (a.config_dir.clone(), a.cfg.index.threads);
                let nm = name.clone();
                tokio::task::spawn_blocking(move || model::try_load(&nm, &cd, th)).await??;
                anyhow::Ok(())
            }.await;
            match r {
                Ok(()) if embedder::neural() => {
                    tracing::info!("embedding model ready: {} — re-embedding in the background", embedder::model_name());
                    let a2 = a.clone();
                    let _ = tokio::task::spawn_blocking(move || { indexer::ensure_model(&a2)?; indexer::load_vectors(&a2) }).await;
                }
                Ok(()) => {}
                Err(e) => { tracing::warn!("model download failed ({e:#}); keeping the built-in hashed embedder"); model::set_state("error"); }
            }
        });
    }
    // initial + periodic reconcile
    {
        let a = app.clone();
        let every = config::parse_duration(&a.cfg.index.reconcile_interval).unwrap_or(std::time::Duration::from_secs(6 * 3600));
        std::thread::Builder::new().name("reconcile".into()).spawn(move || {
            scan::reconcile_all(&a);
            if a.cfg.index.watch { scan::start_watcher(a.clone()); }
            loop {
                std::thread::sleep(every);
                scan::reconcile_all(&a);
            }
        })?;
    }
    // housekeeping
    {
        let a = app.clone();
        std::thread::spawn(move || loop {
            fs_api::purge_expired_trash(&a);
            fs_api::cleanup_stale_uploads(&a);
            std::thread::sleep(std::time::Duration::from_secs(3600));
        });
    }
    let router = api::router(app.clone());
    let listener = tokio::net::TcpListener::bind(listen).await.with_context(|| format!("cannot bind {listen}"))?;
    tracing::info!("Stash listening on http://{listen}");
    axum::serve(listener, router.into_make_service_with_connect_info::<SocketAddr>())
        .with_graceful_shutdown(async { let _ = tokio::signal::ctrl_c().await; tracing::info!("shutting down"); })
        .await?;
    Ok(())
}

fn backup(cfg: Config, out: PathBuf) -> Result<()> {
    let src = std::fs::canonicalize(&cfg.server.config_dir)?.join("stash.db");
    let tmp = out.with_extension("tmp");
    let _ = std::fs::remove_file(&tmp);
    {
        let s = rusqlite::Connection::open_with_flags(&src, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let mut d = rusqlite::Connection::open(&tmp)?;
        let b = rusqlite::backup::Backup::new(&s, &mut d)?;
        b.run_to_completion(256, std::time::Duration::from_millis(5), None)?;
    }
    let c = rusqlite::Connection::open(&tmp)?;
    c.execute_batch("PRAGMA foreign_keys=OFF;")?;
    for t in ["files", "chunks", "embeddings", "jobs", "deliveries", "sessions", "uploads", "roots"] {
        c.execute_batch(&format!("DROP TABLE IF EXISTS {t};"))?;
    }
    c.execute_batch("DROP TABLE IF EXISTS names_fts; DROP TABLE IF EXISTS chunks_fts; VACUUM;")?;
    drop(c);
    std::fs::rename(&tmp, &out)?;
    println!("backup written to {} ({} bytes): {}", out.display(), std::fs::metadata(&out)?.len(), db::DURABLE_TABLES.join(", "));
    Ok(())
}

fn restore(cfg: Config, file: PathBuf) -> Result<()> {
    std::fs::create_dir_all(&cfg.server.config_dir)?;
    let dir = std::fs::canonicalize(&cfg.server.config_dir)?;
    let db = db::Db::open(&dir.join("stash.db"))?;
    let f = std::fs::canonicalize(&file)?;
    db.write(|c| -> rusqlite::Result<()> {
        c.execute("ATTACH DATABASE ? AS bk", [f.to_string_lossy().to_string()])?;
        for t in db::DURABLE_TABLES {
            let cols: Vec<String> = c.prepare(&format!("PRAGMA bk.table_info({t})"))?.query_map([], |r| r.get::<_, String>(1))?.flatten().collect();
            if cols.is_empty() { continue; }
            let cl = cols.join(",");
            c.execute_batch(&format!("INSERT OR REPLACE INTO main.{t}({cl}) SELECT {cl} FROM bk.{t};"))?;
        }
        c.execute_batch("DETACH DATABASE bk;")?;
        Ok(())
    })?;
    println!("restored {} into {} — start the server to rebuild the index", file.display(), dir.display());
    Ok(())
}

fn user_cmd(cfg: Config, u: UserCmd) -> Result<()> {
    std::fs::create_dir_all(&cfg.server.config_dir)?;
    let db = db::Db::open(&std::fs::canonicalize(&cfg.server.config_dir)?.join("stash.db"))?;
    let gen = || rand_token(9);
    match u {
        UserCmd::Add { name, password, role } => {
            let pw = password.unwrap_or_else(gen);
            if pw.chars().count() < 8 { return Err(anyhow!("password must be at least 8 characters")); }
            let hash = auth::hash_password(&pw).map_err(|e| anyhow!(e.2))?;
            let role = if role == "admin" { "admin" } else { "user" };
            db.write(|c| -> rusqlite::Result<()> { c.execute("INSERT INTO users(name,pw_hash,role,created_at) VALUES(?,?,?,?)", rusqlite::params![name, hash, role, db::now()])?; Ok(()) }).map_err(|e| anyhow!("could not create user (name taken?): {e}"))?;
            println!("created {role} “{name}” with password: {pw}");
        }
        UserCmd::Passwd { name, password } => {
            let pw = password.unwrap_or_else(gen);
            let hash = auth::hash_password(&pw).map_err(|e| anyhow!(e.2))?;
            let n = db.write(|c| -> rusqlite::Result<usize> { c.execute("UPDATE users SET pw_hash=? WHERE name=?", rusqlite::params![hash, name]) })?;
            if n == 0 { return Err(anyhow!("no such user")); }
            println!("password for “{name}” is now: {pw}");
        }
        UserCmd::Reset2fa { name } => {
            let n = db.write(|c| -> rusqlite::Result<usize> {
                let n = c.execute("UPDATE users SET totp_enabled=0, totp_secret=NULL WHERE name=?", [&name])?;
                c.execute("DELETE FROM passkeys WHERE user_id=(SELECT id FROM users WHERE name=?)", [&name])?;
                c.execute("DELETE FROM sessions WHERE user_id=(SELECT id FROM users WHERE name=?)", [&name])?;
                c.execute("DELETE FROM refresh_tokens WHERE user_id=(SELECT id FROM users WHERE name=?)", [&name])?;
                c.execute("DELETE FROM access_tokens WHERE user_id=(SELECT id FROM users WHERE name=?)", [&name])?;
                Ok(n)
            })?;
            if n == 0 { return Err(anyhow!("no such user")); }
            println!("two-factor authentication and passkeys are now off for “{name}” (their sessions were signed out)");
        }
        UserCmd::List => {
            let rows: Vec<(String, String)> = db.read(|c| -> rusqlite::Result<Vec<(String, String)>> { c.prepare("SELECT name,role FROM users ORDER BY id")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect() })?;
            for (n, r) in rows { println!("{n}\t{r}"); }
        }
    }
    Ok(())
}

use app::rand_token;
