---
title: "REST API"
description: "Browse, read, write, search and share with Stash's HTTP API, with examples."
---

# REST API

Everything the web app does goes through a documented JSON API under `/api/v1`. Every running server publishes its own **OpenAPI 3.1 spec** at `/api/openapi.json` and interactive docs at `/api/docs`, so the spec always matches the version you are running. The web app's TypeScript types are generated from that same document.

## Authentication

There are two ways to authenticate:

| | Use for | How |
|---|---|---|
| **API token** | Scripts and agents | `Authorization: Bearer stash_…` header. No CSRF token needed. |
| **Access + refresh token** | Apps that sign a person in | `Authorization: Bearer sat_…` header (15 minutes), renewed with a rotating `srt_…` refresh token. See [below](#refresh-tokens-for-apps). |
| **Browser session** | The web app | Sign in with `POST /api/v1/auth/login`, keep the `stash_session` cookie, and send the returned `csrf` value in an `X-CSRF-Token` header on every `POST`, `PUT`, `PATCH` and `DELETE`. |

Create a token in **Admin → API and MCP**: choose a name, `read` and/or `write` scope, and optionally restrict it to certain folders. The value starts with `stash_` and is shown once. A token can do no more than the account that created it, and no more than its scopes and paths allow.

```bash
export STASH=http://localhost:8080
export TOKEN=stash_xxxxxxxx
alias s='curl -s -H "Authorization: Bearer $TOKEN"'

s $STASH/api/v1/drives
```

### Refresh tokens for apps

A fixed API token is right for scripts. An app that signs a *person* in (a desktop or mobile client, say) should not keep their password or a never-expiring secret. Ask for tokens at sign-in instead:

```bash
curl -s $STASH/api/v1/auth/login -H 'Content-Type: application/json' \
  -d '{"name":"alice","password":"…","tokens":true}'
# → {"access_token":"sat_…","token_type":"Bearer","expires_in":900,
#    "refresh_token":"srt_…","refresh_expires_in":2592000}
```

- The **access token** works like a signed-in session for 15 minutes: send it as `Authorization: Bearer sat_…`. It has the person's full access, with no scope or path limits (create an API token for that), and, like a token, cannot change accounts or settings.
- When it expires (or you get `401`), exchange the **refresh token** for a fresh pair:

  ```bash
  curl -s $STASH/api/v1/auth/refresh -H 'Content-Type: application/json' -d '{"refresh_token":"srt_…"}'
  ```

- Refresh tokens are **single use**. Each exchange returns a new refresh token and invalidates the old access and refresh tokens, so always store the newest pair. Presenting an already-used refresh token ends the whole sign-in (every token from that login) and is recorded in the audit log as `token.reuse`: that is how a stolen copy gets cut off. If a response is lost in transit, the client simply signs in again.
- A refresh token lasts 30 days from its last use, and a sign-in can be renewed for at most 90 days before the password is needed again.
- **Native apps without a password field** can use the browser: open `/app-signin?challenge=<base64url SHA-256 of a random verifier>` in a system browser sheet. After the person signs in (any factor, passkeys included) and taps Continue, the page navigates to `stash://auth?code=…`. Redeem it with `POST /api/v1/auth/app-token` and `{"code": "…", "code_verifier": "<the verifier>"}` for a token pair. Codes last 60 seconds and work once (PKCE, as in RFC 7636).
- `POST /api/v1/auth/revoke` with `{"refresh_token":"srt_…"}` signs out. Changing the password, disabling the account or resetting 2FA ends all of a person's token sign-ins.
- If the account needs a second factor, `login` answers `401` with `second_factor_required` (or `totp_required` when TOTP is the only option) and the reply says which are accepted. Send `totp` along with the password for an authenticator code. A passkey as second factor is completed through `/auth/passkeys/login/begin` and `/auth/passkeys/login/finish` using the `ticket` from that reply, passing `"tokens": true` to `finish`; those endpoints speak the browser's [WebAuthn](https://www.w3.org/TR/webauthn-2/) format, so most non-browser clients will want an authenticator code or an API token instead.

::: callout note "Administrative actions need a browser session"
Reading and writing files, searching, asking, creating shares and viewing status all work with a token. Changing users, grants, tokens, passkeys, passwords, webhooks and settings, and pausing or re-indexing, require a signed-in browser session and return `403 session required` for tokens.
:::

## Sharing with people

```bash
s $STASH/api/v1/directory/users                         # who you can share with
curl -s -X POST -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
  -d '{"path":"/Drive/Plans","user":"pete","level":"write"}' $STASH/api/v1/shares/users
s $STASH/api/v1/shares/users                            # {"with_me": […], "by_me": […]}
```

`level` is `read` or `write`. `PATCH /shares/users/{id}` changes it and `DELETE /shares/users/{id}` stops sharing (the owner), or leaves (the recipient). You can only share what you have yourself, not something shared with you. A share counts as an access grant on that path everywhere (`with_me` shows `effective`, which can be lower than `level` if the sharer's own access shrank). See [Sharing](../guides/sharing.md#share-with-people-on-this-server).

## Documents

Edit `.txt`, `.md` and `.docx` files as HTML:

```bash
s "$STASH/api/v1/docs/open?path=/Drive/notes.docx"
# → {"format":"docx","html":"<h1>…</h1><p>…</p>","etag":"…","writable":true,"lossy":false,"warnings":[]}
curl -s -X PUT -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
  -d '{"html":"<p>New text</p>","etag":"<etag from open>"}' "$STASH/api/v1/docs/save?path=/Drive/notes.docx"
```

The HTML is a small, safe subset (paragraphs, `h1`–`h6`, bold, italic, underline, strikethrough, code, links, lists, quotes, code blocks, tables, rules); anything else is dropped. `open` warns in `warnings` when a Word file contains things the editor can't keep. `save` needs the `etag` from `open`, and answers `409 conflict` if the file changed since; send `"force": true` to overwrite or `"copy": true` to save a copy beside it. `POST /docs/new` with `{"path": "…/name.docx"}` creates a blank document (`.txt`, `.md` or `.docx`). See [Editing documents](../guides/editor.md).

## Paths

Paths are **virtual**: `/<Drive>/<folder>/<file>`, where `<Drive>` is a drive name from `GET /api/v1/drives`. Percent-encode them in query strings. `/` lists the drives.

## Browse

```bash
# drives
s $STASH/api/v1/drives

# a folder: sort by name (default), mtime or size
s "$STASH/api/v1/files?path=/NAS/Contracts&sort=mtime&limit=50"

# metadata for one file or folder
s "$STASH/api/v1/files/info?path=/NAS/Home/notes.md"
```

A listing returns `items`, a `total`, and a `next_cursor`. Pass the cursor back as `&cursor=…` to get the next page; paging is stable even in folders with hundreds of thousands of entries.

```json
{
  "path": "/NAS/Contracts",
  "access": "write",
  "total": 3,
  "next_cursor": "WzAsMTc5NjEzNTg3NCwxN10",
  "items": [
    { "id": 16, "name": "Hartley-roof-quote.pdf", "path": "/NAS/Contracts/Hartley-roof-quote.pdf",
      "is_dir": false, "size": 1066, "mtime": 1796135874, "mime": "application/pdf", "ext": "pdf", "access": "write" }
  ]
}
```

## Read and write files

```bash
# download (supports HTTP Range for seeking and resuming)
s "$STASH/api/v1/files/content?path=/NAS/Home/notes.md" -o notes.md
s -H 'Range: bytes=0-99' "$STASH/api/v1/files/content?path=/NAS/Home/notes.md"

# text preview of PDF/Office files, and thumbnails
s "$STASH/api/v1/files/text?path=/NAS/Contracts/Hartley-roof-quote.pdf"
s "$STASH/api/v1/files/thumb?path=/NAS/Photos/beach.jpg" -o thumb.jpg

# a folder, or several, as a streamed zip (repeat path= for each one)
s "$STASH/api/v1/files/zip?path=/NAS/Contracts&path=/NAS/Taxes" -o archive.zip

# create or replace a small file
s -X PUT --data-binary 'hello from the API' "$STASH/api/v1/files/content?path=/NAS/Home/hello.txt"
```

## Organise

All of these take JSON and need a `write` token (or a user with write access):

```bash
H='content-type: application/json'
s -X POST -H "$H" -d '{"path":"/NAS/Home/Reports"}'                          $STASH/api/v1/files/mkdir
s -X POST -H "$H" -d '{"paths":["/NAS/Home/a.txt"],"dest":"/NAS/Home/Reports"}' $STASH/api/v1/files/move
s -X POST -H "$H" -d '{"paths":["/NAS/Home/a.txt"],"dest":"/NAS/Home/Reports"}' $STASH/api/v1/files/copy
s -X POST -H "$H" -d '{"path":"/NAS/Home/Reports/a.txt","name":"b.txt"}'      $STASH/api/v1/files/rename
s -X POST -H "$H" -d '{"paths":["/NAS/Home/Reports/b.txt"]}'                  $STASH/api/v1/files/delete   # to trash
```

`move`, `copy` and `delete` return `{"done": [...], "errors": [...]}` with the outcome for each path. Trash is managed through `GET /api/v1/trash`, `POST /api/v1/trash/restore`, `POST /api/v1/trash/empty` and `DELETE /api/v1/trash/{id}`.

## Large and resumable uploads

For anything bigger than a small file, use the chunked protocol, which is what the web app uses. It survives dropped connections:

```bash
# 1. Start an upload. You get an id and the chunk size the server prefers (8 MiB).
s -X POST -H 'content-type: application/json' \
  -d '{"path":"/NAS/Home/big.bin","size":20}' $STASH/api/v1/uploads
# → {"id":"f2063844…","offset":0,"size":20,"chunk_size":8388608,"done":false}

# 2. Send chunks in order, telling the server where each one starts.
s -X PATCH -H 'Upload-Offset: 0'  --data-binary '0123456789' $STASH/api/v1/uploads/f2063844…
s -X PATCH -H 'Upload-Offset: 10' --data-binary 'abcdefghij' $STASH/api/v1/uploads/f2063844…
# → {"done":true,"path":"/NAS/Home/big.bin", …}

# If interrupted, ask where to resume from:
s $STASH/api/v1/uploads/f2063844…            # → {"offset":10,…}
# Or cancel:
s -X DELETE $STASH/api/v1/uploads/f2063844…
```

The file only appears at its final name once the last chunk arrives. Add `"overwrite": true` to the first request to replace an existing file; otherwise a unique name is chosen.

## Search

```bash
s -G "$STASH/api/v1/search" \
  --data-urlencode 'q=lowest roof quote' \
  -d mode=hybrid -d type=pdf -d limit=10
```

| Parameter | Meaning |
|---|---|
| `q` | The query (required) |
| `mode` | `names`, `content`, or `hybrid` (default; keyword plus semantic) |
| `type` | One or more of `pdf`, `image`, `video`, `audio`, `markdown`, `text`, `document`, `spreadsheet`, `presentation`, `archive`, `code`, comma-separated |
| `ext` | A file extension, e.g. `docx` |
| `folder` | Restrict to a virtual folder, e.g. `/NAS/Documents` |
| `after`, `before` | Date range, e.g. `2025-01-01` |
| `min_size`, `max_size` | Size limits in bytes |
| `limit` | 1 to 100 (default 25) |

Each hit has the file's metadata plus `kind` (`keyword`, `semantic` or `both`), a 0-100 `relevance`, the best-matching `snippet` (an array of `{t, h}` segments where `h` marks highlights), and `loc`, the page, line or sheet. The response also reports `keyword_ms` and `semantic_ms`.

## Ask

```bash
s -N -X POST -H 'content-type: application/json' \
  -d '{"q":"What was the lowest roof quote?","scope":"/NAS/Contracts"}' $STASH/api/v1/ask
```

Returns a Server-Sent Events stream: first the sources, then the answer text as it is generated. It returns `400` if no AI provider is configured. See [Ask your files](../guides/ask.md).

## Shares

```bash
# a view link with a password, 7-day expiry and a download limit
s -X POST -H 'content-type: application/json' \
  -d '{"path":"/NAS/Contracts","mode":"view","password":"s3cret","expires_in_days":7,"max_downloads":20}' \
  $STASH/api/v1/shares
# → {"token":"Zn0JGJ7y6EyHavmBUfdunZ","url_path":"/s/Zn0JGJ7y6EyHavmBUfdunZ","mode":"view","expires_at":…}

# an upload-only dropbox (folders only)
s -X POST -H 'content-type: application/json' -d '{"path":"/NAS/Receipts","mode":"upload"}' $STASH/api/v1/shares
```

The public link is your base URL plus `url_path`. `GET /api/v1/shares` lists them, and `PATCH` and `DELETE /api/v1/shares/{id}` edit or revoke. See [Sharing](../guides/sharing.md).

## Status

```bash
s $STASH/api/v1/index/status     # files, chunks embedded, queue, model in use, progress, load
curl $STASH/health               # {"ok":true,"version":"…"}  (no auth, for health checks)
```

## Errors

Errors are JSON with a stable `error` code and a human-readable `message`, for example `{"error":"bad_request","message":"no AI provider is configured"}`. Typical status codes: `400` bad input, `401` not signed in, `403` not allowed (including "session required"), `404` not found, `409` conflict (such as moving onto an existing name), and `429` rate limited.

## Everything else

The full list of 50-odd operations, with request and response schemas, is in the spec your server serves at `/api/openapi.json`. Point any OpenAPI tool at it, for example to generate a client:

```bash
npx openapi-typescript http://localhost:8080/api/openapi.json -o stash.d.ts
```
