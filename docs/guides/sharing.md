---
title: "Sharing"
description: "Share with other people on your server, or with anyone through a link, including upload-only dropboxes."
---

# Sharing

There are two ways to share. **Sharing with people** gives someone who already has an account on your server access to a file or folder. A **share link** gives it to anyone, no account needed. Open the `⋮` menu on an item and choose **Share** for either.

## Share with people on this server

Choose a person, choose **Can view** or **Can edit**, and click **Share**. They find it under **Shared with me** in the sidebar (and in the iOS app), and can open it, and edit it in the [document editor](editor.md) if you gave them edit access. You can change someone's access or remove them at any time, and they can leave a share themselves.

- **It works like any other permission.** Search, previews, downloads, zip downloads, [Ask](ask.md), the API and MCP all treat a share like an access grant on that path, so people only ever find what was shared with them, even through search.
- **You can only share what you have yourself**, and only up to your own level: someone with read access can't hand out edit access. Things you only hold because someone shared them with you can't be passed on, so shares never chain.
- **A share stops working when the sharer loses that access** (an admin removes it, or the account is disabled) and starts again if they get it back. If an admin gives you an explicit **no access** on the same path, that wins over a share.
- **Shares follow the path.** If the shared folder is renamed or moved, the share no longer points at it. Share it again from its new place.
- Administrators already see everything, so there's nothing to share with them. Everyone on the server can pick anyone else's name from a list, so only use this on a server whose users you trust with that.

## Share with a link

A **share link** gives someone access to one file or folder without giving them an account. The link carries a long random token, and you can add a password, an expiry date and a download limit, and revoke it whenever you like.

## Create a link

In the same **Share** dialog, turn on **Anyone with the link**, then choose:

| Option | What it does |
|---|---|
| **Mode: view** | Visitors can look at, preview and download the file, or browse and download from the folder (including as a zip). |
| **Mode: upload only** | A **dropbox**. Folders only. Visitors can send files *into* the folder but cannot see what is already there. Great for collecting documents. |
| **Password** | Visitors must enter it before they see anything. |
| **Expires** | The link stops working after the number of days you choose. |
| **Download limit** | The link stops working after that many downloads. With a limit set, *every* fetch of the file counts, previews and partial (range) requests included, and once it is used up the link stops listing and serving thumbnails too. |

The link has the form `https://your-stash/s/<token>`. Set [`STASH_BASE_URL`](../reference/configuration.md) so links use the address people really reach Stash at.

You need **read** access to share a file or folder as a view link, and **write** access to create an upload-only link. Changing a link later is held to the same rule: you cannot switch a view link to upload-only unless you have write access to that folder.

A link never carries more access than the person who made it. If a folder you may read contains a subfolder you are **denied**, the link, its zip download and its thumbnails leave that subfolder out. If you lose access to the shared folder, are disabled, or are deleted, the link stops working (deleting a user removes their links).

## What visitors see

Visitors open the link in a browser, with no sign-in. A view link shows a clean page for the file, or a folder they can browse, preview and download from. They can never go above the folder you shared. An upload-only link shows just a place to drop files.

## Managing links

**Shared links** in the sidebar lists everything you have shared, with:

- the mode, and whether there's a password (you only ever see your own links; admins see everyone's),
- when it expires,
- how many times it has been viewed and downloaded (with the limit, if any),
- a button to copy the link and one to **revoke** it.

Revoking is immediate and cannot be undone; create a new link if you change your mind.

## How safe is it

- Tokens are 22 random characters, about 131 bits, so they cannot be guessed. They are never reused.
- Share passwords are stored hashed with argon2id.
- Public share endpoints are rate limited, and failed password attempts are recorded.
- A share can only ever reach inside the file or folder it points at; attempts to climb out with `..` are rejected.
- Visitor activity is in the [audit log](../reference/security.md#audit-log) (`share.access`, `share.download`, `share.upload`, `share.auth_failed`), and you can also receive a [webhook](../integrations/webhooks.md) when a link is created or opened.

::: callout warning "A link is a key"
Anyone who has the link (and the password, if set) gets in. Treat links like passwords: prefer an expiry, add a password for anything sensitive, and revoke links you no longer need.
:::
