---
title: "Upgrading"
description: "How to update Stash safely."
---

# Upgrading

Stash is **pre-1.0**. Updating is simple, but please take a [snapshot](backup.md) first so you can go back if something doesn't suit you.

## Docker Compose

```bash
docker compose exec stash stash backup /config/backup.db   # optional but wise
docker compose pull
docker compose up -d
```

The compose file uses `pull_policy: always` and the `latest` tag, so `docker compose up -d` also fetches the newest image. To stay on a specific version instead, change the image to a release number such as `ghcr.io/nprail/stash:0.2.0`.

On Synology, select the project in Container Manager and choose **Action → Build**. See [Synology](../getting-started/synology.md).

## Single binary

Stop the service, replace the binary with the one from the [latest release](https://github.com/nprail/stash/releases), and start it again:

```bash
sudo systemctl stop stash
sudo install -m 0755 stash /usr/local/bin/stash
sudo systemctl start stash
```

## From source

```bash
git pull
cd web && npm ci && npm run build && cd ..
cargo build --release
```

## What to expect

- Your config folder keeps your users, shares, tokens and webhooks across upgrades.
- If a release changes the search model or how text is indexed, Stash re-embeds or re-reads files in the background. Searches keep working while that happens, and **Admin → Index and AI** shows progress.
- The database schema is created on start-up. Releases before 1.0 may not include automatic migrations for every change, which is why a snapshot first is advisable. The release notes call out anything that needs your attention.

## Rolling back

Run the previous image or binary. If a newer release changed the database in a way the old one doesn't understand, stop Stash and [restore](backup.md#restoring) your snapshot.
