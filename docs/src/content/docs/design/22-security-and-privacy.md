---
title: "22. Security and privacy"
---

*Requirements prefixed `SP`.*

- **SP-1** Ruqoku collects nothing. There is no telemetry, analytics, crash upload, account or licence check, and no network access at startup or in the background.
- **SP-2** The only network activity is capturing a web page (§12.3), started by an explicit user action for a URL the user supplied. Requests use HTTPS where the URL allows, follow at most five redirects, send no cookies and no referrer, identify as `Ruqoku/<version>` with no user or machine information, and execute no scripts.
- **SP-3** Saved pages are sanitised with an allow-list: structural and text elements, tables, images and links only. Scripts, styles, frames, forms, embedded objects and event attributes are removed. Image sources are rewritten to the local copies.
- **SP-8** Viewing a saved page makes no network request, and this does not depend on the page file being trustworthy: a project may come from someone else, and `page.html` can be edited by hand. The page is sanitised again every time it is loaded, and the viewer's image loader can read only files inside the item's own `assets/` folder — it has no network loader at all. SVG images, in saved pages and as image items, are rendered with external references and scripts disabled.
- **SP-4** Logs and error reports contain no manuscript text, titles, synopses, notes or URLs.
- **SP-5** Project files, imported text, fonts and images are untrusted input. Parsers are memory-safe, bounded in size and time, and report errors instead of crashing.
- **SP-6** **Confinement.** Everything Ruqoku reads or writes for a project stays inside the project folder. File references inside a project (`file` under `[image]`, the contents of `assets/`) must be plain file names inside the item's own folder; anything containing a path separator or `..` is rejected. Name checks alone are not enough, so symbolic links, junctions and other redirections found inside `items/` are never followed, for reading or for writing (PF-17): an `asset.png` that is a link to a file elsewhere is not opened, and an item folder that is a link is not written into. The project folder itself may be reached through a link. A linked image (RS-2) is the single deliberate exception: its absolute path is used only to read that one image.
- **SP-7** Links in saved pages and in the About dialog open in the system browser only after a click, and only for `http` and `https` schemes.
