---
title: "MCP server"
description: "Give Claude and other AI tools safe, scoped access to your files through the Model Context Protocol."
---

# MCP server

Stash includes a [Model Context Protocol](https://modelcontextprotocol.io) server, so an AI assistant such as Claude can search and read your files. You decide how much it can see: a **read-only** token limited to **one folder** is the usual setup.

## What it offers

| Tool | What it does |
|---|---|
| `search_files` | Search by name, content or meaning (`mode`: `hybrid`, `content`, `names`), with optional `folder` and `type` filters. Returns matches with snippets. |
| `list_directory` | List a folder. `/` lists drives. |
| `read_file` | Read a file's text. PDF and Office files are converted to text; output is size-capped and can be paged with `offset`. |
| `get_file_info` | Size, modified time, type and index status. |
| `ask` | Answer a question from your files with citations. Needs an [AI provider](../guides/ask.md). |
| `create_share_link` | Make a [share link](../guides/sharing.md). Only available to tokens with `write` scope. |

Every readable file is also exposed as a **resource** with the URI `stash://<path>`, for example `stash://NAS/Documents/notes.md`.

All of it passes through Stash's normal permission checks, so the assistant never sees anything the token (and the account behind it) cannot.

## Connecting

Stash serves MCP over HTTP at `/mcp`, using the streamable HTTP transport, from the running server, which means full **hybrid and semantic search** is available.

1. In **Admin → API and MCP**, create a token with the `read` scope and, ideally, a **path restriction** such as `/NAS/Documents`.
2. Point your MCP client at `https://your-stash/mcp` with the header `Authorization: Bearer stash_…`.

An example for a client that takes a URL and headers (the exact format varies by client):

```json
{
  "mcpServers": {
    "stash": {
      "type": "http",
      "url": "https://files.example.com/mcp",
      "headers": { "Authorization": "Bearer stash_xxxxxxxx" }
    }
  }
}
```

The endpoint always requires a token; cookie sessions are not accepted. A token with only the `read` scope can't use `create_share_link`.

::: callout note "Clients that only launch local programs"
Stash doesn't have a stdio mode, only HTTP. If your client can only start a local command, a generic stdio-to-HTTP bridge such as the community `mcp-remote` package can connect it to the URL above. That isn't something Stash tests or supports.
:::

## Good practice

- **Least privilege.** Use a read-only token, restricted to the folders the assistant needs.
- **Keep sensitive folders out of reach.** A [`.stash-noai`](../guides/ignore-rules.md#keeping-folders-away-from-the-ai) folder is excluded from `ask`, and a path restriction keeps everything else out of `search_files` and `read_file`.
- **One token per tool.** If you stop using something, revoke its token in the admin page.
- **Remember the data leaves Stash.** What an assistant reads is sent to whichever model provider that assistant uses. Don't connect folders you wouldn't want it to read.
