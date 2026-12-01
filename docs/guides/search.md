---
title: "Search"
description: "Filename, full-text and semantic search: how it works, how to use it, and how to tune it."
---

# Search

![Hybrid search results for a description with no matching words](../../screenshots/search.png)

Press `/` anywhere to focus the search box and press Enter to see results. The results page has modes you can switch between:

| Mode | What it searches | Notes |
|---|---|---|
| **Names** | File and folder names | Instant. Tolerates typos and finds partial names. |
| **Content** | Text inside files | Keyword matches with highlighted snippets, plus matches by *meaning* when semantic search is on. Shows the page, line or sheet. |
| **Ask** | Your files, answered by an AI | Only appears when an AI provider is configured. See [Ask your files](ask.md). |

## Filters

On the results page you can narrow by:

- **Folder**, to search inside one drive or folder
- **Type**: `pdf`, `image`, `video`, `audio`, `markdown`, `text`, `document`, `spreadsheet`, `presentation`, `archive` or `code`
- **Modified** date range
- file **extension** and **size** (available through the [API](../integrations/rest-api.md#search))

Results only ever include files you have permission to read.

## What gets read

Stash extracts text from:

- plain text and source code (including `.md`, `.csv`, `.json`, `.yaml`, `.html`, `.log` and many more),
- **PDF**, **Word (.docx)**, **Excel (.xlsx)** and **PowerPoint (.pptx)** files.

At most about 2 MB of text is read from any one file. Older binary Office formats (`.doc`, `.xls`, `.ppt`), OpenDocument files and scanned documents are searchable by **name** but not by content, because Stash does not do OCR yet.

Extraction of untrusted files runs in a sandboxed worker process, so a malformed file cannot crash the server (see [Security](../reference/security.md)).

## How a query is answered

```text
 query ─┬─► filename index (FTS5 trigram, typo-tolerant) ─────────┐
        ├─► full-text index (FTS5 / BM25, snippets, page + line) ─┼─► reciprocal-rank fusion ─► results
        └─► embed the query ─► vector index (cosine) ─────────────┘
```

1. Documents are split into overlapping chunks of roughly 300 tokens, each remembering where it came from (page, line or sheet).
2. Every chunk goes into a keyword index (SQLite FTS5, ranked with BM25).
3. If semantic search is on, every chunk is also turned into a 384-number vector by a small language model running on your CPU, and stored.
4. At query time Stash runs the keyword search and a vector search, then merges the two ranked lists with **reciprocal-rank fusion**, so a result that scores well in both rises to the top.
5. Results are grouped by file, showing the best-matching chunk as the snippet.

Because chunks are keyed by a hash of their text, when a file changes only the changed chunks are re-embedded.

## The embedding model

Semantic search uses a model from the BGE and E5 families, run with ONNX Runtime:

| Model | Setting | Size | Best for |
|---|---|---|---|
| `bge-small-en-v1.5` (default) | `STASH_MODEL=bge-small-en-v1.5` | ~34 MB | English |
| `multilingual-e5-small` | `STASH_MODEL=multilingual-e5-small` | ~118 MB | Many languages |
| none | `STASH_MODEL=none` | | Skip the model and use the simple built-in fallback |

The model downloads once, on first start, from huggingface.co into `<config>/models/<name>/`. Only the model files are fetched; nothing about your files or your usage is sent. Changing the model re-embeds everything automatically in the background.

### The built-in fallback

If the model isn't available yet (still downloading, no internet, or `STASH_MODEL=none`) Stash uses a small deterministic fallback embedder. It handles typos and word fragments but **cannot match synonyms** ("invoice" will not find "bill"). In that mode, a semantic-only match must also share a word with your query, so you don't get unrelated results.

### Air-gapped installs

Download two files on another machine, then place them in `<config>/models/bge-small-en-v1.5/`:

- `model.onnx`: <https://huggingface.co/Xenova/bge-small-en-v1.5/resolve/main/onnx/model_quantized.onnx>
- `tokenizer.json`: <https://huggingface.co/Xenova/bge-small-en-v1.5/resolve/main/tokenizer.json>

Set `download_model = false` (or leave it; Stash skips the download when the files exist). For `multilingual-e5-small`, use the same file names from `Xenova/multilingual-e5-small` in a folder with that name.

## Tuning indexing

Indexing is designed to stay out of the way. The **resource governor**:

- uses **one thread** by default (`STASH_THREADS`),
- **pauses** when the system load average rises above a threshold (default 2; change it on **Admin → Index and AI**, or set it to 0 to never pause),
- pauses on Linux when running on a low battery,
- **resumes by itself** when the machine is quiet again.

Use **Admin → Index and AI** to pause, resume, rescan or re-index everything, and to turn semantic search on or off. A re-index is only needed if you want to force everything to be read again; changes to files are picked up automatically.

::: callout tip "Making the first index faster"
Raise `STASH_THREADS` to 2 or 4 on a machine that isn't doing much else, and set the load limit to 0 for the duration. On a small NAS, the default is kinder to your other apps.
:::
