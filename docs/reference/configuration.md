---
title: "Configuration"
description: "Every setting, as environment variables, command-line flags and the stash.toml config file."
---

# Configuration

Stash needs almost no configuration: point it at a folder and go. When you do want to change something, there are three places to do it, applied in this order (later wins):

1. the **config file**, `stash.toml`,
2. **environment variables** (the usual choice in Docker),
3. **command-line flags**.

A few settings can also be changed live in **Admin → Index and AI**; see [Settings saved in the admin page](#settings-saved-in-the-admin-page).

## Environment variables and flags

| Environment variable | Flag | Default | Meaning |
|---|---|---|---|
| `STASH_ROOT` | `--root` | none (required) | Folder(s) to serve. Several folders are separated by `:` and each becomes a drive named after its folder. |
| `STASH_CONFIG_DIR` | `--config-dir` | `./stash-config` | Where Stash keeps its database, thumbnails, models and upload scratch space. Keep it **outside** the folders you serve. |
| `STASH_LISTEN` | `--listen` | `0.0.0.0:8080` | Address and port to listen on. |
| `STASH_BASE_URL` | `--base-url` | none | The public address people use to reach Stash. Used to build share links. |
| `STASH_SECURE_COOKIES` | `--secure-cookies` | `false` | Mark session cookies `Secure`. Set it when serving over HTTPS. |
| `STASH_TRUSTED_PROXIES` | `--trusted-proxies` | none | Reverse proxies whose `X-Forwarded-For` header is trusted: IP addresses, CIDR ranges (`172.16.0.0/12`) or the keyword `private`, comma-separated. See [reverse proxies](../getting-started/reverse-proxy.md#tell-stash-which-proxy-to-trust). |
| `STASH_READ_ONLY` | `--read-only` | `false` | Stash never changes your files (no upload, rename, move, delete or new folder). Applies to roots given with `STASH_ROOT`. |
| `STASH_THREADS` | `--threads` | `1` | Indexing threads. |
| `STASH_SEMANTIC` | `--semantic` | `true` | Turn meaning-based search on or off. |
| `STASH_MODEL` | `--model` | `bge-small-en-v1.5` | Embedding model: `bge-small-en-v1.5`, `multilingual-e5-small`, or `none`. |
| `STASH_TRASH_RETENTION_DAYS` | `--trash-retention-days` | `30` | Days deleted items stay in the trash. |
| `STASH_CONFIG` | `--config` | `./stash.toml` if present | Path to a config file. |

Boolean variables accept `true`/`false`, `1`/`0`, `yes`/`no`.

::: callout warning "STASH_ROOT overrides the config file's roots"
If `STASH_ROOT` (or `--root`) is set, the `[[roots]]` in `stash.toml` are ignored. The container image sets `STASH_ROOT=/data` by default, so when you use a config file with several roots in Docker, set `STASH_ROOT` to the full list instead, or the roots in the file will be ignored.
:::

## The config file

Settings without an environment variable live only in the file. A complete example, `stash.toml`:

```toml
[server]
listen = "0.0.0.0:8080"
base_url = "https://files.example.com"   # used when building share links
config_dir = "/var/lib/stash"            # keep OUT of your data roots
trash_retention_days = 30
# secure_cookies = true                  # set when serving over HTTPS
# trusted_proxies = ["private"]          # proxies whose X-Forwarded-For is trusted (IPs, CIDR ranges or "private")

[[roots]]
path = "/mnt/nas/data"
name = "NAS"                             # the drive's name in the UI (default: the folder name)

# [[roots]]
# path = "/mnt/nas/photos"
# name = "Photos"
# read_only = true                       # Stash will never write here

[index]
semantic = true                # false to disable embeddings
threads = 1                    # indexing threads; raise on beefier hardware
model = "bge-small-en-v1.5"    # or "multilingual-e5-small"; "none" = built-in fallback
download_model = true          # fetch the model on first start; false for air-gapped
reconcile_interval = "6h"      # full re-scan to catch anything the watcher missed
load_threshold = 2.0           # pause indexing above this 1-minute load average (0 = never)
watch = true                   # live filesystem watching
extract_timeout_secs = 30      # per-file limit for reading text out of a document
max_extract_mb = 64            # skip text extraction for files bigger than this
ocr = true                     # read text in images and scanned PDFs, if tesseract is installed
ocr_languages = "eng"          # Tesseract language codes, e.g. "eng+deu"
ocr_max_pages = 20             # scanned PDFs: read at most this many pages
ocr_timeout_secs = 120         # longest time one image or PDF may take

[ai]
provider = "none"              # none | ollama | openai_compat | anthropic
# endpoint = "http://localhost:11434"
# model = "llama3.2"
# api_key = "..."              # for providers that need one (better set in the admin page)
local_only = true              # hard-block providers outside your network
```

Run with it: `stash --config /etc/stash/stash.toml`.

### `[server]`

| Key | Meaning |
|---|---|
| `listen` | Address and port. Use `127.0.0.1:8080` to accept only local connections (for example behind a reverse proxy on the same machine). |
| `base_url` | Public address used for share links. Passkeys are tied to its host name, so set it to the `https://` address people type, especially behind a reverse proxy. |
| `config_dir` | Database, thumbnails, `models/` and `uploads/`. |
| `trash_retention_days` | How long deleted items are kept before being removed for good. |
| `secure_cookies` | Add the `Secure` attribute to the session cookie. |
| `trusted_proxies` | A list of proxy addresses or CIDR ranges (or `"private"`) whose `X-Forwarded-For` header is believed. Empty by default, so the header is ignored. An invalid entry stops Stash from starting, with a message saying which. |

### `[[roots]]`

One block per folder to serve. `path` is required. `name` sets the drive name (names must be unique). `read_only = true` makes that drive read-only. You can have as many roots as you like.

### `[index]`

| Key | Meaning |
|---|---|
| `semantic` | Whether to compute embeddings for meaning-based search. |
| `threads` | Indexing worker threads. |
| `model`, `download_model` | Which embedding model, and whether to download it. See [Search](../guides/search.md#the-embedding-model). |
| `reconcile_interval` | How often to re-scan everything: `"90s"`, `"30m"`, `"6h"`, `"2d"`. |
| `load_threshold` | Pause indexing while the 1-minute system load average is above this. `0` disables the check. |
| `watch` | Watch folders for live changes. If you have a huge library and hit OS limits on watched folders, set this to `false` and rely on the periodic scan. |
| `extract_timeout_secs`, `max_extract_mb` | Safety limits for reading text from documents. |
| `ocr`, `ocr_languages`, `ocr_max_pages`, `ocr_timeout_secs` | Reading text in images and scanned PDFs. Needs `tesseract` (and `pdftoppm`, for PDFs) installed; otherwise OCR stays off. See [Search](../guides/search.md#text-in-images-and-scans-ocr). |

### `[ai]`

Defaults for the [Ask](../guides/ask.md) feature: `provider` (`none`, `ollama`, `openai_compat` or `anthropic`), `endpoint`, `model`, `api_key`, and `local_only`.

## Settings saved in the admin page

Seven settings can be changed in **Admin → Index and AI** while Stash runs: the AI **provider, endpoint, model, API key and local-only switch**, **semantic search** on or off, and the **load threshold**.

The file and environment variables provide the **starting values**. As soon as you press **Save** in the admin page, the saved values are stored in the database and **take precedence** from then on, so a later change to `STASH_SEMANTIC` or `[ai]` will no longer have an effect. To go back to file-driven settings, use the admin page to set them as you want rather than editing the file.

## What needs a restart

Environment variables, flags and the config file are read at start-up, so restart Stash (or `docker compose up -d`) after changing them. Settings changed in the admin page apply immediately.
