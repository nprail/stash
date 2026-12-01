---
title: "Users and permissions"
description: "Accounts, roles, per-folder access, two-factor authentication, passkeys and sessions."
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

Anyone can add a time-based one-time password (TOTP) from their **account menu**: scan the QR code with an authenticator app, enter the six-digit code to confirm, and sign-in then asks for a code. They can turn it off again from the same place. Accounts with it on show a **2FA** badge in **Admin → Users**. [Passkeys](#passkeys) are the other option, and the two can be used together.

## Passkeys

A passkey is a sign-in that lives on a device you own: your phone or laptop (unlocked with a fingerprint, face or PIN), a password manager, or a hardware security key. Add one from your **account menu → Account & security → Passkeys**. Stash asks for your password again before adding or removing one, so a borrowed browser session cannot plant a passkey.

A passkey works in two ways:

- **On its own.** On the sign-in page choose **Sign in with a passkey**. No username or password is needed. Stash requires the passkey to verify you (PIN, fingerprint or face), so one step carries both "something you have" and "something you are or know".
- **As the second step after a password.** Once an account has a passkey, signing in with a password stops there and asks for a second factor: the passkey, or an authenticator code if you also turned on TOTP. Either works.

You can register up to 10 passkeys (for example a laptop, a phone and a spare security key). Keep a second one somewhere safe.

::: callout note "Passkeys need HTTPS"
Browsers only allow passkeys on secure pages: an `https://` address, or `localhost`. Over plain `http://nas.local:8080` the button is hidden and the account page explains why. They also need a host name, not a bare IP address. Behind a reverse proxy, set `base_url` (or `STASH_BASE_URL`) to the address people type, because a passkey is tied to that host name. If you change the host name later, existing passkeys stop working and need re-adding (the password still works, and an admin can reset 2FA if someone is locked out).
:::

Stash supports ES256 passkeys, which covers iCloud Keychain, Google Password Manager, 1Password, Bitwarden, Windows Hello on current hardware and FIDO2 security keys.

### When someone loses their authenticator or passkeys

An admin can switch two-factor off for them: open **Admin → Users**, click **Reset 2FA** on their row and confirm. Stash then:

- turns off the authenticator app **and removes every passkey** on that account (they can enrol again from their account menu). Passkeys count as two-factor, so leaving them in place would keep the password from working,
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
- Apps and scripts that sign in as a person (rather than using a fixed API token) get a short-lived access token and a rotating refresh token. See [Refresh tokens](../integrations/rest-api.md#refresh-tokens-for-apps).
- Changing a password, disabling an account or resetting 2FA ends that person's token sign-ins too.
- Every state-changing request from a browser carries a CSRF token.
- Sign-in is **rate limited**: 8 failed attempts per user and address per 5 minutes, and 40 per address per 5 minutes.
- Passwords are hashed with argon2id.

## API tokens

For scripts and agents, create a token instead of using a password. Admins do this in **Admin → API and MCP**, choosing:

- a **name**,
- **scopes**: `read`, and optionally `write`,
- optional **path restrictions** to limit a token to certain folders.

A token acts as the admin who created it, narrowed by its scopes and paths (so a read-only, single-folder token can only read that folder). The token value is shown **once**; Stash stores only a hash. Revoke a token at any time. See the [REST API](../integrations/rest-api.md) and [MCP](../integrations/mcp.md) pages.
