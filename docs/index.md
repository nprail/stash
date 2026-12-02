---
title: "Stash"
description: "A self-hosted drive for your NAS or Raspberry Pi, with fast search and optional AI. One binary; your files stay plain files."
---

# Stash

**Point it at a folder. Get a fast, familiar web app with AI search.** Stash is a self-hosted drive for a NAS, a Raspberry Pi or any Linux or macOS machine. It serves a directory you already have, in place: stop Stash and every file is exactly where you left it.

![Searching "cheapest contractor to fix the top of my house" finds the roofing quotes, though almost none of those words appear in them](screenshots/search.png)

## What makes it different

::: card "Your files stay plain files" icon:folder-open
Stash never moves or wraps your data. There is no proprietary format, chunking or dedupe. Rename, add or delete files on disk and Stash notices. SQLite is only a rebuildable index.
:::

::: card "Search that understands meaning" icon:search
Filename search tolerates typos, full-text search shows snippets and page numbers, and **semantic search** finds "the roofing quotes" when you type "cheapest contractor to fix the top of my house". A small model runs on your own CPU; nothing is uploaded.
:::

::: card "Ask your files (optional)" icon:message-circle
Connect Ollama, any OpenAI-compatible server or Anthropic and get cited answers drawn only from files you are allowed to read. Not configured? The feature simply isn't there.
:::

::: card "Automation-ready" icon:plug
A REST API with an OpenAPI spec, signed webhooks, and an MCP server so Claude and other agents can search and read your files with read-only, per-folder scopes.
:::

## Where to go next

- **New here?** [Install Stash](getting-started/install.md), then walk through your [first run](getting-started/first-run.md).
- **On a Synology NAS?** Follow the [Synology guide](getting-started/synology.md).
- **Putting it on the internet?** Read [HTTPS and reverse proxies](getting-started/reverse-proxy.md) and the [security overview](reference/security.md).
- **Want to script it?** See the [REST API](integrations/rest-api.md), [webhooks](integrations/webhooks.md) and [MCP server](integrations/mcp.md).
- **Something wrong?** [Troubleshooting](help/troubleshooting.md) covers the common problems.

## At a glance

| | |
|---|---|
| **Runs on** | Linux (x86-64, ARM64) and macOS; container image for `amd64` and `arm64` |
| **Deploy** | One binary with the web app embedded, or one Docker Compose file |
| **Storage** | Your directory, untouched. A small SQLite database for the index, users and shares |
| **Search** | Names, full text, and meaning, fused into one ranked list |
| **Access control** | Local accounts, optional two-factor authentication, passkeys, per-folder read/write grants, sharing between users |
| **Licence** | [MIT](https://github.com/nprail/stash/blob/main/LICENSE) |
