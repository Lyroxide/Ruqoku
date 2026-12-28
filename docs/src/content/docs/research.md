---
title: Research
description: Keeping reference notes, images, PDFs and offline web pages outside the manuscript.
---

Items outside **原稿** (Manuscript) never enter exports (except images placed as [illustrations](../writing/)), count as **Outside manuscript** in statistics, and skip automatic paragraph indentation by default. Images, PDFs and web pages cannot be placed in **原稿**. Project search includes Research (including read-only PDF and saved web page text) unless toggled off.

## Images

Supported formats: **PNG, JPEG, WebP, GIF, BMP, SVG** — up to **50 MB** and **100 megapixels**.

- **File > Import image…** copies files into the project (portable). Dragging onto the tree/pane or pasting an image with **Ctrl+V** in the tree also copies.
- **File > Link image instead of copying…** stores a path reference instead of copying (breaks if moved or opened on another computer). On Windows, links to network shares or device paths are never opened automatically; click **Locate…** to trust the file for the current session, or import a copy instead.
- **Viewer:** **Ctrl++** / **Ctrl+-** (or wheel) zooms, **Ctrl+0** / **Fit** fits without upscaling, **Actual size** shows 1:1 pixels, **Rotate left/right** rotates view-only (unsaved), **Open in system viewer** opens in your OS app (requires a supported file extension). Images over 24 MP render reduced with a banner linking to the system viewer.
- **Missing or broken links:** Use **Locate…** to relink (undo via tree **Ctrl+Z**) or **Read again** after restoring the file. Symbolic links inside the project are not followed.

## PDFs

**File > Import PDF…**, drag/drop or **Ctrl+V** in the tree copies PDFs into the project (up to **100 MB** and **5,000 pages**; password-protected PDFs are not supported).

- **Navigation and search:** **Page Up** / **Page Down** or toolbar arrows turn pages; type a 1-based physical page number (half- or full-width digits) to jump. **Ctrl++** / **Ctrl+-** / **Ctrl+0** zooms. **Ctrl+F** searches embedded text (**Enter** / **F3** next, **Shift+Enter** / **Shift+F3** previous).
- **Text extraction:** Drag or double-click-drag to select and **Ctrl+C** to copy. Wrapped lines on the same page join automatically (keeping spaces between Latin words). Pages whose text cannot be extracted are skipped without blocking other pages. Image-only scans display normally but have no searchable text.

## Offline web pages

**File > Add web page…** (bare hostnames default to `https://`), or copy `http://`/`https://` URLs (one per line) and press **Ctrl+V** in the tree.

Ruqoku fetches in reader mode — keeping main prose (including prose inside forms), headings, lists, tables, links and images while dropping scripts, navigation and sidebars.

| Limit | Behaviour |
|---|---|
| 15 MB download | Reads first 15 MB |
| 60 MB converted | Refuses to save |
| 200 images | Skips images past 200 |
| 10 MB or 100 MP per image | Skips that image |
| 100 MB total images | Skips further images |
| 30 s total capture / 5 redirects | Stops capture; rejects non-`http`/`https` redirects |

- Pages with too little extractable text (such as script-rendered apps) save as a **bookmark** with a **Notes** field (editing the first memo).
- **Reading:** Saved copies make zero network requests. **Ctrl++** / **Ctrl+-** / **Ctrl+0** scales text, **Ctrl+F** finds (**Enter**/**F3** or macOS **Command+G**), clicking or pressing **Enter** on a link opens `http`/`https` URLs in your browser.
- **Capture again:** Asks before replacing a readable copy; if the new capture yields only a bookmark, the existing copy is kept.

See [Privacy](../privacy/) for request headers and network details.
