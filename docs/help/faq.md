---
title: "FAQ"
description: "Short answers to common questions about Stash."
---

# FAQ

## Does Stash upload my files anywhere?

No. Stash runs entirely on your machine and has no telemetry. It makes one outbound download, once: the search model from huggingface.co. The optional **Ask** feature sends excerpts only to the AI provider you configure, and in the default local-only mode it refuses any provider outside your network.

## Does it change or move my files?

Only what you tell it to: uploads, renames, moves and deletes you make in the app. It never reorganises, rewrites or wraps your data. Deleted items go to a hidden `.stash-trash` folder first. Mount a drive read-only if you want a guarantee.

## What happens to my files if I uninstall Stash or lose its database?

Nothing. Your files are ordinary files in ordinary folders. You would lose accounts, shares and tokens (unless you have a [backup](../guides/backup.md)), and the search index would rebuild.

## How is this different from Nextcloud, Seafile or a plain file browser?

Stash is deliberately small: one binary, no database server, your folders in place. It focuses on browsing, previews, sharing and **search**, including meaning-based search and optional AI answers. It does not (yet) offer calendar or contacts, desktop sync clients, WebDAV, or in-browser document editing.

## What hardware do I need?

Anything that runs Linux or macOS. Browsing and name search are light. Meaning-based search adds a model that needs a few hundred megabytes while it works and a little RAM per indexed chunk; on small devices turn it off or keep indexing to one thread. See [Performance](../reference/performance.md). Raspberry Pi performance has not been benchmarked yet.

## Does it work on Windows?

Not natively. Use the container image through Docker Desktop or WSL.

## Does it work with NFS or SMB mounts?

Yes. Network mounts can't reliably tell Stash about changes, so it relies on its periodic full scan there (every 6 hours by default, configurable).

## Can several people use it?

Yes. Create accounts and give each person access to specific folders; see [Users and permissions](../guides/users.md). People without an account can use [share links](../guides/sharing.md).

## Can I search inside scanned PDFs and images?

Yes, if Tesseract is installed (the container image includes it). Stash reads the text in images and in scanned PDFs and searches it like any other text. It works in the background, so a big library takes a while the first time. See [Text in images and scans](../guides/search.md#text-in-images-and-scans-ocr).

It reads *text* in pictures. It does not search a photo by what it shows, so "the beach" will not find a beach photo.

## Why doesn't searching "invoice" find a file about a "bill"?

Meaning-based matching needs the neural search model. If it's still downloading, couldn't be downloaded, or is turned off, Stash uses a simple fallback that can't match synonyms. Check the model field on **Admin → Index and AI**, and see [Search](../guides/search.md#the-embedding-model).

## Which AI providers does Ask support?

Ollama, any OpenAI-compatible server (llama.cpp, vLLM, LM Studio, OpenAI and others) and Anthropic. See [Ask your files](../guides/ask.md).

## Can I use it from my phone?

Yes. The web app is responsive and can be installed to your home screen as a PWA. There is no separate mobile app.

## Can I keep a folder away from the AI?

Yes. Put an empty `.stash-noai` file in the folder. Its contents are never embedded or sent to a model. See [Ignore rules and AI opt-out](../guides/ignore-rules.md).

## Can it sync like Dropbox?

No. Stash is a web drive, not a sync client. A WebDAV endpoint, which would let tools like rclone sync with it, is on the wish list but isn't built.

## Why was it written in Rust?

For one self-contained binary that runs well on small hardware, and for the heavy work: scanning, hashing, extracting and especially the brute-force vector search. In a side-by-side test against a small Node.js prototype, the vector search was about 25 times faster, while scanning, listing and name search were comparable and memory was similar. The honest summary is that Rust matters most for semantic search and packaging, less for plain browsing.

## What licence is it under?

[MIT](https://github.com/nprail/stash/blob/main/LICENSE).

## How do I get help or report a bug?

See [Troubleshooting](troubleshooting.md), then [open an issue](https://github.com/nprail/stash/issues). For security problems, use a [private advisory](https://github.com/nprail/stash/security/advisories/new).
