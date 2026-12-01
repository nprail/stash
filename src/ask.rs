//! Tier-3 "Ask": retrieval-augmented answers with citations over a pluggable LLM provider
//! (ollama | openai_compat | anthropic). ACLs are enforced at retrieval time.

use crate::app::*;
use crate::search::{self, Filters};
use axum::extract::State;
use axum::response::sse::{Event as Sse, KeepAlive, Sse as SseResp};
use axum::Json;
use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::{json, Value};
use std::convert::Infallible;
use tokio::sync::mpsc;

pub fn is_local_host(host: &str) -> bool {
    let h = host.trim_matches(|c| c == '[' || c == ']').to_lowercase();
    if h == "localhost" || h == "::1" || h.ends_with(".local") || h.ends_with(".lan") || h.ends_with(".internal") || h.ends_with(".home.arpa") { return true; }
    if let Ok(ip) = h.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v) => v.is_loopback() || v.is_private() || v.is_link_local(),
            std::net::IpAddr::V6(v) => v.is_loopback() || (v.segments()[0] & 0xfe00) == 0xfc00,
        };
    }
    !h.contains('.') // bare hostnames (docker service names, mDNS-less LAN names)
}

fn endpoint_host(ep: &str) -> String {
    let rest = ep.split("://").nth(1).unwrap_or(ep);
    let auth = rest.split('/').next().unwrap_or("");
    let auth = auth.rsplit('@').next().unwrap_or(auth);
    if let Some(stripped) = auth.strip_prefix('[') { return stripped.split(']').next().unwrap_or("").to_string(); }
    auth.split(':').next().unwrap_or("").to_string()
}

pub struct Provider { pub kind: String, pub endpoint: String, pub model: String, pub api_key: Option<String>, pub leaves_network: bool }

pub fn provider(app: &App) -> Option<Provider> {
    let s = app.settings.read().clone();
    let kind = s.provider.as_str();
    let (endpoint, default_model) = match kind {
        "ollama" => (s.endpoint.clone().unwrap_or_else(|| "http://localhost:11434".into()), "llama3.2"),
        "openai_compat" => (s.endpoint.clone()?, "gpt-4o-mini"),
        "anthropic" => (s.endpoint.clone().unwrap_or_else(|| "https://api.anthropic.com".into()), "claude-haiku-5-5"),
        _ => return None,
    };
    let leaves = kind == "anthropic" && !is_local_host(&endpoint_host(&endpoint)) || !is_local_host(&endpoint_host(&endpoint));
    Some(Provider { kind: kind.to_string(), endpoint: endpoint.trim_end_matches('/').to_string(), model: s.model.clone().filter(|m| !m.is_empty()).unwrap_or_else(|| default_model.to_string()), api_key: s.api_key.clone().filter(|k| !k.is_empty()), leaves_network: leaves })
}

/// Public view for the UI (never includes secrets).
pub fn public_status(app: &App) -> Value {
    let local_only = app.settings.read().local_only;
    match provider(app) {
        None => json!({"enabled": false, "provider": "none", "local_only": local_only}),
        Some(p) => {
            let blocked = local_only && p.leaves_network;
            json!({"enabled": !blocked, "blocked": blocked, "provider": p.kind, "model": p.model, "local_only": local_only, "leaves_network": p.leaves_network,
                   "endpoint_host": endpoint_host(&p.endpoint)})
        }
    }
}

fn check_allowed(app: &App) -> R<Provider> {
    let p = provider(app).ok_or_else(|| ApiError::bad("no AI provider is configured"))?;
    if app.settings.read().local_only && p.leaves_network {
        return Err(ApiError::forbidden("local-only mode is on: this provider would send content outside your network"));
    }
    Ok(p)
}

pub enum Item { Delta(String), Done, Err(String) }

const SYSTEM: &str = "You answer questions about the user's own files. Use ONLY the numbered sources provided. \
Cite every claim with its source number in square brackets like [1] or [2][3]. \
If the sources do not contain the answer, say you couldn't find it in the files. Be concise and specific.";

async fn stream_llm(app: App, prov: Provider, user_prompt: String, tx: mpsc::Sender<Item>) {
    let client = &app.http;
    let req = match prov.kind.as_str() {
        "ollama" => client.post(format!("{}/api/chat", prov.endpoint)).json(&json!({"model": prov.model, "stream": true, "messages": [{"role": "system", "content": SYSTEM}, {"role": "user", "content": user_prompt}]})),
        "openai_compat" => {
            let base = if prov.endpoint.ends_with("/v1") { prov.endpoint.clone() } else { format!("{}/v1", prov.endpoint) };
            let mut r = client.post(format!("{base}/chat/completions")).json(&json!({"model": prov.model, "stream": true, "messages": [{"role": "system", "content": SYSTEM}, {"role": "user", "content": user_prompt}]}));
            if let Some(k) = &prov.api_key { r = r.bearer_auth(k); }
            r
        }
        _ => {
            let mut r = client.post(format!("{}/v1/messages", prov.endpoint)).header("anthropic-version", "2023-06-01")
                .json(&json!({"model": prov.model, "max_tokens": 1024, "stream": true, "system": SYSTEM, "messages": [{"role": "user", "content": user_prompt}]}));
            if let Some(k) = &prov.api_key { r = r.header("x-api-key", k); }
            r
        }
    };
    let resp = match req.timeout(std::time::Duration::from_secs(180)).send().await {
        Ok(r) => r,
        Err(e) => { let _ = tx.send(Item::Err(format!("could not reach the model: {e}"))).await; return; }
    };
    if !resp.status().is_success() {
        let st = resp.status();
        let body = resp.text().await.unwrap_or_default();
        let _ = tx.send(Item::Err(format!("model returned {st}: {}", body.chars().take(200).collect::<String>()))).await;
        return;
    }
    let mut stream = resp.bytes_stream();
    let mut buf = String::new();
    while let Some(chunk) = stream.next().await {
        let Ok(chunk) = chunk else { let _ = tx.send(Item::Err("stream interrupted".into())).await; return };
        buf.push_str(&String::from_utf8_lossy(&chunk));
        while let Some(nl) = buf.find('\n') {
            let line: String = buf.drain(..=nl).collect();
            let line = line.trim();
            if line.is_empty() { continue; }
            let delta: Option<String> = match prov.kind.as_str() {
                "ollama" => serde_json::from_str::<Value>(line).ok().and_then(|v| v["message"]["content"].as_str().map(|s| s.to_string())),
                _ => {
                    let Some(data) = line.strip_prefix("data:") else { continue };
                    let data = data.trim();
                    if data == "[DONE]" { let _ = tx.send(Item::Done).await; return; }
                    serde_json::from_str::<Value>(data).ok().and_then(|v| {
                        if prov.kind == "anthropic" { v["delta"]["text"].as_str().map(|s| s.to_string()) }
                        else { v["choices"][0]["delta"]["content"].as_str().map(|s| s.to_string()) }
                    })
                }
            };
            if let Some(d) = delta.filter(|d| !d.is_empty()) { if tx.send(Item::Delta(d)).await.is_err() { return; } }
        }
    }
    let _ = tx.send(Item::Done).await;
}

pub struct Retrieved { pub sources: Vec<Value>, pub prompt: String }

pub async fn retrieve(app: &App, p: &Principal, q: &str, scope: Option<String>) -> R<Retrieved> {
    let (a2, p2, q2) = (app.clone(), p.clone(), q.to_string());
    let hits = app.rd(move |c| {
        let f = Filters { folder: scope, exclude_noai: true, ..Default::default() };
        Ok(search::content(&a2, c, &p2, &q2, &f, 6, true)?.hits)
    }).await?;
    let mut sources = vec![];
    let mut ctx = String::new();
    for (i, h) in hits.iter().enumerate() {
        let n = i + 1;
        let text = h.text.clone().unwrap_or_default();
        ctx.push_str(&format!("[{n}] {} {}\n{}\n\n", h.entry.name, h.loc.as_deref().map(|l| format!("({l})")).unwrap_or_default(), text));
        sources.push(json!({"n": n, "name": h.entry.name, "path": h.entry.path, "loc": h.loc, "snippet": h.snippet, "ext": h.entry.ext}));
    }
    Ok(Retrieved { sources, prompt: format!("Sources:\n{ctx}\nQuestion: {q}\n\nAnswer with citations.") })
}

#[derive(Deserialize)]
pub struct AskBody { pub q: String, pub scope: Option<String> }

pub async fn ask(State(app): State<App>, Auth(p): Auth, Json(b): Json<AskBody>) -> R<SseResp<impl futures_util::Stream<Item = Result<Sse, Infallible>>>> {
    if b.q.trim().is_empty() { return Err(ApiError::bad("question required")); }
    let prov = check_allowed(&app)?;
    let r = retrieve(&app, &p, &b.q, b.scope.clone()).await?;
    app.audit(&p.name, "ask", &b.q.chars().take(80).collect::<String>(), &p.ip, &format!("{} sources, provider={}", r.sources.len(), prov.kind));
    let (tx, mut rx) = mpsc::channel::<Item>(32);
    let leaves = prov.leaves_network;
    let model = prov.model.clone();
    let has_sources = !r.sources.is_empty();
    let prompt = r.prompt.clone();
    if has_sources { tokio::spawn(stream_llm(app.clone(), prov, prompt, tx)); } else { drop(tx); }
    let sources = r.sources;
    let stream = async_stream::stream! {
        yield Ok(Sse::default().event("sources").data(json!({"sources": sources, "model": model, "leaves_network": leaves}).to_string()));
        if !has_sources {
            yield Ok(Sse::default().event("delta").data(json!({"text": "I couldn't find anything relevant to that in the files you have access to."}).to_string()));
            yield Ok(Sse::default().event("done").data("{}"));
            return;
        }
        while let Some(it) = rx.recv().await {
            match it {
                Item::Delta(t) => yield Ok(Sse::default().event("delta").data(json!({"text": t}).to_string())),
                Item::Done => { yield Ok(Sse::default().event("done").data("{}")); return; }
                Item::Err(e) => { yield Ok(Sse::default().event("error").data(json!({"message": e}).to_string())); return; }
            }
        }
        yield Ok(Sse::default().event("done").data("{}"));
    };
    Ok(SseResp::new(stream).keep_alive(KeepAlive::default()))
}

/// Non-streaming variant (used by the MCP `ask` tool).
pub async fn ask_collect(app: &App, p: &Principal, q: &str, scope: Option<String>) -> R<(String, Vec<Value>)> {
    let prov = check_allowed(app)?;
    let r = retrieve(app, p, q, scope).await?;
    if r.sources.is_empty() { return Ok(("No relevant files found.".into(), vec![])); }
    let (tx, mut rx) = mpsc::channel::<Item>(32);
    tokio::spawn(stream_llm(app.clone(), prov, r.prompt.clone(), tx));
    let mut out = String::new();
    while let Some(it) = rx.recv().await {
        match it { Item::Delta(t) => out.push_str(&t), Item::Done => break, Item::Err(e) => return Err(ApiError::internal(e)) }
    }
    Ok((out, r.sources))
}
