---
title: "Install"
description: "Run Stash with Docker Compose, as a single binary, or from source."
---

# Install

Pick whichever fits your machine. All three give you the same app.

::: tabs
== tab "Docker Compose" icon:container
This is the recommended route. It works on any Linux machine, NAS or Raspberry Pi with Docker. The image is multi-architecture (`amd64` and `arm64`).

```bash
curl -O https://raw.githubusercontent.com/nprail/stash/main/docker-compose.yml
```

Open the file and edit the lines marked `<- EDIT`:

- the folder you want to serve (the `/srv/data:/data` line),
- your timezone,
- optionally the public URL people will use, `STASH_BASE_URL`.

Then start it:

```bash
docker compose up -d
```

Open <http://localhost:8080>. The first visit asks you to create the admin account.

== tab "Single binary" icon:terminal
Download the archive for your platform from the [releases page](https://github.com/nprail/stash/releases):

| Platform | File |
|---|---|
| Linux, x86-64 | `stash-linux-amd64.tar.gz` |
| Linux, ARM64 (Raspberry Pi 4/5, 64-bit OS) | `stash-linux-arm64.tar.gz` |
| macOS, Apple silicon | `stash-macos-arm64.tar.gz` |
| macOS, Intel | `stash-macos-amd64.tar.gz` |

```bash
tar xzf stash-linux-amd64.tar.gz && cd stash-linux-amd64
./stash --root /mnt/nas/data --config-dir ~/.stash --listen 0.0.0.0:8080
```

Then open <http://localhost:8080>. Verify a download against `SHA256SUMS` from the same release.

::: callout warning "Linux binaries need a recent system"
They require glibc 2.39 or newer (Ubuntu 24.04, Debian 13, Fedora 40 or newer). On older distributions use the container image instead.
:::

== tab "From source" icon:hammer
You need Rust (stable), Node.js 22 and a C/C++ toolchain. `ffmpeg` is optional and enables video thumbnails. `tesseract-ocr` and `poppler-utils` are optional and enable searching text in images and scanned PDFs.

```bash
git clone https://github.com/nprail/stash.git && cd stash
cd web && npm ci && npm run build && cd ..   # the web app is embedded into the binary
cargo build --release
./target/release/stash --root /mnt/nas/data --config-dir ~/.stash
```

The web build must come first: `cargo build` embeds `web/dist` at compile time.
:::

## Run it as a service

On a Linux machine without Docker, use the supplied [systemd unit](https://github.com/nprail/stash/blob/main/deploy/stash.service). Copy the binary to `/usr/local/bin/stash`, write a config file to `/etc/stash/stash.toml` (see [Configuration](../reference/configuration.md)), create a `stash` user, then:

```bash
sudo cp deploy/stash.service /etc/systemd/system/
sudo systemctl enable --now stash
```

The unit already applies hardening (`NoNewPrivileges`, a read-only view of home directories, a private `/tmp`) and runs indexing at low priority so it stays out of the way on a Raspberry Pi.

## Requirements

- **Linux or macOS.** Windows is not supported.
- **Memory.** Browsing and filename search are light. While the search model is working, expect a few hundred megabytes. On a very small board you can turn semantic search off (`STASH_SEMANTIC=false`) and keep the rest.
- **Network.** Needed once, on first start, to download the ~34 MB search model from huggingface.co. For air-gapped installs see [Search](../guides/search.md#air-gapped-installs).
- **Disk.** The index is small compared with your files; budget a few percent of the size of your text-bearing documents.

## Next

[First run →](first-run.md)
