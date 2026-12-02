# Stash for iOS

A native SwiftUI app for iPhone and iPad. It talks to your own Stash server over the same documented API as the web app. Nothing goes through anyone else's servers.

- **Browse** your drives and folders, with thumbnails, sorting and pull to refresh.
- **Search** by name, content, meaning and OCR text, with highlighted matches and file-type scopes.
- **Open files in the app:** PDFs, zoomable images, text and code (with find), Markdown, CSV/TSV tables, and streamed audio and video. Office files and the rest use Quick Look.
- **Edit documents:** Word (.docx), Markdown and plain text open in a rich text editor (the same one the web app uses, hosted in a web view), and **New Document** in the + menu creates one.
- **Upload** photos, videos and files from the + menu.
- **Manage**: new folder, rename, move, trash (swipe or long-press).
- **Share with people** on your server, as viewer or editor, and a **Shared with Me** screen.
- **Share**: create a link with an expiry and optional password (or an upload-only link for a folder), or share the file itself with the system share sheet. See and revoke links, restore from the trash.
- **Passkeys and any other web sign-in** through a secure browser sheet (**Sign in with a Passkey…**), with no entitlements or paid developer account needed.
- **iPad:** sidebar navigation, a thumbnail grid, readable form widths and keyboard shortcuts.
- **Signs in once.** It uses short-lived access tokens and rotating refresh tokens (see the [REST API docs](../../docs/integrations/rest-api.md#refresh-tokens-for-apps)), stored in the iOS Keychain. Changing your password or signing out elsewhere ends the app's session.

Design: SwiftUI with standard iOS 18 components (large titles, tab bar, swipe actions, context menus, Quick Look, share sheet, light and dark mode, Dynamic Type), tinted with Stash's brand blue and logo mark so it looks at home next to the web app.

## Build and run

You need a Mac with Xcode 16 or newer. The Xcode project is in the repo, so there is nothing to install or generate:

```bash
open apps/ios/Stash.xcodeproj
```

The project is set up for the maintainer's team (eventOne, bundle ID `io.nprail.stash`). **If you build it yourself, change both** under **Signing & Capabilities**: pick your own team and a bundle ID that is unique to you. Then pick the **Stash** target (a free Apple ID works for your own device, with a 7-day signing limit), choose a device or simulator and press Run. **The app must be signed** to keep you signed in: an unsigned build has no Keychain access.

On the sign-in screen enter your server's address (`nas.local:8080`, or `https://files.example.com`), your username and password, and a code if you use an authenticator app.

## Notes and limits

- **HTTP is allowed.** Home servers are often plain `http://`, so App Transport Security is relaxed. Prefer HTTPS if the server is reachable from outside your home.
- **Passkeys:** sign in through the browser sheet (see above); it needs the server on HTTPS. Add passkeys to your account from the web app. Typing a password with an authenticator code also works.
- **Uploads run while the app is open.** There is no background upload, camera-roll auto-backup, offline cache or sync yet.
- Needs iOS 18 or newer.

## Layout

```
apps/ios/
  Stash.xcodeproj        the Xcode project (one target, no dependencies)
  Stash/
    App/                 app entry point
    Core/                API client, token session (single-flight refresh), Keychain, models, theme
    Views/               login, files, search, recent, account, shares, trash
    Assets.xcassets/     app icon
```
