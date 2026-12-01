---
title: "Users and permissions"
description: "Accounts, roles, per-folder access, two-factor authentication and sessions."
---

# Users and permissions

## Roles

| Role | Can do |
|---|---|
| **admin** | Everything: sees every drive, and manages users, settings, API tokens, webhooks and the audit log. The first account you create is an admin. |
| **user** | Sees only the folders they have been granted. Can share what they can read and manage their own password and two-factor settings. |
| **guest** | Not an account. This is simply a visitor using a [share link](sharing.md). |

## Adding users

As an admin, open **Admin → Users**, create the account with a name, a password (at least 8 characters) and a role, then give them access to folders. A new `user` has **no access to anything** until you grant it.

You can also create accounts on the command line, which is handy for scripting or recovery:

```bash
stash user add alice --role user          # prints a generated password
stash user add bob --password 'a-long-passphrase'
stash user passwd alice                   # reset a password
stash user list
```

In Docker, prefix with `docker compose exec stash`.

## Per-folder access

Access is granted per **drive and folder path**, at one of three levels:

| Level | Meaning |
|---|---|
| **read** | Browse, preview, download, search |
| **write** | Everything in read, plus upload, rename, move, delete and create folders |
| **none** | Explicitly no access, used to carve an exception out of a wider grant |

Rules to know:

- **Grants apply down the tree.** Granting `read` on `/Photos` gives read on every folder under it.
- **The most specific grant wins.** A `write` grant on `/Photos/Family` overrides a `read` grant on `/Photos`, and a `none` on `/Photos/Private` hides that subtree even though `/Photos` is readable.
- **Parents appear as stepping stones.** If someone only has access to `/Documents/Taxes`, they still see `Documents` in the list, but only to navigate down; its other contents stay hidden.
- Grants work by **path**, so they cover files created outside Stash too.
- Search, [Ask](ask.md), the API and MCP all use the same checks. Nobody gets results from files they cannot read.
- Admins can disable an account without deleting it; disabled users cannot sign in.

## Two-factor authentication

Anyone can add a time-based one-time password (TOTP) from their **account menu**: scan the QR code with an authenticator app, enter the six-digit code to confirm, and sign-in then asks for a code. They can turn it off again from the same place. Accounts with it on show a **2FA** badge in **Admin → Users**.

### When someone loses their authenticator

An admin can switch two-factor off for them: open **Admin → Users**, click **Reset 2FA** on their row and confirm. Stash then:

- turns two-factor off for that account (they can enrol again from their account menu),
- signs them out everywhere, in case the lost device was stolen,
- records the reset in the [audit log](../reference/security.md#audit-log) as `user.totp_reset`.

Only do this once you are sure the request really comes from the account's owner, since it removes their second factor.

If the **only admin** is locked out, so nobody can use the web app, reset it on the server's command line instead:

```bash
stash user reset-2fa alice
# in Docker:  docker compose exec stash stash user reset-2fa alice
```

## Sessions and sign-in protection

- Browser sessions last **30 days** and are stored in an HTTP-only, SameSite-strict cookie (marked `Secure` when you [enable it for HTTPS](../getting-started/reverse-proxy.md)).
- Every state-changing request from a browser carries a CSRF token.
- Sign-in is **rate limited**: 8 failed attempts per user and address per 5 minutes, and 40 per address per 5 minutes.
- Passwords are hashed with argon2id.

## API tokens

For scripts and agents, create a token instead of using a password. Admins do this in **Admin → API and MCP**, choosing:

- a **name**,
- **scopes**: `read`, and optionally `write`,
- optional **path restrictions** to limit a token to certain folders.

A token acts as the admin who created it, narrowed by its scopes and paths (so a read-only, single-folder token can only read that folder). The token value is shown **once**; Stash stores only a hash. Revoke a token at any time. See the [REST API](../integrations/rest-api.md) and [MCP](../integrations/mcp.md) pages.
