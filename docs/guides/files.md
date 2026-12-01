---
title: "Files and folders"
description: "Browse, preview, upload, move, download and recover files."
---

# Files and folders

![File browser in dark mode](../../screenshots/browse-dark.png)

## Browsing

Each configured folder is a **drive** in the sidebar. Open one to see its contents in a **list** or **grid** (the toggle is at the top right). Click the column headers or use the sort menu to order by name, modified date or size, and use the filter menu to narrow what is shown. Folders always list first.

Folders with tens of thousands of entries stay smooth because the list is virtualised and loaded in pages. The breadcrumb above the list shows where you are; click any part to jump back up.

**Recent** (in the sidebar) lists files changed lately across all your drives.

## Selecting and moving things

- Click a row to select it, hold Shift or Ctrl/⌘ to select several, or tick the checkboxes.
- Drag selected items onto a folder to move them.
- Open the row's `⋮` menu (or right-click) for **Preview**, **Download**, **Rename**, **Move**, **Copy**, **Share** and **Delete**.
- **Move** and **Copy** open a folder picker so you can choose a destination without dragging.

Nothing is silently overwritten. **Moving** onto a name that already exists in the destination is refused with an error. **Copying**, **uploading** and **restoring from the trash** pick a new unique name instead (for example `report copy.pdf`).

## Keyboard shortcuts

Press `?` in the browser at any time to see this list.

| Key | Action |
|---|---|
| `/` | Focus the search box |
| `↑` `↓` (and `←` `→` in grid view) | Move the selection |
| `Space` | Select or deselect the current row |
| `Enter` | Open |
| `P` | Preview |
| `Ctrl`/`⌘` + `A` | Select all |
| `Shift` + `N` | New folder |
| `F2` | Rename |
| `Delete` | Move to trash |
| `Esc` | Clear the selection or close a dialog |
| `?` | Show the shortcut help |

## Previewing

Select a file and press `P`, or click it. Stash previews:

- **Images**
- **Video and audio**, with seeking (Stash supports HTTP range requests)
- **PDFs**
- **Markdown**, rendered
- **Text and source code**, with syntax highlighting
- **Word, Excel and PowerPoint files**, as their extracted text

Image thumbnails are generated on demand and cached. Video poster frames need `ffmpeg` installed (the container image includes it).

## Uploading

Click **Upload**, or drag files or whole folders into the browser window.

- Uploads are **chunked and resumable** (8 MB at a time). If the connection drops, the upload carries on from where it stopped, and large files don't need to fit in memory or in a proxy's body limit.
- A progress panel shows each transfer and lets you cancel it.
- Folder uploads keep the folder structure.
- Files are written to a temporary name and renamed into place only when complete, so a half-finished upload is never visible as a real file.

You need write access to the folder. Drives mounted read-only, and folders you only have read access to, don't show the upload button.

## Downloading

Download a single file from its menu. Download a **folder or a multi-selection** and Stash streams a zip archive to you without building it on disk first, so even very large folders start downloading immediately.

## Deleting and the trash

Delete moves items to a hidden `.stash-trash` folder inside the same drive, so deleting is never permanent at first and never copies data across disks.

- Open **Trash** in the sidebar to see what you have deleted, **restore** items to where they were, or delete them permanently.
- Items are removed for good after the **retention period**, 30 days by default (`STASH_TRASH_RETENTION_DAYS` or `trash_retention_days` in the config file).
- Emptying the trash is permanent.

## Files changed outside Stash

You can keep using the folder the way you always did: copy files in over the network, run scripts, sync with other tools. Stash watches for changes and also does a full re-scan every 6 hours (configurable). When it sees a file *move* it recognises it, so its shares and index entries follow the file.

## Read-only drives

Mount a drive read-only (`read_only = true` on a root, or `STASH_READ_ONLY=true` for all of them) and Stash will refuse every write: no upload, rename, move, delete or new folder. See [Configuration](../reference/configuration.md).
