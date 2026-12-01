---
title: "First run"
description: "Create the admin account, add drives, and watch the index build."
---

# First run

## 1. Create the admin account

Open Stash in your browser (<http://localhost:8080> unless you changed the port). The first visit shows a setup page: choose a username and a password of at least 8 characters. That account is the administrator.

::: callout tip "Prefer the command line?"
`stash user add admin --role admin` creates the account without the browser, and prints a generated password if you don't pass `--password`. In Docker: `docker compose exec stash stash user add admin --role admin`.
:::

Sign-in is rate limited, and sessions last 30 days. You can turn on two-factor authentication, or add a passkey, from your account menu once you are in. See [Users and permissions](../guides/users.md).

## 2. See your drives

Each folder you configured as a root appears as a **drive** in the sidebar, named after the folder (or the `name` you gave it). Click one to browse. Nothing is copied: you are looking at your real files.

To serve more folders, add them to `STASH_ROOT` (separated by `:`) or add more `[[roots]]` to the config file. See [Configuration](../reference/configuration.md).

## 3. Let it index

Stash scans your folders straight away, so browsing and filename search work immediately. Reading document text and building the search index happens in the background.

Watch progress in **Admin → Index and AI**:

![Admin index status page showing files indexed, chunks embedded and the embedding model](../../screenshots/admin.png)

- **Files indexed** and **Chunks embedded** show how far along it is.
- **Queue** is how many files are waiting.
- The embedding model field shows which model is in use.

On the first start Stash also downloads the search model (about 34 MB). Until it arrives, a simpler built-in fallback is used; when the download finishes, Stash switches over and re-embeds your files automatically.

Indexing is deliberately polite. It uses one thread by default, pauses when the machine is busy (system load above 2) or, on Linux machines running on a low battery, and resumes by itself. You can pause, rescan or re-index from the same page, and change the load limit there.

## 4. Try it

Press `/` to jump to the search box and try a few things:

- a filename, or part of one, even with a typo;
- a phrase you know is inside a document;
- a description of what you want, in your own words, once embedding has made progress.

## 5. Optional next steps

- [Create more users](../guides/users.md) and give them access to specific folders.
- [Share a file or folder](../guides/sharing.md) with someone who has no account.
- [Connect an AI provider](../guides/ask.md) to ask questions across your files.
- [Put Stash behind HTTPS](reverse-proxy.md) before you use it away from home.
