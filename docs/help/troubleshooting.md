---
title: "Troubleshooting"
description: "Fixes for the most common problems."
---

# Troubleshooting

First, look at the logs and the health endpoint:

```bash
docker compose logs -f stash        # Docker
journalctl -u stash -f              # systemd
curl http://localhost:8080/health   # {"ok":true,"version":"…"}
```

**Admin → Index and AI** also shows what the index is doing right now.

## I can't sign in

- **You enabled HTTPS cookies but are visiting over plain HTTP.** With `STASH_SECURE_COOKIES=true`, browsers only send the session cookie over HTTPS, so signing in over `http://` appears to succeed and then bounces you back. Use the HTTPS address, or turn the setting off while testing.
- **Too many attempts.** Sign-in is rate limited (8 failures per user and address per 5 minutes). Wait a few minutes. Behind a reverse proxy, make sure `STASH_TRUSTED_PROXIES` is set; otherwise everyone appears to come from the proxy's address and shares one limit. See [reverse proxies](../getting-started/reverse-proxy.md#tell-stash-which-proxy-to-trust).
- **Forgot the admin password.** Reset it from the command line: `stash user passwd <name>` (in Docker, `docker compose exec stash stash user passwd <name>`). It prints a new password.
- **The passkey button is missing, or adding a passkey fails.** Browsers only allow passkeys on `https://` addresses and `localhost`, and need a host name rather than an IP address. Set `base_url` to the address you type. A passkey made for one host name does not work on another.
- **"This passkey request came from a different site."** Stash is reached at an address that differs from `base_url` (or from the `Host` header when `base_url` is unset). Open it at the configured address.
- **Lost the two-factor device or passkeys.** Another admin can click **Reset 2FA** on their row in **Admin → Users**. This removes their authenticator and passkeys. If it's the only admin, run `stash user reset-2fa <name>` on the server. See [two-factor authentication](../guides/users.md#when-someone-loses-their-authenticator).

## A drive is empty or says permission denied

The account Stash runs as can't read that folder.

- **Docker:** the container runs as an unprivileged user by default. If your folder is owned by someone else, set `user: "UID:GID"` in the compose file (find yours with `id <username>`), or fix the folder's permissions. On a Synology, see the [Synology guide](../getting-started/synology.md).
- **systemd or binary:** run Stash as a user that can read the folder.
- Check `STASH_ROOT` matches what you mounted: a root that doesn't exist makes Stash refuse to start and say which one.

## It won't start

| Message in the log | Meaning |
|---|---|
| `no roots configured` | Set `STASH_ROOT` (or `--root`, or `[[roots]]`). |
| `root … does not exist` / `is not a directory` | The path is wrong or not mounted. |
| An error about the config folder | The config folder isn't writable, or sits inside a served folder. Keep it **outside** your roots. |
| `address already in use` | Another program uses the port. Change `STASH_LISTEN`, or the left side of `8080:8080` in Docker. |
| `GLIBC_2.39 not found` | A Linux binary on an older distribution. Use the container image, or a newer OS. |

## Search results are missing or odd

- **New or changed files aren't found yet.** Name search works at once; content and meaning-based search need the file to be indexed. Check the **Queue** on **Admin → Index and AI**.
- **Indexing says "throttled".** The machine's load is above the limit (default 2). Raise the load threshold, or set it to 0 to never pause.
- **Meaning-based search isn't finding synonyms.** The model may still be downloading, may have failed to download (the model field on the admin page shows the fallback), or semantic search is off. See [Search](../guides/search.md#the-embedding-model).
- **A scanned PDF or an image isn't searchable by content.** Check the start-up log for `OCR on`. If it says `OCR off`, install `tesseract-ocr` (and `poppler-utils` for scanned PDFs) and restart; Stash then reads the images and scans already in your library. Also check that the file is over 4 KB and, for PDFs, within `ocr_max_pages`. Older binary Office formats (`.doc`, `.xls`, `.ppt`) can't be read at all; they are still found by name.
- **A file's content isn't searched at all.** It may be in a folder covered by `.stashignore`, over the `max_extract_mb` size limit, or beyond the first ~2 MB of text.
- **Files under a `.stash-noai` folder don't come up by meaning.** That's the point: they're excluded from embeddings and from Ask but still found by name and exact keywords.

## Model download problems

If **Admin → Index and AI** shows the built-in fallback instead of `bge-small-en-v1.5`, the download failed (no internet, a firewall, or huggingface.co blocked). Allow the connection and restart, or place the files by hand as described under [air-gapped installs](../guides/search.md#air-gapped-installs).

## Changes made outside Stash take a while to show

Stash watches folders for changes and also re-scans every 6 hours. On network mounts (NFS, SMB) and on very large libraries the watcher can miss events or hit limits. Use **Admin → Index and AI → Rescan now**, lower `reconcile_interval`, or set `watch = false` and rely on the periodic scan.

## The audit log shows the proxy's address instead of the visitor's

Set `STASH_TRUSTED_PROXIES` to your reverse proxy's address (or `private` on a home network) and restart. See [reverse proxies](../getting-started/reverse-proxy.md#tell-stash-which-proxy-to-trust).

## Share links point to the wrong address

Share links are built from `STASH_BASE_URL`. Set it to the address people really use (including `https://`) and restart.

## Uploads fail or stall behind a proxy

Make sure the proxy isn't limiting request size or buffering uploads. For nginx: `client_max_body_size 0;` and `proxy_request_buffering off;`. Uploads go in 8 MB chunks and resume automatically, so a flaky connection shouldn't lose progress. See [reverse proxies](../getting-started/reverse-proxy.md).

## High memory or CPU

Both are normal **while the first index builds**, particularly with the model embedding text. They settle afterwards. To keep them down: leave `STASH_THREADS=1`, add a Docker `mem_limit`, or turn semantic search off. See [Performance](../reference/performance.md).

## Docker: "permission denied" writing to /config

The `/config` volume must be writable by the user the container runs as. A named volume works automatically. If you bind-mount a folder, make it writable for that user, or run the container as an owner of the folder with `user:`.

## Still stuck?

[Open an issue](https://github.com/nprail/stash/issues) and include your version (`stash --version`, or the `/health` output), how you run Stash (Docker, binary, NAS model), and the relevant log lines. Please remove any secrets first.
