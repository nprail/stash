---
title: "Ask your files"
description: "Get cited answers from your own files using Ollama, an OpenAI-compatible server, or Anthropic."
---

# Ask your files

**Ask** answers a question in plain language using the contents of your files, and shows which files it used. It is optional: until you configure a provider, the Ask tab does not appear and nothing else changes.

## How it works

1. Stash searches your files for the passages most relevant to your question, using the same [hybrid search](search.md) as everywhere else.
2. It sends **only those passages** (not your whole library) to the language model, with an instruction to use only the numbered sources and to say so if the answer isn't there.
3. The answer streams back with citations. Each citation links to the file and the place in it.

Because retrieval goes through the normal permission checks, you can only get answers drawn from files **you** are allowed to read. And any folder containing a [`.stash-noai`](ignore-rules.md#keeping-folders-away-from-the-ai) marker is excluded completely.

## Choosing a provider

Set this up in **Admin → Index and AI → Answer provider (Ask)**, or give defaults in the [config file](../reference/configuration.md#ai).

| Provider | Where it runs | Needs |
|---|---|---|
| **Ollama** | On your machine or LAN | An endpoint (default `http://localhost:11434`) and a model, e.g. `llama3.2` |
| **OpenAI-compatible** | Anything that speaks the OpenAI API: llama.cpp, vLLM, LM Studio, LocalAI, OpenAI itself | An endpoint such as `http://localhost:8000` (Stash adds `/v1`), a model name, and an API key if the server requires one |
| **Anthropic** | Anthropic's cloud API | An API key and a model name |

::: callout tip "Staying fully local"
Run Ollama on the same machine or another one on your network and keep **Local only** switched on. Nothing leaves your network.
:::

## Privacy controls

- **Local only mode** (on by default) refuses to call any provider whose address is not on your own network: `localhost`, private ranges such as `192.168.x.x` or `10.x.x.x`, link-local addresses, names ending in `.local`, `.lan`, `.internal` or `.home.arpa`, and bare hostnames such as a Docker service name. To use a cloud provider you must turn Local only off deliberately.
- Whenever an answer used a provider outside your network, the answer card says **via a cloud provider** and warns that excerpts from your files were sent to it. When it stays on your network it says **on your network**.
- Your API key is stored in Stash's database and is never shown again after you save it.
- Every question is recorded in the [audit log](../reference/security.md#audit-log) (the first 80 characters, who asked, how many sources, which provider).
- Stash itself sends nothing anywhere. There is no telemetry.

## Using it

On the search page, switch to the **Ask** tab, type a question and press Enter. You can restrict it to a folder with the folder filter. Good questions are specific:

- "What was the lowest roofing quote and who gave it?"
- "When does the lease at 14 Oak Street end?"
- "Summarise the notes from the March meeting."

If nothing relevant is found, Ask says so instead of guessing. Answers are only as good as the model you connect, and a small local model will make more mistakes than a large one, so check the cited files for anything important.

Agents can use the same capability through the [`ask` tool in the MCP server](../integrations/mcp.md).
