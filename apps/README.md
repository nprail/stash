# Apps

Native clients for a Stash server. Each one talks to the same documented [REST API](../docs/integrations/rest-api.md) as the web app, and signs in with the same access and refresh tokens.

| App | Folder | Status |
|---|---|---|
| iPhone and iPad | [`ios/`](ios/README.md) | Built (SwiftUI, Xcode 16+) |
| Android | `android/` | Not started |
| macOS | `macos/` | Not started |

Each app lives in its own folder with its own README and build instructions, and nothing under `apps/` is needed to build or run the server.
