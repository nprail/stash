---
title: "Ignore rules and AI opt-out"
description: "Hide files from Stash with .stashignore, and keep folders away from the AI with .stash-noai."
---

# Ignore rules and AI opt-out

## Files Stash ignores automatically

Stash skips operating-system and NAS housekeeping files so they never clutter your drives or your search results:

- `.DS_Store`, `.localized`, `.Spotlight-V100`, `.fseventsd`, `.TemporaryItems`, `.Trash*`, `Thumbs.db`, `lost+found`
- Synology: `@eaDir`, `#recycle`, `@Recycle`, `@tmp`, `#snapshot`, `@Recently-Snapshot`, `.SynologyWorkingDirectory`, `@SynoEAStream`
- Stash's own `.stash-trash` folder and `.stash-tmp*` upload scratch files

Ignored items do not appear in listings and are never indexed.

## `.stashignore`

To hide more, put a file called `.stashignore` in any folder. It uses **gitignore syntax** and applies to that folder and everything beneath it:

```gitignore
# hide build output and caches
node_modules/
*.tmp
__pycache__/

# a specific subfolder
/scratch/

# but keep one file
!important.tmp
```

Stash picks up changes to the file on the next scan or when the folder changes. Ignored items are invisible in listings and search for everyone, including admins.

## Keeping folders away from the AI

Drop an empty file named `.stash-noai` into a folder to exclude that folder **and everything under it** from AI features:

```bash
touch /mnt/nas/data/Private/.stash-noai
```

For files under a `.stash-noai` folder:

- they are **never embedded**, so semantic search won't surface them by meaning,
- they are **never used as context** for [Ask](ask.md) and never sent to any model,
- they **are still** browsable, listed by name and found by exact keyword search, so you keep using them normally.

This is the way to protect taxes, medical records or anything else you would not want a language model to see, even a local one. Create the marker on disk (it's an ordinary file, so any tool that can create a file will do).
