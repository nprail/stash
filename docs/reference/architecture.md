---
title: "Architecture"
description: "How Stash is put together: one binary, a watcher, an index, and your files as the source of truth."
---

# Architecture

```text
┌──────────────────────────── one binary (Rust) ───────────────────────────────┐
│  HTTP server (axum)  ──  REST API  ──  MCP server (HTTP)                    │
│        │                    │                                                │
│  Auth / permissions   File service ── Watcher ── Indexer pipeline            │
│        │                    │            │             │                     │
│  SQLite (WAL) ◄─────────────┴────────────┘     ┌───────┴────────────────┐    │
│   users, grants, shares, tokens                │ Extractor (sandboxed)  │    │
│   file index, full-text index                  │ Chunker                │    │
│   embeddings, jobs, audit                      │ Embedder (ONNX)        │    │
│  Webhook dispatcher                            └────────────────────────┘    │
│  Embedded web app                                                            │
└──────────────────────────────────────────────────────────────────────────────┘
        │ reads / writes                                    │ reads
        ▼                                                   ▼
   your folders (the source of truth)              config folder (database, thumbnails, models)
```

**The key principle: your folders are authoritative.** The database is an index plus the small amount of data that is Stash's own (accounts, shares, tokens). Delete the database and you lose those, never a file.

## The pieces

- **HTTP server.** Built on axum and tokio. Serves the REST API under `/api/v1`, the MCP endpoint at `/mcp`, the public share pages at `/s/<token>`, and the single-page web app, which is compiled into the binary so there is nothing else to deploy.
- **File service.** Every read and write goes through one layer that resolves paths against the configured roots, enforces the permission rules, writes atomically and records audit entries. Downloads stream, including zip archives, which are produced on the fly.
- **SQLite.** One file in WAL mode. It holds the file index (path, size, modified time, inode, type), two full-text indexes (one for names using a trigram tokenizer, one for document text), the embeddings, a persistent job queue, and the durable tables below.
- **Watcher and scanner.** See [How Stash notices changes](#how-stash-notices-changes).
- **Indexer pipeline.** Turns files into searchable text and vectors. See [The indexing pipeline](#the-indexing-pipeline).
- **Webhook dispatcher.** Receives file, share and index events, stores each delivery, and sends it signed with retries.

## How Stash notices changes

Two mechanisms work together, because neither is reliable alone (watching misses events over network mounts and can hit OS limits; scanning is slow to react):

1. **A filesystem watcher** reacts within moments to changes, including those made by other programs.
2. **A full reconcile scan** runs at start-up and every 6 hours (`reconcile_interval`), compares the disk with the index and fixes any difference. It's cheap: on the benchmark machine it walked 111,000 files in about 5 seconds.

The scan also **detects moves and renames** by matching inode, size and modified time, so a file moved outside Stash keeps its identity, its search entries and its share links instead of being treated as a delete plus a create.

## The indexing pipeline

For each new or changed file, a job in the persisted queue runs these steps:

1. **Extract.** Document text is read by a separate, resource-limited worker process (PDF, DOCX, XLSX, PPTX, plain text and source files, and, with Tesseract installed, images and scanned PDFs). A crash or hang there affects only that file.
2. **Chunk.** Text is split into overlapping windows of about 220 words (roughly 300 tokens) with 40 words of overlap, each remembering its page, line or sheet.
3. **Keyword index.** Every chunk goes into the SQLite full-text index.
4. **Embed.** If semantic search is on, each chunk is turned into a 384-number vector by the ONNX model and quantised to 8-bit integers (384 bytes per chunk). Chunks are identified by a hash of their text, so unchanged chunks are reused, not re-embedded.
5. **Store.** Vectors are saved in SQLite and loaded into an in-memory index at start-up.

A **resource governor** wraps this: a configurable number of threads, a pause when the system load average is high (or on Linux when the battery is low), and automatic resume. Because the queue is persisted, indexing survives restarts and picks up where it left off.

## Answering a search

A query runs the name index, the keyword index and a **brute-force cosine search** over the in-memory vectors, filters the results by the caller's permissions and filters, then merges the lists with reciprocal-rank fusion. Brute force is exact and, at home-server scale, fast: 200,000 chunks took about 4 milliseconds to scan in a micro-benchmark. It costs about 0.4 GB of memory per million chunks.

## What is stored where

In the **config folder**:

| Path | Contents | Rebuildable? |
|---|---|---|
| `stash.db` | The database | Partly (see below) |
| `thumbs/` | Cached image and video thumbnails | Yes |
| `models/` | The downloaded embedding model | Yes (re-downloaded) |
| `uploads/` | Scratch space for in-progress uploads | Yes |

Inside the database, these tables **cannot** be rebuilt from your files and are what [`stash backup`](../guides/backup.md) saves: `users`, `grants`, `shares`, `api_tokens`, `webhooks`, `settings`, `trash`, `audit` and `meta`. Everything else (files, chunks, embeddings, jobs) is derived and is rebuilt by scanning.

In **your folders**, Stash only ever adds a hidden `.stash-trash` folder (for deleted items) and temporary `.stash-tmp*` files during uploads. It never rewrites, renames or reorganises anything you didn't ask it to.

## Concurrency model

Request handling is asynchronous; anything CPU-heavy or blocking (hashing passwords, reading and extracting documents, embeddings, SQLite writes) runs on dedicated threads so that browsing stays responsive while a large index builds. A single writer thread serialises database writes, and reads use separate connections.
