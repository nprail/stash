---
title: "Performance"
description: "Measured numbers, memory sizing, and how to tune Stash for small hardware."
---

# Performance

## Measured

These numbers are from an Apple-silicon laptop running the release build, against a tree of **111,000 files** (10,000 of them in a single folder). Browsing and name-search figures come from the running server; the vector figure is a micro-benchmark of the search kernel.

| What | Result |
|---|---|
| Initial scan of 111,000 files | about 5 seconds |
| List a 10,000-entry folder | about 6 ms (14 ms at the 95th percentile) |
| Filename search | about 6 ms |
| Vector search over 200,000 chunks (brute force) | about 4 ms |
| Indexing with the neural model | about 40 files per second on one thread |
| Memory with 111,000 files indexed, semantic search off | about 80 MB |
| Memory while the model is embedding | several hundred MB (observed around 530 MB) |

::: callout warning "Not measured yet"
There are **no benchmarks on a Raspberry Pi 4** or on low-end NAS processors yet, and name search at 1,000,000 files hasn't been proven. Expect everything to be slower on small hardware; the first full index in particular. Browsing and name search stay light, because they only touch the SQLite index.
:::

## Sizing memory

- **Browsing and search without semantic search:** tens of megabytes plus SQLite's cache.
- **Semantic search** adds the model while it is loaded (a few hundred MB while embedding) and **384 bytes of RAM per indexed chunk** for the vectors. A rough rule: one chunk per 220 words of text, so 100,000 text-heavy documents of five chunks each is about 500,000 chunks, or roughly **190 MB** of vectors.
- Files that have no extractable text (video, audio, archives) cost almost nothing: they are in the file index but produce no chunks. With OCR available, every image over 4 KB is read by Tesseract, which takes seconds each on small hardware; on a photo-heavy library set `ocr = false` or accept a long first index.

If memory is tight, set `STASH_SEMANTIC=false` (or `STASH_MODEL=none` to keep a tiny built-in fallback). Everything except meaning-based matching keeps working.

## Tuning

| Goal | Do this |
|---|---|
| Finish the first index faster | Raise `STASH_THREADS` and set the load threshold to `0` in **Admin → Index and AI** while it runs. |
| Keep a shared NAS responsive | Leave `STASH_THREADS=1` and the default load threshold of `2`. Indexing pauses when the machine is busy. |
| Cap Docker memory | Add `mem_limit` in your compose file. The model needs a few hundred MB while it works. |
| Large library over NFS or SMB | Network mounts don't deliver reliable change events. Rely on the periodic scan, and lower `reconcile_interval` (for example `1h`) if you want changes noticed sooner. |
| Hit OS limits on watched folders | Set `watch = false` in the config file and use `reconcile_interval`. |
| Skip huge files | Lower `max_extract_mb`. Files larger than that are listed and searchable by name but not read for content. |

## Why it's built this way

- **Listings and name search never touch the disk.** They come from the SQLite index, which is why a huge folder lists in milliseconds and pages stably with a cursor.
- **Downloads and zips stream.** Nothing is buffered whole, so memory use doesn't grow with file size.
- **Heavy work is isolated.** Document reading runs in a separate worker, and embedding and hashing run off the request threads, so a big index build doesn't freeze the interface.
- **Brute-force vector search** avoids a second index to maintain and is exact. It is a deliberate trade for home-server scale; at tens of millions of chunks an approximate index would be the next step.
