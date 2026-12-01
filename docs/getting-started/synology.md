---
title: "Synology NAS"
description: "Run Stash on a Synology NAS with Container Manager."
---

# Running Stash on a Synology NAS

Container Manager, one compose file, your existing shared folders. You need **DSM 7.2 or newer** with **Container Manager** installed (Package Center), an Intel/AMD or ARM64 model, and ideally 2 GB of RAM or more (see [Troubleshooting](#troubleshooting)).

**1. Create a folder for Stash's own data.** In **File Station**, inside the `docker` shared folder (Container Manager creates it), make `stash` and then `config`, so you have `/volume1/docker/stash/config`.

**2. Find your DSM user's numbers.** Stash should run as *you*, so it sees your shared folders with your permissions. Turn on SSH (**Control Panel → Terminal & SNMP**), connect, and run:

```bash
id your-dsm-username
# uid=1026(your-dsm-username) gid=100(users) ...
```

Also check in **Control Panel → Shared Folder → Edit → Permissions** that your user has **Read/Write** on every folder you want in Stash (Read only is fine for a view-only setup).

**3. Create the project.** Open **Container Manager → Project → Create**:

1. Name it `stash`, and for the path pick `/docker/stash`.
2. Source: **Create docker-compose.yml**, then paste in the repo's [`docker-compose.yml`](https://github.com/nprail/stash/blob/main/docker-compose.yml).
3. Make the Synology changes below.
4. Click **Next**, skip the web portal page, and finish. The project pulls the image and starts.

### What to change in the compose file

Four edits make the generic file right for DSM:

| Setting | Change it to | Why |
|---|---|---|
| `user:` | Uncomment it and set `"UID:GID"` from step 2, for example `"1026:100"`. | Stash runs as *you*, so it sees your shared folders with your permissions. Without it the default account (UID 1001) usually can't read them. |
| Config `volumes:` entry | Replace `stash-config:/config` with `/volume1/docker/stash/config:/config`, and delete the `volumes:` block at the bottom of the file. | A normal folder shows up in File Station and can be included in Hyper Backup. |
| Data `volumes:` entries | Replace `/srv/data:/data` with one line per shared folder, for example `/volume1/documents:/data/Documents` and `/volume1/photo:/data/Photos`. | Each shared folder becomes a drive named after the part after `/data/`. |
| `STASH_ROOT` | List the same folders, separated by `:`, for example `/data/Documents:/data/Photos`. | It tells Stash which mounted folders to serve. |

Also set `TZ` to your timezone and `STASH_BASE_URL` to your NAS address, such as `http://192.168.1.50:8080` (used to build share links). On a small NAS you may want to add `mem_limit: 1536m` under the service to keep it responsive during the first index.

The edited parts end up looking like this:

```yaml
    user: "1026:100"
    volumes:
      - /volume1/docker/stash/config:/config
      - /volume1/documents:/data/Documents
      - /volume1/photo:/data/Photos
    environment:
      TZ: America/New_York
      HOME: /tmp
      STASH_ROOT: /data/Documents:/data/Photos
      STASH_BASE_URL: http://192.168.1.50:8080
    mem_limit: 1536m
```

**4. Open Stash.** Go to `http://<your-nas-ip>:8080`. The first visit creates the admin account. Your shared folders appear as drives.

On first start Stash downloads a ~34 MB search model (the NAS needs internet access once) and builds its index in the background; watch it in **Admin → Index and AI**. Browsing and filename search work immediately. Meaning-based search lights up as indexing finishes.

## HTTPS and access from outside your home

Use the built-in DSM reverse proxy:

1. **Control Panel → Login Portal → Advanced → Reverse Proxy → Create.**
2. Source: **HTTPS**, your hostname (for example `files.example.com`), port `443`. Destination: **HTTP**, `localhost`, port `8080`.
3. In your project, change `STASH_BASE_URL` to the `https://` address, uncomment `STASH_SECURE_COOKIES: "true"`, and add `STASH_TRUSTED_PROXIES: private` so sign-in limits and the audit log see real visitor addresses. Then select the project and choose **Action → Build** to apply.

Stash has no built-in HTTPS, and share links use `STASH_BASE_URL`, so set it to the address people will actually use. Only expose it to the internet once you are happy with your admin password (and consider turning on two-factor authentication for admin accounts).

## Updating

Select the project and choose **Action → Build**. The compose file asks Docker to fetch the newest image each time. Your config folder keeps your users, shares and search index across upgrades. To stay on a specific version, replace `:latest` with a release number, such as `:0.2.0`.

## Backups

Your files are already on the NAS, so use Hyper Backup as you do now. Also include `/docker/stash/config`: it holds your users, shares, API tokens and webhooks. (The search index in there can be rebuilt, but the rest can't.) `docker exec stash stash backup /config/backup.db` writes a consistent snapshot of the important parts.

## Troubleshooting

- **A drive is empty, or "permission denied".** The `user:` line doesn't match a DSM account that can read that folder. Re-check step 2, and the folder's permissions in Control Panel.
- **Stash won't start and the log mentions `/config`.** The config folder isn't writable by your user. In File Station, right-click `config` → Properties → Permission and give your user Read/Write.
- **Port already in use.** Change the left number in `"8080:8080"`.
- **Admin shows the built-in fallback instead of `bge-small-en-v1.5`.** The NAS couldn't download the model from huggingface.co. Search still works in a simpler mode. Either allow the connection and restart the project, or download `model.onnx` and `tokenizer.json` yourself into `config/models/bge-small-en-v1.5/` (see [Search](../guides/search.md#air-gapped-installs)).
- **Small or busy NAS.** The first index can use a few hundred MB of RAM. Keep `STASH_THREADS` at `1`, lower `mem_limit`, or set `STASH_SEMANTIC: "false"` to skip meaning-based search while keeping fast filename and keyword search. Indexing also pauses by itself while the NAS is busy.
- **New files take a while to appear.** Stash watches folders live, but DSM can limit how many folders a program may watch on very large libraries; a full rescan runs every 6 hours regardless, and **Admin → Index and AI → Rescan now** runs one on demand.
- **Synology housekeeping folders** (`@eaDir`, `#recycle`, `#snapshot`, `@Recycle`) are skipped automatically.
