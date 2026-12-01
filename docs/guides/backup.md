---
title: "Backup and restore"
description: "What to back up, how to snapshot Stash's data, and how to restore it."
---

# Backup and restore

## What lives where

| Data | Where | Back it up? |
|---|---|---|
| **Your files** | The folders you serve | Yes, with the tools you already use. Stash never changes how they are stored. |
| **Users, passwords, grants, shares, API tokens, webhooks, settings, trash records, audit log** | Stash's database in the config folder | **Yes**. This cannot be rebuilt from your files. |
| **Search index, thumbnails, downloaded models** | Config folder | No. All of it is rebuilt automatically. |

So the recipe is: back up your files as usual, and also take regular snapshots of Stash's own data.

## Taking a snapshot

```bash
stash backup /path/to/stash-backup.db
```

This uses SQLite's online backup, so it is safe to run while Stash is running and serving requests. The snapshot contains only the tables that cannot be rebuilt. In Docker:

```bash
docker compose exec stash stash backup /config/backup.db
```

(The file appears in your config volume or folder. Copy it somewhere safe.)

To automate it, run that command from cron or your NAS's task scheduler, for example nightly, and include the config folder in your regular backups.

## Restoring

1. Stop Stash.
2. Run the restore against the config folder you want to restore into:

   ```bash
   stash --config-dir /path/to/config restore /path/to/stash-backup.db
   ```

   In Docker, with the container stopped: `docker compose run --rm stash restore /config/backup.db`.
3. Start Stash. It rebuilds the search index in the background.

Users, shares, tokens and webhooks come back exactly as they were, and existing share links keep working.

## Moving to a new machine

1. Take a snapshot on the old one.
2. Copy your files to the new machine (or mount the same storage).
3. Install Stash, start it once so it creates its config folder, stop it, and restore the snapshot.
4. Make sure the drive names and folder paths match the old setup, because shares and grants refer to drives by name.
5. Start Stash.

::: callout tip "Files are never at risk from Stash's database"
If the database is lost entirely, your files are untouched. You lose users, shares and tokens (and have to create them again), but the search index simply rebuilds.
:::
