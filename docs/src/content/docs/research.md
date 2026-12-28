---
title: Research
description: Keep notes, pictures, PDFs and saved web pages in Research, apart from the manuscript.
---

Research is the place for material that is not part of the story: notes on a period, maps, photographs, articles from the web. Every project has a **Research** folder with its own tab on the spine. What you keep there stays in the project but never goes into the text you export.

## Keep material out of the manuscript

Ruqoku treats everything outside the **Manuscript** as material, not story.

- Export writes only items in the Manuscript. A picture in Research appears in a PDF, EPUB or DOCX only where you [insert it as an illustration](../writing/). See [Copying and exporting](../export/).
- Writing outside the Manuscript counts as **Outside manuscript** in the statistics, not toward the manuscript's total. See [Targets and statistics](../targets/).
- Images, PDFs and web pages can't go in **原稿** (Manuscript). Ruqoku says **Only documents and folders can go in the Manuscript** if you try. Put them in **資料** (Research), or in another top-level folder outside the Manuscript, such as **登場人物** (Characters) in a **Web novel** project.
- New paragraphs in documents outside the Manuscript are not indented. **Settings > Writing** sets this with **Indent new paragraphs (elsewhere)**. See [Settings](../settings/).

Project search looks in Research too, including text in PDFs and saved web pages. These copies are read-only. To leave Research out, turn off its button in the search panel. See [Find and search](../search/).

## Write notes

A note is an ordinary document. Click **Research** on the spine to open its panel, then click in the panel and press **Ctrl+N** for a new document, or **Ctrl+Shift+N** for a folder. You can also right-click the tab and choose **New document** or **New folder**. Notes have everything a manuscript document has: ruby, emphasis, snapshots and the views. See [The project tree](../project-tree/).

Every item, including a picture, PDF or web page, also has a synopsis and notes in the inspector. See [Planning](../planning/).

Keep a page for each character or place in a folder and mark the folder, and their names are underlined wherever they appear in your text. See [Names](../names/).

## Add pictures

Ruqoku shows PNG, JPEG, WebP, GIF, BMP and SVG pictures. A picture file can be up to 50 MB, and a picture up to 100 megapixels. Each picture becomes an image item named after its file, without the extension.

### Import or link a picture

Choose one of these commands:

- **File > Import image…** copies the files you choose into the project. The pictures travel with the project.
- **File > Link image instead of copying…** keeps a reference to each file where it is. The project stays small, but the picture shows only on this computer. If you move or rename the file, the link breaks.

You can choose several files at once. New pictures go after the item selected in the tree. If that place is in the Manuscript, they go at the end of Research instead.

There are other ways to add pictures. Each of them copies the picture.

- Drag picture files from your file manager onto the tree.
- Drag picture files onto a pane. They go at the end of Research, or into the folder that the pane shows in Cards or Outline.
- Copy a picture in another app, click the tree and press **Ctrl+V**. The new item is called **Pasted image**.

If a file can't be added, Ruqoku names it and gives the reason.

### View a picture

Open an image item to show the picture in the pane. The controls are on the toolbar. In a narrow window some of them move into the **…** menu (**Pane menu**).

| Control | What it does |
|---|---|
| **Zoom out**, **Zoom in** | Changes the size. The zoom level stands between them. |
| **Fit** | Fits the whole picture in the pane, never larger than its actual size. **Ctrl+0** does the same. |
| **Actual size** | Shows one pixel of the picture on one pixel of the screen. |
| **Rotate image left**, **Rotate image right** | Turns the picture a quarter turn. |
| **Open in system viewer** | Opens the picture in your usual app. For safety, the file name must have a supported picture extension. |

Press **Ctrl++** and **Ctrl+-** to zoom in and out, or turn the mouse wheel to zoom around the pointer. Drag the picture to move it.

Rotating and zooming are for viewing only. Ruqoku never changes the picture's file, and the view isn't saved. The rotate commands are also in the command palette, **Ctrl+Shift+P**.

A very large picture is shown reduced. A bar above it says **Shown reduced from** its full size. Click **Open in system viewer** there to see every pixel in another app.

The band shows the picture's format, its size and the zoom. If the item has a synopsis, its title and synopsis stand under the picture. In the inspector, the picture appears above the synopsis. In Cards, the card shows a small copy.

### Find a linked picture that moved

On Windows, Ruqoku doesn't open a network share or device path just because a project contains a link to it. Use **Locate…** to choose a picture you trust. This lets Ruqoku read that file until you close the project. To avoid choosing it again, import a copy instead.

When a linked file is missing, the pane says **This picture cannot be shown**, gives the reason and offers **Locate…**. If you put the file back in its old place, click **Read again**.

1. Click **Locate…**.
2. Choose the file in its new place.
3. Click **Use this file**.

The item now links to the new file. To undo, move the keyboard to the tree and press **Ctrl+Z**.

These are the reasons a picture can't be shown:

| Message | Meaning |
|---|---|
| **The picture's file is missing or cannot be read** | The file is gone, or Ruqoku can't read it. |
| **The picture's file is a link, which is not followed** | The file in the project is a link to another file. Ruqoku doesn't follow it. |
| **The file is larger than 50 MB** | The file is too large. |
| **The picture has more than 100 megapixels** | The picture is too large. |
| **Not a picture Ruqoku can show** | The file is not PNG, JPEG, WebP, GIF, BMP or SVG. |
| **The picture is damaged and cannot be shown** | The file is damaged. |

## Read a PDF beside your draft

Choose **File > Import PDF…** or **Import PDF…** in the tree's right-click menu. Select one or more files on your computer. Ruqoku copies each file into the project, names the item after the file and opens the first PDF. The copy travels with the project and its backups. It doesn't follow changes to the original.

You can also drop PDF files on the tree or a pane, or copy files in your file manager and press **Ctrl+V** in the tree. PDFs go in the same places as pictures. Each file can be up to 100 MB and 5,000 pages. Ruqoku can't open a PDF that needs a password.

Open the PDF in a [second pane](../panes/) to keep your draft in view. Pages fit the width of the pane and scroll from top to bottom.

- Click the arrows on the toolbar or press **Page Up** or **Page Down** to change pages. To jump, type a page number (such as **3** or **３**) between the arrows and press **Enter**. The first page of the file is page 1, even if the printed numbers start later.
- Use **Ctrl++** and **Ctrl+-** to zoom. **Fit width** or **Ctrl+0** resets the zoom. Each pane has its own page and zoom while it's open.
- Drag over text and press **Ctrl+C** to copy it. Press **Ctrl+F**, or click **Find** on the toolbar, to find a passage. A two-tone outline marks the current match. Press **Enter** or **F3** to go forward and **Shift+Enter** or **Shift+F3** to go back. **Esc** closes Find.
- Record a page number and a quotation in an inspector memo. **Open in system viewer** opens the project copy in your usual PDF app.

Double-click a word to select it, then drag to select more words. Find and copy use the text stored in the PDF. If a page’s text can’t be read, Ruqoku skips that page and keeps the others. If **取材** ends one line or vertical column and **旅行** starts the next, search for **取材旅行**. Ruqoku joins wrapped lines on the same page, keeping a space between English words. On complex pages the order and spacing can differ from the printed page.

If copied text looks wrong, check the PDF’s replacement text (`ActualText`). Ruqoku reads it as PDFDocEncoding unless a byte-order mark identifies UTF-8 or UTF-16BE.

If a PDF can't be shown, the pane says why and offers **Read again**.

Scans without text still display, but Ruqoku doesn't recognize text in pictures. You can still search the title, synopsis and memos.

## Save web pages

Ruqoku can save a web page into the project so that you can read it offline. The saved copy holds the article's text and pictures, not the whole site.

### Add a web page

1. Choose **File > Add web page…**. The tree's right-click menu has the same command.
2. Type or paste the address. An address without `http://` or `https://` is taken as `https://`.
3. Click **Add**, or press **Enter**.

The page appears in the tree, after the selected item or at the end of Research. It opens in a pane, which says **Saving the page for reading offline…** while Ruqoku fetches it. Click **Cancel** to stop.

You can also copy one or more addresses, one to a line, click the tree and press **Ctrl+V**. This works when every line is a whole address that starts with `http://` or `https://`. Ruqoku adds a web page for each one.

### What a saved copy keeps

Ruqoku reads the page in reader mode. It keeps the title, main text, links and pictures, including lists, quotations, tables, superscripts and subscripts. It drops menus, sidebars, scripts, form controls and hidden parts, but keeps prose inside forms.

A capture has these limits:

| Limit | What happens past it |
|---|---|
| 15 MB of downloaded page | Only the first 15 MB is read. |
| 60 MB after conversion | The page is too large to save. |
| 200 pictures | Pictures past the first 200 are left out. |
| 10 MB or 100 megapixels for one picture | That picture is left out. |
| 100 MB of pictures in all | Further pictures are left out. |
| 30 seconds for the whole capture | Pictures not fetched by then are left out. |

When something is left out, the notice says so and lists what was left out and why.

When the page holds too little text to keep, such as a page that scripts build in the browser, Ruqoku keeps it as a bookmark. The pane says **This page could not be saved for reading offline. Its address is kept here, with room for your own notes.** It has **Open original in browser**, **Capture again** and a **Notes** field. The field edits the first memo. Open **Details** in the inspector to see all the memos and their images.

When the capture finishes, the item takes the page's title, unless you have already renamed it.

If the capture fails, the notice gives one of these reasons:

| Message | Meaning |
|---|---|
| **The page could not be reached. Check the address and the connection** | No connection could be made. |
| **The site answered with error** | The site sent an error code, which the message gives. |
| **The page redirects too many times, or to an address Ruqoku does not open** | The page sent Ruqoku on to other addresses more than five times, or to an address that is not `http` or `https`. |
| **The address is not a web page** | For a PDF, download the file in your browser, then choose **File > Import PDF…**. |
| **The page took longer than 30 seconds** | The site was too slow. |

### Read a saved page

Open the web page item. The bar over the page shows its title, its address and when it was captured. Its buttons are:

- **Capture again** fetches the page again, as described below.
- **Copy URL** copies the address.
- **Open original in browser** opens the address in your web browser.

The text is set in a reading column on a sheet of paper in the colours of your theme. Text highlighted by the page's author appears in bold. Press **Ctrl++** and **Ctrl+-** to change the text size, and **Ctrl+0** to reset it. The band shows the page's length and the text size.

Press **Ctrl+F** to find text on the page. Every match is marked, and the current one more strongly than the rest. Press **Enter** or **F3** for the next match and **Shift+Enter** or **Shift+F3** for the previous one. On macOS, **Command+G** and **Command+Shift+G** also work. Press **Esc** to close the find bar.

Click a link to open it in your web browser, or move to it with **Tab** or **Shift+Tab** and press **Enter**. Ruqoku opens only `http` and `https` links.

A saved copy loads nothing from the internet. Its pictures come from the project folder, and the page is checked again each time you open it.

If the copy is missing or can't be read, the pane says **The saved copy cannot be shown** and why. **Capture again** saves a new one, and **Open original in browser** still opens the address.

### Capture a page again

Click **Capture again** to replace the saved copy with the page as it is now. Ruqoku asks first, because the old copy is lost. It doesn't ask when the old copy can't be read.

While the page is fetched, the old copy stays on screen with **Capturing the page again…** and **Cancel** above it. If the new capture can only keep a bookmark, the old copy stays as it was.

For a bookmark, **Capture again** tries once more without asking.

### What Ruqoku sends over the network

When you capture a page, Ruqoku asks for the page, then for each picture it keeps. An `http` address is tried over `https` first. Ruqoku sends no cookies and no referrer. It names itself only as Ruqoku with its version number.

Opening a link or the original page hands the address to your web browser. Ruqoku itself fetches nothing more. See [Privacy](../privacy/).
