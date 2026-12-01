---
title: "Command line"
description: "The stash command: running the server, users, backups and the MCP server."
---

# Command line

```text
stash [OPTIONS] [COMMAND]
```

With no command, `stash` runs the server. The options below are accepted by every command.

## Global options

| Option | Environment | Meaning |
|---|---|---|
| `--root <DIR>` | `STASH_ROOT` | Folder to serve (repeatable; `:`-separated in the variable) |
| `--config <FILE>` | `STASH_CONFIG` | Path to `stash.toml` |
| `--config-dir <DIR>` | `STASH_CONFIG_DIR` | Database, thumbnails and models |
| `--listen <ADDR>` | `STASH_LISTEN` | e.g. `0.0.0.0:8080` |
| `--base-url <URL>` | `STASH_BASE_URL` | Public address for share links |
| `--secure-cookies <BOOL>` | `STASH_SECURE_COOKIES` | `Secure` session cookies |
| `--trusted-proxies <LIST>` | `STASH_TRUSTED_PROXIES` | Proxies whose `X-Forwarded-For` is trusted |
| `--read-only` | `STASH_READ_ONLY` | Serve roots read-only |
| `--threads <N>` | `STASH_THREADS` | Indexing threads |
| `--semantic <BOOL>` | `STASH_SEMANTIC` | Meaning-based search on or off |
| `--model <NAME>` | `STASH_MODEL` | Embedding model, or `none` |
| `--trash-retention-days <N>` | `STASH_TRASH_RETENTION_DAYS` | Trash retention |
| `-V`, `--version` | | Print the version |
| `-h`, `--help` | | Help |

## Commands

### `stash serve`

Runs the server. This is the default if you give no command.

```bash
stash --root /mnt/nas/data --config-dir ~/.stash --listen 0.0.0.0:8080
```

### `stash user`

Manage accounts without the web app. Useful for first set-up and recovery.

```bash
stash user add alice --role user          # prints a generated password
stash user add bob --role admin --password 'a-long-passphrase'
stash user passwd alice                    # set a new random password (or --password)
stash user reset-2fa alice                 # remove the authenticator and all passkeys for someone who lost their device
stash user list
```

`reset-2fa` also signs that user out everywhere. It works even when no one can sign in, so it is the way back if the **only** admin loses their authenticator. Passwords must be at least 8 characters. `--role` is `user` (default) or `admin`.

### `stash backup <FILE>`

Writes a snapshot of everything that can't be rebuilt (users, grants, shares, tokens, webhooks, settings, trash records and the audit log). Safe to run while the server is running. See [Backup and restore](../guides/backup.md).

```bash
stash backup /backups/stash-$(date +%F).db
```

### `stash restore <FILE>`

Restores a snapshot into the current config folder. Stop the server first, then start it afterwards to rebuild the search index.

```bash
stash --config-dir ~/.stash restore /backups/stash-2026-12-01.db
```

## In Docker

The image's entry point is `stash`, so pass commands directly:

```bash
docker compose exec stash stash user list
docker compose exec stash stash backup /config/backup.db
docker compose run --rm stash restore /config/backup.db     # with the service stopped
```
