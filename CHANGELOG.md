# Changelog

All notable changes to Ruqoku. The release workflow takes each release's notes from its section here.

## Unreleased

- **Project format.** Projects and project templates now require the current `project.toml` format. Check the automatic backup folder and schedule on each computer. Existing ZIPs are unchanged.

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
