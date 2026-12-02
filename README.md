<div align="center">

# Stash

**Point it at a folder. Get a fast, familiar web app with AI search.**

Self-hosted. One binary. Your files stay plain files on disk.

[![CI](https://github.com/nprail/stash/actions/workflows/ci.yml/badge.svg)](https://github.com/nprail/stash/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/nprail/stash?sort=semver)](https://github.com/nprail/stash/releases)
[![Container](https://img.shields.io/badge/ghcr.io-nprail%2Fstash-2b6cb0?logo=docker&logoColor=white)](https://github.com/nprail/stash/pkgs/container/stash)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue)](LICENSE)
[![Docs](https://img.shields.io/badge/docs-noahprail.com%2Fstash-0a7ea4)](https://www.noahprail.com/stash/)

**[Documentation](https://www.noahprail.com/stash/)** · [Install](https://www.noahprail.com/stash/getting-started/install/) · [Synology guide](https://www.noahprail.com/stash/getting-started/synology/) · [REST API](https://www.noahprail.com/stash/integrations/rest-api/) · [MCP](https://www.noahprail.com/stash/integrations/mcp/)

<img src="docs/screenshots/search.png" alt="Searching for “cheapest contractor to fix the top of my house” finds the roofing quotes, with no matching words" width="860">

</div>

---

## Ask your files a question, not just for a filename

Type *"cheapest contractor to fix the top of my house"* and Stash finds the roofing quotes, even though almost none of those words appear in them. A small language model runs **on your own CPU**; nothing is uploaded anywhere.

|  |  |
|---|---|
| 🗂️ **Zero migration** | Serve an existing directory in place. Stop Stash and every file is still exactly where you left it. SQLite is only a rebuildable index. |
| 🔎 **Search that understands** | Filenames (typo-tolerant), full text with snippets, and **semantic search**, fused into one ranked list. Reads PDFs, Word, Excel, PowerPoint, Markdown and code, plus text in images and scanned PDFs (OCR). |
| 🤖 **Optional “Ask”** | Plug in Ollama, any OpenAI-compatible server, or Anthropic and get cited answers drawn only from files *you* can read. Not configured? The tab simply isn't there. |
| 🔒 **Private by default** | Embeddings run locally. `local_only` mode hard-blocks any call that leaves your network. Drop a `.stash-noai` file in a folder and it is never embedded or sent to a model. |
| 📦 **One file to deploy** | A single binary with the web app embedded. No database server, no Node, no Python. Linux (x86-64, ARM64) and macOS. |
| 🔌 **Built to be automated** | REST API with OpenAPI, signed webhooks, and an **MCP server**, so Claude and other agents can search and read your files, with read-only, per-folder scopes. |

<div align="center">
<img src="docs/screenshots/browse.png" alt="File browser" width="49%">
<img src="docs/screenshots/browse-dark.png" alt="Dark mode" width="49%">
</div>

## Quick start

**Docker Compose** (any Linux box, NAS or Raspberry Pi; the image is multi-arch, `amd64` and `arm64`):

```bash
curl -O https://raw.githubusercontent.com/nprail/stash/main/docker-compose.yml
# edit the data folder (the line with /srv/data) and the public URL, then:
docker compose up -d
```

Open <http://localhost:8080>. The first visit creates the admin account, and your folder appears as a drive. On first start Stash downloads a ~34 MB search model once (see [How search works](#how-search-works)) and builds its index in the background: browsing and filename search work immediately, and meaning-based search lights up as indexing finishes.

> **On a Synology NAS?** Follow the [Synology Container Manager guide](https://www.noahprail.com/stash/getting-started/synology/). It uses the same compose file and lists the few edits DSM needs (running as your DSM user, shared-folder paths), plus the reverse proxy setup.

**Several folders:** mount each under `/data/<Name>` and list them in `STASH_ROOT` separated by `:`. Each becomes a drive. Add `STASH_READ_ONLY: "true"` if Stash should never change your files.

**HTTPS.** Stash has no built-in TLS; put a reverse proxy in front (Caddy, nginx, Traefik, or your NAS's own) and set `STASH_BASE_URL` to the public `https://` address, `STASH_SECURE_COOKIES: "true"`, and `STASH_TRUSTED_PROXIES` to your proxy's address (or `private`) so the audit log and sign-in limits see real visitor addresses. Share links are built from `STASH_BASE_URL`.

**Updating.** `docker compose pull && docker compose up -d`. Users, shares and the search index live in the config volume and survive upgrades. Pin a release (`:0.2.0`) instead of `:latest` if you prefer manual upgrades.

**Backups.** Your files are yours to back up as you already do. Also back up the config volume: it holds users, shares, API tokens and webhooks (the search index inside can be rebuilt). `docker compose exec stash stash backup /config/backup.db` writes a consistent snapshot.

## Other ways to run it

**Docker, one command:**

```bash
docker run -d --name stash -p 8080:8080 \
  -v /mnt/nas/data:/data \
  -v stash-config:/config \
  ghcr.io/nprail/stash:latest
```

**Binary** (download from [Releases](https://github.com/nprail/stash/releases), or build it yourself below). Linux binaries need glibc 2.39+ (Ubuntu 24.04, Debian 13, Fedora 40 or newer); on older systems use the container image:

```bash
tar xzf stash-linux-amd64.tar.gz && cd stash-linux-amd64
./stash --root /mnt/nas/data --config-dir ~/.stash --listen 0.0.0.0:8080
```

Open <http://localhost:8080>; the first visit creates the admin account. Add `--read-only` to make Stash unable to change your files.

<details>
<summary><b>Build from source</b></summary>

```bash
cd web && npm ci && npm run build && cd ..   # the UI is embedded into the binary
cargo build --release
./target/release/stash --root /mnt/nas/data --config-dir ~/.stash
```

Needs Rust (stable), Node 22 and a C/C++ toolchain. `ffmpeg` (optional) enables video thumbnails; `tesseract-ocr` and `poppler-utils` (optional) enable OCR.
</details>

<details>
<summary><b>systemd, config file, environment variables</b></summary>

A unit file is in [`deploy/stash.service`](deploy/stash.service) and a fully commented config in [`stash.example.toml`](stash.example.toml). The common settings are also flags and environment variables: `STASH_ROOT` (several folders separated by `:`), `STASH_CONFIG_DIR`, `STASH_LISTEN`, `STASH_BASE_URL`, `STASH_SECURE_COOKIES`, `STASH_THREADS`, `STASH_SEMANTIC`, `STASH_MODEL`, `STASH_READ_ONLY`, `STASH_TRASH_RETENTION_DAYS` and `STASH_CONFIG`; the rest live in the config file. Put it behind a reverse proxy (Caddy, nginx, Traefik) for HTTPS. Keep the `/config` volume so the downloaded model and your users and shares persist.
</details>

## What you get

**Browse and manage.** List and grid views that stay smooth with 100k+ files in a folder, breadcrumbs, sort and filter, multi-select, drag-and-drop move, copy, rename, keyboard shortcuts (press `?`), and a trash with restore. Resumable chunked uploads with progress, folder upload, and streamed zip downloads of whole folders.

**Preview anything.** Images, video and audio (with seeking), PDFs, Markdown, syntax-highlighted code, and Office files via their extracted text. Thumbnails for images and, with ffmpeg, video posters.

**Edit and share.** A built-in rich text **editor** for Word (`.docx`), Markdown and plain text files, on the web and in the iOS app, with save-conflict protection. **Share with other people** on your server (can view or can edit) and see what's shared with you, or share by link: view-only or **upload-only dropboxes**, with optional password, expiry and download limit. Links for files or folders, view-only or **upload-only dropboxes**, with optional password, expiry and download limit. Revoke any time. Links are 131-bit random and rate-limited.

**Users and permissions.** Local accounts (argon2id) with optional TOTP 2FA and passkeys (as a second factor or the only one), refresh tokens for apps, `admin` and `user` roles, and per-folder grants of `none`, `read` or `write` that inherit down the tree. They work with files created outside Stash, because permissions are evaluated by path.

**Works on your phone.** Responsive layout, comfortable touch targets, installable as a PWA, light, dark or system theme. A native **[iOS app](apps/ios/README.md)** for iPhone and iPad (SwiftUI, build it with Xcode) browses, searches, opens PDFs, text, CSV, Markdown and media, uploads, shares, and signs in with passkeys.

<div align="center">
<img src="docs/screenshots/mobile.png" alt="Mobile layout" width="240">
<img src="docs/screenshots/admin.png" alt="Admin: index status and AI settings" width="580">
</div>

## How search works

```
 query ─┬─► filename index (FTS5 trigram, typo-tolerant) ─────────┐
        ├─► full-text index (FTS5 / BM25, snippets, page + line) ─┼─► reciprocal-rank fusion ─► results
        └─► embed the query ─► vector index (cosine) ─────────────┘
                 ▲
   bge-small-en-v1.5 via ONNX Runtime, on your CPU
```

- **Names and Content.** Name search is instant and always on. Content search is hybrid (keywords plus meaning) whenever semantic search is enabled.
- **A real embedding model.** `bge-small-en-v1.5` (int8, 384 dimensions) by default, or `multilingual-e5-small` for other languages (`[index] model`). It downloads once from huggingface.co into your config directory; only the model files are fetched, nothing about your data. For air-gapped installs, put `model.onnx` and `tokenizer.json` in `<config>/models/<name>/` and set `download_model = false`.
- **Polite on small hardware.** A resource governor limits indexing threads, pauses on high system load, resumes on its own, and only re-embeds chunks whose content changed.
- **Falls back gracefully.** No model yet, or `model = "none"`? A built-in lightweight embedder keeps keyword and fuzzy search working.

## Automate it

**MCP: give Claude (or any MCP client) your files.** Create a read-only token restricted to one folder in the admin page, then point your client at `/mcp`:

```json
{
  "mcpServers": {
    "stash": {
      "type": "http",
      "url": "https://files.example.com/mcp",
      "headers": { "Authorization": "Bearer stash_xxxxxxxx" }
    }
  }
}
```

Tools: `search_files`, `ask`, `list_directory`, `read_file`, `get_file_info`, `create_share_link`; files are also exposed as `stash://<path>` resources. Access uses scoped API tokens, so an agent can be limited to read-only and to specific folders.

**REST API.** Everything the UI does is in `/api/v1`, with a generated OpenAPI 3.1 spec at `/api/openapi.json` (interactive docs at `/api/docs`). Authenticate with a session cookie or `Authorization: Bearer <token>`, using revocable, scoped tokens.

**Webhooks.** `file.created`, `file.updated`, `file.moved`, `file.deleted`, `share.created`, `share.accessed` and `index.completed`, with path and glob filters, HMAC-SHA256 signatures, retries with backoff and a delivery log. They also fire for changes made *outside* Stash, so a script dropping files into the folder can trigger automations.

## Built carefully

- **Files are never locked in.** No proprietary format, chunking or dedupe. Rename, move or add files on disk and Stash notices: a watcher plus a scheduled reconcile detect moves by inode, so share links survive.
- **Untrusted files can't take the server down.** PDF and Office extraction runs in a sandboxed worker process with resource limits and a hard timeout; a malicious file can crash the worker, not Stash.
- **Hardened by default.** Canonical-path root jail on every operation, symlinks followed only inside roots, CSRF protection, strict security headers and CSP, user HTML and SVG served in a sandbox, login rate limiting, hashed tokens, and an audit log of logins, shares, token use and deletes.
- **Backups.** `stash backup out.db` snapshots users, grants, shares, tokens and webhooks with SQLite's online backup API; `stash restore` brings them back. Your files are already on disk.
- **Tested end to end.** A 350-check API suite (auth, ACLs, uploads, trash, move detection, search, shares, sharing between users, the document editor, tokens, MCP, webhooks, TOTP, passkeys, refresh tokens, Ask, path safety) runs on every push.

## Performance

On an Apple-silicon laptop with 111k files. The first three rows are measured against the running server and the fourth is a micro-benchmark of the search kernel:

| | |
|---|---|
| Initial scan of 111k files | ~5 s |
| Listing a 10,000-entry folder | ~6 ms |
| Filename search | ~6 ms |
| Brute-force vector search over 200k chunks | ~4 ms |
| Indexing with the neural model | ~40 files/s on one thread |

These are laptop numbers: Raspberry Pi 4 benchmarks haven't been run yet. The embedding model needs a few hundred MB of RAM while it works, so on a very small board you may prefer `semantic = false` or `model = "none"`.

## Honest limits

- OCR needs Tesseract installed (the container image has it); there is no search by what a photo shows.
- No built-in HTTPS. Use a reverse proxy.
- Vectors are searched by brute force in memory (about 0.4 GB per million chunks), not an ANN index.
- No WebDAV or S3 endpoint, no OIDC/SSO, no in-browser document editing.
- The default semantic model is English-first; switch to `multilingual-e5-small` for other languages.
- Linux and macOS only. Windows isn't supported. Linux binaries need a recent distro (glibc 2.39+); the container image works anywhere Docker does.

Full documentation is at **[www.noahprail.com/stash/](https://www.noahprail.com/stash/)**. Known limits and what is not built yet are on the [roadmap](https://www.noahprail.com/stash/help/roadmap/).

## Develop

```bash
cd web && npm ci && npm run dev          # UI with hot reload (proxies /api to a running server)
cargo run -- --root ./sample --config-dir ./stash-config
cargo test
tests/run_e2e.sh                         # disposable fixtures + server + the 350 API checks (needs python3, ffmpeg; python3-cryptography for the passkey checks)
npm ci && npm run docs:dev               # the documentation site, live at http://127.0.0.1:3000
```

The web client's types are generated from the server's OpenAPI document: `STASH_URL=http://127.0.0.1:8080 npm run gen:api` in `web/`.

**Releasing.** Push a tag like `v0.2.0`. GitHub Actions runs the tests, builds binaries for Linux (x86-64, ARM64) and macOS (Apple silicon, Intel), publishes a multi-arch image to `ghcr.io/<owner>/stash`, and attaches the binaries and checksums to the GitHub release.

## License

[MIT](LICENSE). Use it, change it, ship it.
