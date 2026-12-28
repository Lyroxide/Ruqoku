# Changelog

All notable changes to Ruqoku. The release workflow takes each release's notes from its section here.

## 0.2.0

**Upgrading from 0.1.1?** Close the project on every device and copy the whole folder somewhere safe. The list of recent projects starts empty, so open each project from its folder once. 0.2.0 can't open a 0.1.0 project: open it in 0.1.1 first, which converts it. If a project was made in 0.1.0, turn its automatic backups on again in **Settings > General**.

**Revision notes.** 0.1.1 saved ordinary revision notes without a `kind`, and 0.2.0 can't read them. If **Comments** says it could not read `comments.toml`, it shows none of that document's notes, but the file hasn't changed. Close the project and open `.ruqoku/data/attachments/<id>/comments.toml` in a text editor, where `<id>` is the document's `id` in `project.toml`. Add the line `kind = "revision"` under each `[[comments]]` that has no `kind`.

**Settings.** Themes replace the page colours of 0.1.1, starting with Thin ink (薄墨). Choose another in **Settings > Appearance**. Ruled lines, and BIZ UDゴシック for menus and buttons, are new defaults too. Your other saved settings stay, so only a new installation starts with 2.2 line spacing, the theme's own accent colour and card rows that follow the binding.

- **Window.** One toolbar above the page holds the tools of the document you are in. On Windows and Linux, the menus open from Ruqoku's seal at its left end. **Details** opens the inspector, on the side away from the spine.
- **Spine and side panel.** The top-level folders, Collections, Search, Proofread, Trash and Settings are tabs on the spine. It stands on the right in vertical writing and on the left in horizontal writing. Click a tab to open its panel beside the spine, and click it again to close it.
- **Proofread.** Compare spellings, spot nearby repeats and check for runs of the same sentence ending in a document or the whole manuscript. You can check dialogue and narration separately. Select a passage to see it in the editor. **F7** opens it, and scans again once you have edited the text. The scan runs on your computer and never rewrites your text.
- **The band.** The foot of the window shows the whole Manuscript in one strip, with its narration and dialogue, foreshadowing, revision notes and what is left to each scene's target. Point at it to read a passage and click it to go there. The save state, counts and targets are on the band too.
- **Head notes.** The margin of the page shows the synopsis, revision notes, foreshadowing and links beside the text they belong to. **Head notes** on the toolbar chooses which ones to show.
- **Following foreshadowing.** Click **Follow** on a foreshadowing note to read where it was planted and where it pays off side by side, then go back to where you were.
- **Memos.** Put a memo on the page as a slip of paper, or tuck it into the band so that only its end shows. Each project remembers where its memos lie.
- **Themes.** Choose from nine themes, with one for the light and another for the dark if you like. You can also make your own and share it as a line of text.
- **Cover and book number.** The start screen is a book's jacket, with the book you opened last on the front and your other books on the back. Every book has a number that stands for the moment you began it, with a barcode you can save as an image, and exported EPUB files carry it. To fill the cover, the list of recent projects on this computer now also keeps the last line of the scene you were in.
- **Windows and layouts.** Open several projects side by side, each in its own window. Move a pane to a window of its own, on another screen if you like. **Window > Save workspace layout…** keeps the arrangement of a project's panes and panels under a name, so that you can go back to it later.
- **Files in Shift_JIS.** Documents, notes and synopses saved in Shift_JIS now open as readable text. To edit such a document, choose **Rewrite as UTF-8**. Until then no command changes its text, and Ruqoku keeps the original in `.ruqoku/originals` when it rewrites a file. Importing a Shift_JIS file with Windows line endings no longer garbles it.
- **Files changed by other programs.** When a Mac archive or a network drive spells a file's name another way, the document keeps its notes, synopsis and snapshots. On Windows, it also keeps them when only the capital letters in its name change. If a sync tool changes notes while you work, Ruqoku notices it everywhere and asks before it replaces them. A replace in the whole project leaves out the items that changed after its preview and says how many. Typing in a document that another program changed no longer crashes Ruqoku when the document is open in two panes. A change made while Ruqoku is reading, merging, duplicating or counting documents is no longer lost, even when the file keeps its size and date.
- **Backups.** Automatic backups use only the current project ID and folder. Check the schedule in **Settings > General** and set it again if needed. Existing ZIPs are unchanged. On Windows, a backup no longer stops with “The project changed during backup” when nothing has changed. A setting that can't be read no longer resets the others.
- **Search.** Matches are easier to see in the manuscript, in saved web pages and in PDFs. **Tab** goes straight from the search field to the replacement field. Searching and replacing no longer matches part of a character that is written with a combining mark.
- **Trash and undo.** Ruqoku asks again if something else goes into the trash before you confirm deleting its contents for good. **Undo** in a notice takes back only the change the notice is about.
- **Command palette.** **Rename**, **Move to trash** and the other commands for items act on the document you are writing in, or on what is selected where the keyboard is. They used to act on whatever was last selected in the tree, even with the tree closed.
- **Insert name.** A name inserted with **Ctrl+J** at the start of a paragraph is indented like one you type.
- **Quick open.** Top-level folders such as **Research** are in the list. Choosing one opens its panel, even when it is empty.
- **Inspector.** The **Snapshots**, **Comments** and **Related** commands give what they open the keyboard, so you can use it without a mouse.
- **Panes.** Selected text is fainter in the panes that don't have the keyboard, so you can tell where you are typing.
- **Resizing.** The edge of the inspector or of the panel beside the spine, and the divider between two panes, are easier to take hold of. Dragging the divider no longer moves the caret in the pane beside it.
- **Lists in Settings.** The mouse wheel moves only the list of fonts or focus-mode presets under the pointer. The page follows once the list is at its end.
- **Export and Copy for posting.** The **Document** scope is the document in the pane, without the items under it.
- **Speed on Linux.** The window opens sooner and Ruqoku takes up less memory, because it no longer starts an OpenGL driver that it doesn't draw with.
- **Motion on Linux.** Ruqoku reads the desktop portal's standard reduced-motion preference at startup.

## 0.1.1

**Upgrading from 0.1.0?** Close the project on every device and copy the whole folder somewhere safe. **0.1.0 cannot open a converted project.**

Open the folder or `project.ruqoku` in 0.1.1. Ruqoku saves the files it will change to `.ruqoku/before-conversion.zip`, verifies the ZIP and converts the project in place. If conversion is interrupted, leave `.ruqoku/` in place and reopen the folder in 0.1.1. To recover the old files separately, extract the ZIP into an empty folder.

- **Project folders.** Chapters are folders and scenes are UTF-8 `.txt` files named after their titles. Renaming or moving a chapter in the tree moves its files too. One `project.toml` holds the tree order, settings and metadata. Ruqoku also picks up files you add or rename outside the app.
- **Backups and revision.** Schedule verified ZIP backups daily or on close, take snapshots of a whole chapter at once, or restore a single change from a comparison.
- **Japanese writing.** Insert names by reading, review where to add ruby and look up characters from the manuscript. New typing assists, writing checks and Tidy Manuscript help with punctuation and spacing.
- **Planning.** Link passages to notes and trace foreshadowing to its payoffs. Connect cards with labelled arrows, filter Cards and Outline, and start from project or document templates.
- **Research and export.** Read PDFs offline beside your draft. Preview vertical pages, add illustrations, export PDF, EPUB or DOCX, and prepare posts for nine Japanese publishing sites with optional chapter or episode numbering.
- **Workspace.** Tile up to four panes, customise the editor and tree per project, and choose whether spaces count towards writing targets. Discord progress sharing is optional and off by default.

See the [project folder guide](https://lyroxide.github.io/Ruqoku/project-files/) or [日本語のガイド](https://lyroxide.github.io/Ruqoku/ja/project-files/) for the new layout and recovery steps.

## 0.1.0

The first release. Ruqoku 0.1 is a complete editor for writing a Japanese novel from the first page to a manuscript ready to post.

- **Editor.** Vertical and horizontal writing with Japanese line breaking, ruby and emphasis dots, typing assists for brackets and indentation, convention hints, and the system's input method. Projects store text in the notation カクヨム and 小説家になろう use.
- **Structure.** A project tree with drag and drop, up to four panes, a continuous view across scenes, cards in a grid, lanes or free placement, and an outline with totals.
- **Planning.** Synopses, notes, labels, statuses, keywords, custom fields and collections.
- **Revision.** Snapshots with side-by-side compare, find and replace, project search with kana folding and readings, split and merge.
- **Progress.** Targets for the manuscript, a document and a session, a deadline, statistics, a daily writing history and focus mode.
- **Research.** Text notes, imported or linked images, and web pages saved for offline reading.
- **Import and export.** Plain-text import with episode splitting, copy for posting, and plain-text export.
- **Safety.** Automatic, atomic saving, a lock against two writers, recovery after a crash, and handling of files changed by other programs.
- **Accessibility.** Every control is named for screen readers, the manuscript reads as a text field with its caret and selection, colours meet WCAG AA contrast, and motion follows the system's reduced-motion setting. [Accessibility](https://lyroxide.github.io/Ruqoku/accessibility/) lists what isn't covered yet.
- **First run.** A sample story, *Shiomachi Station*, and a user guide in English and Japanese (F1).
- **Packages.** An installer and a portable zip for Windows, a universal app for macOS, and an AppImage, a tarball and AUR packages for Linux, all with the licences of the bundled fonts and crates.
