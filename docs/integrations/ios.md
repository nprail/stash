---
title: "iPhone and iPad app"
description: "A native iOS app for browsing, searching, previewing, uploading and sharing from your own Stash server."
---

# iPhone and iPad app

Stash has a native SwiftUI app for iPhone and iPad that talks to your own server. You build it yourself with Xcode, as there is no App Store release yet. The source is in the [`apps/ios/` folder](https://github.com/nprail/stash/tree/main/apps/ios).

## What it does

- **Browse** drives and folders with thumbnails, sorting and pull to refresh.
- **Search** by name, content, meaning and text inside photos and scans, with highlighted matches.
- **Open files in the app:** PDFs (PDFKit), images (pinch and double-tap to zoom), plain text and code (with find and text selection), Markdown, CSV and TSV (as a scrollable table with a pinned header), and audio and video (streamed). Everything else, such as Office files, falls back to Quick Look. Share any file from the viewer.
- **Upload** photos, videos and files, create folders, rename, move and delete to the trash.
- **Edit documents** (Word, Markdown and plain text) in a built-in rich text editor, and create new ones from the **+** menu. See [Editing documents](../guides/editor.md).
- **Share with people** on your server (can view or can edit) from the same Share sheet as links, and see everything shared with you under **Shared with Me**.
- **Share** links with an expiry and optional password (or an upload-only link for a folder), share the file itself through the system share sheet, review and revoke links, and restore from the trash.

It follows iOS conventions (large titles, tab bar, swipe actions, context menus, light and dark mode, Dynamic Type) with Stash's blue and logo mark. On **iPad** the tab bar becomes a sidebar (with Shared Links and Trash as their own entries), folders open as a grid of large thumbnails (switchable to a list, on iPhone too), forms keep a readable width, and ⌘⇧N and ⌘U create folders and upload.

## Signing in

Enter the address you use in a browser (`nas.local:8080` or `https://files.example.com`), your username and password, and an authenticator code if your account has one. The app signs in with [refresh tokens](rest-api.md#refresh-tokens-for-apps): a 15-minute access token that renews itself in the background, and a rotating refresh token kept in the iOS Keychain. Signing out in the app revokes it on the server. Changing your password or an admin resetting your 2FA signs the app out.

### Passkeys

Choose **Sign in with a Passkey…** to open your server's own sign-in page in a secure system sheet. Passkeys, a password plus passkey, a password plus authenticator code, anything the web sign-in supports, works there. When you finish, one tap on **Continue to the app** hands the app a one-time code, which it redeems with a PKCE verifier (so another app cannot intercept it). The app never sees your password.

This route needs no Apple Developer Program membership, associated-domains entitlement or per-server setup, which a self-hosted app cannot rely on. The usual passkey rules apply: the server must be reached over **HTTPS** with a host name, and `base_url` must be set to it (see [Passkeys](../guides/users.md#passkeys)). Add passkeys to your account from the web app.

If you prefer typing, the username and password fields still work, with an authenticator code when your account has one.

## Building it

You need a Mac with Xcode 16 or newer. The project has no dependencies and nothing to generate:

```bash
open apps/ios/Stash.xcodeproj
```

The project ships set to the maintainer's team and bundle ID, so under **Signing & Capabilities** change both to your own team and a bundle ID unique to you, then run on a device or simulator. A free Apple ID works for your own device, but the app must be signed or iOS will not let it keep its sign-in. The app needs iOS 18 or newer.

::: callout note "Plain HTTP"
Home servers are often plain `http://`, so the app allows it. Use HTTPS if your server is reachable from outside your home.
:::

## Not there yet

Background uploads and camera-roll backup, offline files, adding passkeys from inside the app, and an Android app. See the [roadmap](../help/roadmap.md).
