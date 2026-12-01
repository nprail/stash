---
title: "Webhooks"
description: "Get an HTTP call whenever files change, shares are used, or indexing finishes."
---

# Webhooks

Webhooks let other systems react to what happens in Stash: start a script when a PDF lands in a folder, post to chat when someone opens a share link, or kick off a backup when indexing finishes.

Because Stash watches the filesystem, webhooks fire for **changes made outside Stash too**. A script, a sync tool or a file copy over the network all trigger them.

## Create one

As an admin, open **Admin → Webhooks → Add webhook** and enter:

- the **URL** to call (`http://` or `https://`),
- which **events** to send (leave empty for all),
- optionally a **path prefix** (for example `/NAS/Contracts`) and/or a **glob** (for example `*.pdf`) to narrow it down.

Stash shows the **signing secret** (it starts with `whsec_`) **once**. Copy it now; you need it to verify requests.

Use the **Test** button on a webhook to deliver a `ping` event and check your receiver works.

## Events

| Event | Fired when |
|---|---|
| `file.created` | A file or folder appears |
| `file.updated` | A file's content changes |
| `file.moved` | A file or folder is renamed or moved (`old_path` says from where) |
| `file.deleted` | A file or folder is removed |
| `share.created` | A share link is created |
| `share.accessed` | Someone opens a share link |
| `index.completed` | The indexing queue has drained |
| `ping` | You pressed **Test** |

A path prefix or glob matches the event's `path` **or** its `old_path`, so a move out of a watched folder still notifies you.

## The request

Stash sends a `POST` with a JSON body:

```json
{
  "id": "k3v8Qm2x",
  "event": "file.created",
  "at": 1796135874,
  "drive": "NAS",
  "path": "/NAS/Contracts/Hartley-roof-quote.pdf",
  "old_path": null,
  "is_dir": false,
  "size": 1066,
  "data": {}
}
```

`at` is a Unix timestamp in seconds. `data` carries extras for some events: `index.completed` has `processed`, `share.created` has `mode`, `token_prefix` and `expires_at`, and `share.accessed` has `mode` and `ip`.

Headers on every delivery:

| Header | Value |
|---|---|
| `Content-Type` | `application/json` |
| `User-Agent` | `Stash-Webhook/1` |
| `X-Stash-Event` | The event name |
| `X-Stash-Delivery` | The delivery id |
| `X-Stash-Timestamp` | When it was sent (Unix seconds) |
| `X-Stash-Signature` | `sha256=` followed by the hex HMAC-SHA256 of the **raw request body** using your secret |

## Verify the signature

Always check the signature, so you know a request really came from your Stash. Compute the HMAC over the **exact bytes** you received (before any JSON parsing) and compare in constant time.

::: tabs
== tab "Python" icon:code
```python
import hashlib, hmac

def verify(secret: str, body: bytes, header: str) -> bool:
    expected = "sha256=" + hmac.new(secret.encode(), body, hashlib.sha256).hexdigest()
    return hmac.compare_digest(expected, header)
```

== tab "Node.js" icon:braces
```js
import { createHmac, timingSafeEqual } from 'node:crypto'

export function verify(secret, rawBody, header) {
  const expected = 'sha256=' + createHmac('sha256', secret).update(rawBody).digest('hex')
  const a = Buffer.from(expected), b = Buffer.from(header ?? '')
  return a.length === b.length && timingSafeEqual(a, b)
}
```

== tab "Shell" icon:terminal
```bash
printf '%s' "$BODY" | openssl dgst -sha256 -hmac "$SECRET" -hex | sed 's/^.* /sha256=/'
```
:::

## Delivery and retries

- Your endpoint must reply with a **2xx status within 10 seconds**. Anything else counts as a failure.
- Failed deliveries are **retried with increasing delays**: after 5 seconds, 30 seconds, 2 minutes, 10 minutes and 1 hour. After the sixth failed attempt the delivery is marked failed.
- Deliveries are saved before they are sent, so a restart doesn't lose pending events.
- Each webhook shows a health state (healthy, failing, pending) and a **Log** of deliveries with the status, attempts, response code and last error. You can **Retry** any delivery from the log.
- Events can arrive more than once or slightly out of order after a retry. Use the delivery `id` to de-duplicate if that matters.

## Tips

- Keep the receiver fast: acknowledge immediately and do the work in the background.
- Scope webhooks tightly with a prefix or glob so a busy folder doesn't flood your endpoint.
- Treat the secret like a password. To change it, delete the webhook and create a new one.
- Webhook management (create, edit, delete, test, retry) needs a signed-in admin session. See the [REST API](rest-api.md) for how authentication works.
