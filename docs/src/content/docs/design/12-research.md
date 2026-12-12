---
title: "12. Research"
---

*Requirements prefixed `RS`. Milestone M4.*

Research items live under Research or a custom root and open in any pane, so reference material can sit beside the manuscript.

## 12.1 Text notes

Ordinary `text` and `folder` items outside Manuscript. They use the same editor (with paragraph indentation off by default), are searchable, can carry snapshots, and are never exported or counted toward the manuscript.

## 12.2 Images

- **RS-1** Supported formats: PNG, JPEG, WebP, GIF (first frame), BMP and SVG.
- **RS-2** Images are added by dropping files on the tree or a pane, by "Import image…", or by pasting an image from the clipboard while the tree has focus. The file is **copied into the project** by default; "Link instead of copy" keeps only a path, and a missing linked file shows a placeholder with a "Locate…" action.
- **RS-3** The image viewer offers fit to pane (default), actual size, zoom by wheel or pinch around the pointer, pan by drag, and rotate in 90° steps (view only).
- **RS-4** An image item has a synopsis and notes like any other item, and its card shows the picture.
- **RS-5** Limits are set on the decoded picture, not only on the file, because a small file can expand to an enormous bitmap. A file over 50 MB, or a picture of more than 100 megapixels, is refused with an explanation. A picture of more than 24 megapixels is decoded at reduced resolution for display, with a note in the viewer and an "Open in system viewer" action for the original. The picture's dimensions are read from the file header before any decoding. One image is decoded at a time; decoded images are released when their pane closes; card thumbnails are generated once and cached in `.ruqoku/cache/`.

## 12.3 Web pages

A web-page item is a **saved copy** of a page, kept inside the project and readable offline. Ruqoku does not embed a live browser (D9): the available embedded web view requires the whole application to run under X11 on Linux, which would degrade Wayland support and Japanese input for every user. A saved copy also survives the page changing or disappearing, which suits research.

- **RS-6** **Add web page…** asks for a URL. Ruqoku downloads the page, extracts its main content (article text, headings, lists, tables, images) with a reader-mode algorithm, removes scripts, styles, forms and trackers, downloads the images that remain, and stores the result in the item.
- **RS-7** The web snapshot viewer renders the saved content natively: readable typography in the interface font, selectable and copyable text, images, and clickable links that open in the system browser. It scrolls vertically and has its own text zoom and in-page find.
- **RS-8** The viewer's header shows the page title, the source URL, the capture date, and the actions **Open original in browser**, **Capture again** (replaces the copy after confirmation) and **Copy URL**.
- **RS-9** If the content cannot be extracted (for example a page built entirely by script), the item is still created as a **bookmark** holding the URL and title, with the notes area ready for the user's own notes and a button to open the page in the browser.
- **RS-10** Text encodings common on Japanese sites (UTF-8, Shift_JIS, EUC-JP, ISO-2022-JP) are detected and decoded correctly.
- **RS-11** Dropping a URL or a browser link onto the tree creates a web-page item and starts the capture.
- **RS-12** Capture limits: 15 MB of HTML, 200 images, 10 MB per image, 100 MB of images per page in total, 30 seconds overall. Captured images are subject to the decoded-size limits of RS-5. Compressed responses are expanded with the same byte limits applied to the expanded size. Exceeding a limit keeps what was fetched and says what was skipped.
- **RS-13** Network behaviour is specified in §22. A capture is the only time Ruqoku contacts the network.

## 12.4 Later

PDF items, audio items with transcription controls, and an optional live web view on platforms where it does not constrain the application are `[Later]`.
