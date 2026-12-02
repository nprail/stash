---
title: "Roadmap and limitations"
description: "What Stash does not do yet, its known limits, and the performance goals it is aiming for."
---

# Roadmap and limitations

Nothing here is promised or scheduled. It is the list of things Stash does not do yet and the places where it falls short, so you can judge whether it fits before you install it.

## Performance goals

The target machine is a **Raspberry Pi 4 (4 GB) with a USB3 SSD or a NAS mount**. These are goals, not measurements. They have not been benchmarked on that hardware, and two are currently missed: the binary is about 36 MB (ONNX Runtime is linked in) and idle memory is about 80 MB with a large index loaded.

| Metric | Goal |
|---|---|
| Idle memory, indexing paused | under 50 MB (plus model memory only while embedding) |
| Binary size, web app included | under 30 MB |
| Folder listing, 10,000 entries | under 100 ms on the server |
| Filename search over 1 million files | under 50 ms (p95) |
| Content search | under 150 ms (p95) |
| Meaning-based (hybrid) search | under 500 ms (p95) |
| First metadata scan | at least 5,000 files per second on an SSD |
| Embedding on a Pi 4, one thread | about 3 to 5 chunks per second, as background work |

## Known limitations

These work, but not as well as they should.

- **Platforms.** Linux and macOS only. Linux builds need glibc 2.39 or newer (Ubuntu 24.04 or later, or the container image), because the bundled ONNX Runtime requires it.
- **Search index memory.** Vectors are scanned in memory (about 0.4 GB per million chunks) and loaded at start. There is no approximate index yet.
- **Search model download.** The model is fetched once from huggingface.co on first start, unless you turn that off. Until it arrives, a smaller built-in fallback finds typos and word fragments but not synonyms.
- **Text extraction.** Plain text, source code, PDF, DOCX, XLSX and PPTX, plus images and scanned PDFs when Tesseract is installed. At most about 2 MB of text per file. OCR does not read handwriting well, and a PDF that mixes real text with scanned pages is read only for its real text.
- **Upgrades.** The database has no versioned migrations. The schema is created at start-up, so back up before upgrading.
- **Admin settings.** Values saved in the admin page override the config file for the settings it manages, which can surprise you if you edit the file later.
- **Document editor.** Word files that contain images, comments, headers or custom fonts are flagged and can only be saved as a simplified copy or by overwriting. Saving Markdown tidies its formatting. Shares with people follow a path, so renaming the shared folder ends the share.
- **Tokens.** API tokens are managed by admins in the UI, and administrative API calls (users, tokens, webhooks, settings) need a browser session, not a token.
- **MCP.** HTTP only. Clients that can launch only local commands need an HTTP bridge.
- **Thumbnails.** The cache is pruned by size (256 MB), not strictly by least recent use.

## Not yet verified

- Raspberry Pi 4 figures for indexing speed and memory.
- Filename search under 50 ms at a million files. At 111,000 files, exact search measured 2 to 12 ms and typo-tolerant search about 75 ms.
- The Linux ARM64 and macOS Intel binaries and the Docker images are built by the release workflow. Check its results before relying on them.

## Not built yet

- **Image search by meaning.** A CLIP-style model would let "photos of the beach" find pictures.
- **WebDAV or S3-compatible access.** This would let rclone, Finder and Explorer mount Stash.
- **Single sign-on (OIDC).** Accounts are local only.
- **Full Office editing.** The [built-in editor](../guides/editor.md) covers Word, Markdown and text with basic formatting. Spreadsheets and slides, and a full-fidelity Word editor (images, comments, layout), would need something like OnlyOffice or Collabora through WOPI.
- **Live co-editing.** Two people editing one document get a conflict prompt on save, not a merged live session.
- **Built-in HTTPS.** Stash expects a reverse proxy to provide TLS. Automatic certificates could come later.
- **File versions.** Overwriting a file replaces it. Snapshot hooks for btrfs or ZFS are one option.
- **iOS background uploads and offline files.** The [iOS app](../integrations/ios.md) browses, searches, previews, uploads while open, shares and manages the trash, but does not sync, cache files for offline use or add passkeys from inside the app yet (it signs in with them through a browser sheet). There is no Android app.
- **A desktop sync client.** WebDAV plus rclone would cover most of it.

## Open questions

- **Vector search at scale.** Is a brute-force scan fast enough at about a million chunks on a Pi, or does it need an approximate index such as HNSW? This needs a benchmark.
- **Default search model.** English-only is faster, multilingual is broader. Both can be chosen today with `model`; the question is which should be the default.
- **Edits during upload.** How to treat a file that another program changes mid-upload: locking, or a conflict policy.

Have an idea or a need that is not listed? Open an issue on [GitHub](https://github.com/nprail/stash/issues).
