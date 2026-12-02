---
title: "Contributing"
description: "Set up a development environment, run the tests, and understand how releases work."
---

# Contributing

Thanks for helping. Stash is a Rust server with an embedded React app, plus this documentation site.

## Repository layout

| Path | What it is |
|---|---|
| `src/` | The Rust server: `api` (routes), `fs_api` (files), `auth`, `shares`, `search`, `indexer`, `extract`, `embedder` and `model` (search), `ask`, `mcp`, `hooks` (webhooks), `scan` (watcher and reconcile), `db`, `config`, `admin` |
| `web/` | The React 18 + TypeScript + Vite + Tailwind web app |
| `tests/` | `api_smoke.py` (end-to-end suite), `mkfix.py` (fixture generator), `run_e2e.sh` (runs both) |
| `deploy/` | Dockerfiles and the systemd unit |
| `docs/` | This site's Markdown, built with [docmd](https://docmd.io) |
| `docker-compose.yml` | The portable compose file shown in the install docs |

## Build and run

You need Rust (stable), Node.js 22, a C/C++ toolchain and, optionally, `ffmpeg`, `tesseract-ocr` and `poppler-utils`.

```bash
# the web app (embedded into the binary at compile time, so build it first)
cd web && npm ci && npm run build && cd ..

# the server
cargo build --release
./target/release/stash --root ./sample --config-dir ./stash-config
```

For fast UI work, run the server and the Vite dev server together; the dev server proxies `/api` to the server:

```bash
cd web && npm run dev
```

The web app's API types are generated from the server's OpenAPI document. After changing a route, regenerate them with the server running:

```bash
cd web && STASH_URL=http://127.0.0.1:8080 npm run gen:api
```

## Tests

```bash
cargo test                # unit tests
tests/run_e2e.sh          # builds disposable fixtures, starts a server, runs the 279 API checks
```

`run_e2e.sh` needs `python3`, `ffmpeg` and the `cryptography` Python package (the passkey checks are skipped without it) (and `tesseract-ocr` with `poppler-utils`, or the OCR checks are skipped), downloads the search model on first run (set `STASH_MODEL_CACHE=<dir>` to reuse it), and never touches your files. The suite covers sign-in, CSRF, rate limits, permissions, uploads, trash, move detection, search, shares, tokens, MCP, webhooks, two-factor, Ask (against a mock provider), path safety and zip downloads. CI runs it on every push and pull request.

## Documentation

This site is built with docmd from `docs/`:

```bash
npm ci
npm run docs:dev      # live preview at http://127.0.0.1:3000
npm run docs:build    # production build into ./site (fails on broken links or assets)
```

Some conventions:

- Each page starts with front matter (`title`, `description`).
- Add new pages to the `navigation` list in `docmd.config.json`, or they won't show in the sidebar.
- Link between pages with relative `.md` paths (`../guides/search.md`); docmd rewrites them.
- In pages inside a folder, point images at `../../screenshots/…`. The site serves each page from its own folder, so the extra `../` is needed. Screenshots live in `docs/screenshots/` and are copied to the site root.
- The site is published at <https://www.noahprail.com/stash/>. Its base path comes from the `url` in `docmd.config.json`.

Pushing to `main` rebuilds and deploys the site automatically; pull requests build it without deploying, so broken links are caught in review. The workflow runs a strict build and then `scripts/check-site.py`, which crawls the built site under its real `/stash/` base path and fails on any broken link, image or asset.

### Publishing the site (one-time setup)

1. In the repository, open **Settings → Pages** and set **Source** to **GitHub Actions**.
2. The site lives at `www.noahprail.com/stash/` because the account's user site (the `nprail.github.io` repository) has `www.noahprail.com` as its custom domain, and GitHub serves every project site under it. Don't add a `CNAME` file to this repository; that would move the project off the shared domain.
3. Push to `main`. The first run creates the `github-pages` environment and deploys.

## Releases

Push a version tag such as `v0.2.0`. The release workflow:

1. runs the full test suite,
2. builds binaries for Linux (x86-64 and ARM64) and macOS (Apple silicon and Intel),
3. publishes a multi-architecture container image to `ghcr.io/nprail/stash`,
4. attaches the binaries and checksums to a GitHub release.

Linux builds use Ubuntu 24.04 because the prebuilt ONNX Runtime needs GCC 13's C++ library, which is why the binaries require glibc 2.39 or newer.

## Pull requests

- Keep changes focused, and add or update tests (the e2e suite is the safety net for behaviour).
- Run `cargo test` and `tests/run_e2e.sh`, and `npx tsc --noEmit` in `web/`.
- Update the docs when behaviour or settings change.
