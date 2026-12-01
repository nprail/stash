---
title: "Sharing"
description: "Share files and folders with people who don't have an account, including upload-only dropboxes."
---

# Sharing

A **share link** gives someone access to one file or folder without giving them an account. The link carries a long random token, and you can add a password, an expiry date and a download limit, and revoke it whenever you like.

## Create a link

Open the `⋮` menu on a file or folder and choose **Share**, then choose:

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
