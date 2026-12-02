---
title: "Editing documents"
description: "Write and edit Word (.docx), Markdown and plain text files in Stash, on the web and in the iOS app."
---

# Editing documents

Stash has a built-in rich text editor for three kinds of file, on the web and in the [iOS app](../integrations/ios.md):

| File | What you get |
|---|---|
| **Word** (`.docx`) | Headings, bold, italic, underline, strikethrough, links, bulleted and numbered lists, quotes, code, tables and dividers. Opens in Word, Pages and Google Docs. |
| **Markdown** (`.md`) | The same toolbar, shown formatted. Saved as standard Markdown. |
| **Plain text** (`.txt`) | A simple editor with undo and redo. Text files have no formatting, so that's all it offers. |

It's for writing and light editing, not a full word processor: there are no page layouts, comments, images or fonts.

## Open or create

- **Edit** an existing file from its context menu, or the **Edit** button in its preview. You need write access to edit; with view-only access you can still open it to read (it says *View only*).
- **New document** (next to *New folder*, or in the iOS **+** menu) creates a blank Word, Markdown or text file and opens it.

## Saving

Press **Save** (or ⌘S / Ctrl+S). Stash tells you when you have unsaved changes, and warns before you leave with them. Saving writes the file in place, like an upload, so search and other devices see the new version straight away.

**If someone else changes the file while you're editing,** saving doesn't silently overwrite theirs. You choose to **overwrite**, **save a copy** next to it ("name (edited).docx"), or keep editing. It's a safety net for the occasional clash, not live co-editing: two people editing at once should each save a copy or take turns.

## What the editor can't keep

The editor only holds the formatting above. When you open a Word document that has something else in it, Stash says so up front, for example: images, drawings and text boxes, headers and footers, footnotes, comments, tracked changes, merged table cells, or custom fonts, sizes and colours. **Saving would drop those**, so the first save asks whether to overwrite the original or **save a copy** and leave it untouched. Documents created in Stash round-trip cleanly.

Markdown is rewritten in a consistent style when saved (line wraps may change, list markers are normalized). Raw HTML inside a Markdown file is shown as text, and Stash warns about it.

## Limits

Up to **25 MB** for Word documents and **5 MB** for Markdown and text. Text files should be UTF-8; anything else is converted with a warning.

## For developers

The editor is backed by three API calls: `GET /docs/open`, `PUT /docs/save` and `POST /docs/new`. They convert between the file and clean HTML, so anything that can send HTML can edit documents. See the [REST API](../integrations/rest-api.md#documents).
