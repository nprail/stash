---
title: "Security"
description: "How Stash protects your files and accounts, and what it does not protect against."
---

# Security

This page describes what Stash does, so you can judge whether it fits how you plan to use it. Stash is pre-1.0 and has not had an independent security audit. If you expose it to the internet, put it behind HTTPS (see [reverse proxies](../getting-started/reverse-proxy.md)), keep it updated and use strong passwords.

## Accounts and sessions

- Passwords are hashed with **argon2id**. They are never stored or logged in plain text.
- **Optional two-factor authentication** per account: a TOTP authenticator app and/or **passkeys**. Admins can reset it for someone who loses their device, which removes the authenticator and every passkey and signs that user out everywhere.
- **Passkeys (WebAuthn)** can be the only thing needed to sign in, or the second step after a password. Stash only accepts passkeys that verified the person (PIN, fingerprint or face) and checks the challenge, the site's origin and the signature on every use. It stores only the public key, never a secret. A signature counter that goes backwards (a cloned key) is refused. Adding or removing a passkey asks for the password again.
- **Sharing with people** is a path grant with guard rails: you can only share what you have yourself and only up to your own level, a share can't be passed on, it stops when the sharer loses the access or is disabled, and an admin's explicit "no access" beats it.
- **The document editor never passes file HTML through.** A file is converted to a small internal model and the editor's HTML is regenerated from it (and again on save), with only a fixed set of tags and `http`, `https`, `mailto` and relative links allowed. Scripts, event handlers and `javascript:` links in a document, Markdown file or editor request never reach a page or a file. Saves refuse to overwrite a file that changed after it was opened.
- **Browser sign-in for native apps** uses a 60-second, single-use code bound to a PKCE challenge, with an explicit confirmation step, so a different app on the device cannot redeem a code it intercepts.
- **Refresh tokens** for apps: 15-minute access tokens and single-use, rotating 30-day refresh tokens (90 days at most per sign-in). Reusing a spent refresh token revokes the whole sign-in. Only hashes are stored.
- Sign-in is **rate limited**: 8 failed attempts per user and address per 5 minutes, 40 per address per 5 minutes. Behind a reverse proxy, [tell Stash which proxy to trust](../getting-started/reverse-proxy.md#tell-stash-which-proxy-to-trust) so these limits and the audit log use the real client address. The forwarded address is believed only from the proxies you list. Unknown usernames take the same time as wrong passwords, so sign-in doesn't reveal which accounts exist.
- Browser sessions use an **HTTP-only, SameSite=Strict** cookie and expire after 30 days. Session identifiers are stored hashed.
- **CSRF protection**: every state-changing request from a browser needs a per-session token.
- **No cross-origin access**: Stash sets no CORS headers, so other websites can't call its API from a visitor's browser.

## Access control

- Access is granted per **folder** with `read`, `write` or `none`, inherited down the tree, with the most specific rule winning. See [Users and permissions](../guides/users.md).
- The same rules apply to browsing, downloads, search, [Ask](../guides/ask.md), the API and MCP. Search and AI results are filtered to what the person can read.
- **API tokens** are stored only as hashes, can be limited to read-only and to specific folders, and can be revoked at any time. Their effective access never exceeds that of the account that created them.

## Your files

- **Root jail on every operation.** All paths are resolved to their canonical form and checked to be inside a configured root. `..` tricks and absolute paths are rejected.
- **Symlinks are followed only when they stay inside a root.** A link pointing outside your data folder is not followed.
- **Writes are atomic.** Uploads are written to a temporary name and renamed into place, so you never see a half-written file.
- **Read-only mode** per drive (or for all) makes Stash refuse every write.
- **Deletes go to the trash first**, not straight to oblivion.
- User-provided HTML, SVG and every other document-like or unrecognised type (including XML flavours such as `.rss`, `.atom` and `.mathml`) are served with a **sandboxing content-security policy**, so a hostile file can't run scripts in Stash's origin. Only plain images, audio, video, PDF and text are exempt.
- **Denied subfolders stay denied inside bulk actions.** Zip download, folder copy and move, and share links all skip anything the person may not read, even when they can read the folder above it.
- **Delete, rename and move act on the entry you named.** A symlink is trashed, renamed or moved itself, never the file it points at.

## Share links

- Tokens are 22 random characters, about **131 bits**, so they can't be guessed.
- Optional passwords are stored hashed (argon2id); links can expire and can have a download limit; you can revoke them instantly.
- Public share endpoints are rate limited, and a share can never reach outside the file or folder it points at, or beyond what its creator may read.
- A link's token is its only credential, so listing a folder's links shows only your own (admins see all), and revoking needs a write-scoped token.
- Starting two-factor setup is refused while 2FA is already on, so a stolen session cannot swap the secret. Turning it off needs the password, as does adding or removing a passkey.

## Untrusted documents

Reading text out of PDFs, Office files and images is a classic source of crashes and exploits, so Stash does it in a **separate worker process** with limits on CPU time, memory and output size and a hard wall-clock timeout. If a malformed file crashes or hangs the worker, only that file's text extraction fails. The server carries on. OCR (Tesseract and poppler) runs as children of that worker and is stopped with it on a timeout.

## Web hardening

Responses carry a strict **Content-Security-Policy** (scripts only from Stash itself), `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`, `X-Frame-Options: SAMEORIGIN`, and a `Permissions-Policy` that disables camera, microphone and location.

## Privacy

- **No telemetry, no analytics, no accounts with us.** Stash makes no network calls on its own except those described below.
- **Embeddings run locally.** The only download is the search model, once, from huggingface.co. No data about your files or usage is sent.
- **Ask** talks to the AI provider **you** configure. With **local only** on (the default) it refuses providers outside your network. If you turn it off and use a cloud provider, excerpts from the files matching a question are sent to that provider, and the UI says so on every answer.
- Folders marked [`.stash-noai`](../guides/ignore-rules.md#keeping-folders-away-from-the-ai) are never embedded or sent to a model.
- **Webhooks** call the URLs you give them (admin only).

## Audit log

**Admin → Audit log** records who did what, from which address and when: sign-ins (successful and failed), logouts, file writes, uploads, downloads of archives, renames, moves, copies, deletes and restores, share creation, access, downloads and revocation, token and webhook changes, user and permission changes (including two-factor resets), settings changes, index actions and Ask questions.

## What is not covered

Know these before you rely on Stash:

- **No built-in HTTPS.** Without a reverse proxy, passwords and files cross your network in clear text.
- **Trusting a proxy range is a choice.** A broad `STASH_TRUSTED_PROXIES` such as `private` lets any device in that range claim an arbitrary address in the audit log and sidestep the per-address sign-in limit. Prefer the proxy's exact address.
- **No encryption at rest.** The database (including two-factor secrets and passkey public keys) is a normal file in the config folder. Use disk or volume encryption if that matters.
- **Admins see everything.** An admin account can read every file in every drive and use any token. Give admin rights sparingly.
- **MCP and the API are as private as the token.** Anyone holding a token has its access. Restrict tokens to read-only and to specific folders.
- **Local-only mode covers Ask.** It controls where Stash sends excerpts for answers. It can't control what an external AI client does with files you let it read through MCP.
- **No malware scanning** of uploaded files.

## Reporting a problem

If you find a security issue, please report it privately through [GitHub security advisories](https://github.com/nprail/stash/security/advisories/new) rather than a public issue.
