---
title: Privacy
description: Network requests, optional Discord Rich Presence, local files and what the log records.
---

Ruqoku runs offline with no account, sign-in, telemetry, crash reporting, cloud sync or automatic update checks.

## Network requests

Ruqoku contacts the internet only when you explicitly invoke one of two commands:

- **Saving a web page (`Add web page…`, pasting URLs, `Capture again`):** Fetches the page and its kept images, trying `https` before `http`, sending only `User-Agent: Ruqoku/<version>` (no cookies, referrer or project data), and never running scripts. Reading saved copies and imported PDFs makes no network requests. See [Research](../research/) for capture limits.
- **Check for updates (`Settings > General > About`):** Sends one request to `https://api.github.com/repos/Lyroxide/Ruqoku/releases/latest` (same minimal `User-Agent`, no cookies or project data, max 5 redirects, 15 s / 1 MB limit). Never downloads or installs updates.

Clicking links in saved web pages, this guide, **Download**, **Release notes**, **Source code** or **Team** hands `http`/`https` URLs to your system web browser.

## Discord Rich Presence

Off by default in **Settings > General**. When enabled, passes an activity locally to the Discord desktop app (applying to whichever project window is active; cleared when all projects close or sharing is turned off):

- Sends: manuscript character count, manuscript target (if set), public GitHub URL of the Ruqoku logo (never your Collections cover), and the project title **only** if **Include the project title** is enabled.
- Never sends: prose, document titles, notes, file paths or author name.

## Local data and logs

- **Recent projects (`recent.json`):** Stored in Ruqoku's state folder (see [The project folder](../project-files/)). Keeps each book's title, folder path, counts, targets, last open scene and **the last line of that scene** (shortened if long) to render the start-screen cover. Right-click a book and choose **Remove from list** to delete its entry.
- **Log (`ruqoku.log`, rotated at 5 MB keeping `.1`–`.4`):** Stays on your computer and is never sent. Records startup version, file/font errors, web capture sizes and item IDs — never prose, synopses, notes, item titles or URLs. Because file paths can include project folder names, remove paths before sharing logs. See [Troubleshooting](../troubleshooting/) for log locations.
