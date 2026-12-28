---
title: Troubleshooting
description: What to do when Japanese input, fonts, opening, saving or starting Ruqoku goes wrong, where the log is, and how to report a problem without sharing your writing.
---

This page lists problems with a known cause and what to do about each. It ends with where to find the log and how to report a problem that isn't here.

## Japanese input doesn't work

First check that your input method works in another program and is switched on. While you are converting, keys go to the input method. Clicking elsewhere or switching panes confirms the text as it stands.

On Linux, Ruqoku reaches the input method in one of two ways:

- **Wayland.** Ruqoku takes Japanese input through Wayland's text input protocol. The input method has to run as your desktop's Wayland input method, as fcitx5 and IBus can.
- **X11.** Ruqoku connects through XIM, which finds the input method through the `XMODIFIERS` environment variable. Start Ruqoku with it set for your input method, for example `XMODIFIERS=@im=fcitx` or `XMODIFIERS=@im=ibus`.

## Fonts look different on another computer

Fonts belong to Ruqoku on each computer, not to a project. When the font you chose isn't on this computer, a notice says **System font “…” is not installed; using the default font**, and Ruqoku uses its default font.

- Install the font on this computer, or import its file in **Settings > Editor**, under **Imported fonts**. An imported font is copied into Ruqoku's font folder.
- Or choose one of the bundled fonts, which every copy of Ruqoku has.

If a notice says **Skipped unreadable font file:** and a file name, a file in Ruqoku's font folder can't be read. Delete that file from the `fonts` folder in Ruqoku's settings folder, then import the original font again. See [Fonts](../fonts/).

## A project won't open

| Message | What to do |
|---|---|
| **This is not a Ruqoku project** | Choose the folder that holds `project.toml`, or that file itself. |
| **Folder not found**, on a recent project | The folder was moved or renamed. Click the project on the start screen, choose **Find the folder…** and select the folder where it is now. **Remove from list** takes the entry away. |
| **This project was saved by a newer version of Ruqoku** | Install the newer version of Ruqoku that the message names. |
| **The project file could not be read** | `project.toml` is damaged. The details give the line. If you edited the file, fix it in a text editor. Otherwise use your backup. |
| **Another file or folder is in the way** | Move the **destination** named in the message somewhere safe outside the project. Leave the source and `.ruqoku/` in place and reopen the project to finish the interrupted operation. |
| **Could not finish saving** | Close other programs using the file and check access to the path shown. Reopen the same folder without removing `.ruqoku/`. |
| **This project is already open in Ruqoku on…** | Another Ruqoku on this computer has it open. Switch to that window. |
| **This project appears to be open on another computer…** | Close it on the other computer and let the sync finish. See [Saving and recovery](../saving/). |
| **The project could not be locked for editing. Try again in a moment.** | Try again. |
| **Could not open the project:** and a reason | The reason comes from the system. Ruqoku writes to a project folder when it opens it, so a folder you can only read, or a permission error, stops it opening. Copy the project to a folder you can write to. |

If the message says the project is open in Ruqoku on this computer but no Ruqoku window is open, restart the computer. Ruqoku clears a lock whose program is no longer running. If the message still appears, quit Ruqoku and delete the file `lock` in the project's hidden `.ruqoku` folder.

## A save fails

The band at the bottom of the window shows **Not saved:** and a reason, and Ruqoku keeps trying every 5 seconds. Don't close the window. Use **Save a copy elsewhere…** to keep your latest text, then fix the cause, such as a full disk or a folder that was moved. [Saving and recovery](../saving/) explains each reason.

If **A file was changed outside Ruqoku** appears often, another program, such as a sync service, is writing to the project while you work. Let it finish before you write, or work on a copy outside the synced folder.

## A document opens read-only

The toolbar shows **Read-only** when the document's text file isn't valid UTF-8, such as a file saved in Shift_JIS. If the text reads correctly, click **Read-only** and choose **Rewrite as UTF-8** to edit it. Ruqoku keeps a copy of the original file. See [The project folder](../project-files/).

## Settings or shortcuts aren't saved

- A notice says **Some settings could not be read**, and every tab in **Settings** shows at the top what is wrong in `settings.toml`. Ruqoku uses the defaults for those settings and doesn't overwrite the file. If the notice says that the project is not being backed up automatically, set up its [backups](../saving/) again once the file is fixed, or check that they are back. Changes to the app's settings apply until you quit but aren't saved. Shortcuts and project settings are still saved. Fix the file in a text editor, or remove it, and restart Ruqoku.
- **Settings > Keyboard** says **keymap.toml could not be read**. Fix or remove `keymap.toml` and restart Ruqoku to change shortcuts again.

Both files are in Ruqoku's settings folder. See [The project folder](../project-files/).

## A warning the first time you start Ruqoku

A release may not be signed with a paid code-signing certificate, so the system warns you the first time:

- **Windows** shows "Windows protected your PC". Choose **More info**, then **Run anyway**.
- **macOS** says that it can't check Ruqoku for malicious software. Choose **Done**, then open **System Settings > Privacy & Security** and choose **Open Anyway** next to Ruqoku.

## Ruqoku doesn't start on Linux, or its window is blank or slow

Ruqoku draws its window with Vulkan. Without a working Vulkan driver, the window stays blank or doesn't open. A software driver that draws without the graphics card makes it slow. Install the Vulkan driver for your graphics card from your distribution. When the window can't open at all, the log says **could not open a project window**.

The AppImage needs FUSE. Without it, start the AppImage with `--appimage-extract-and-run`.

## Ruqoku closes as soon as it starts

Ruqoku needs its bundled fonts, which come in an `assets` folder beside the program. If you moved the program file away from that folder, Ruqoku quits at once. Started from a terminal, it says **the bundled fonts could not be found**. Run the program from where you installed or unpacked it, or install it again.

## Find the log

The log records what Ruqoku did, without your text, titles or web addresses. [Privacy](../privacy/) describes what it contains.

| System | Log folder |
|---|---|
| Linux | `~/.local/state/ruqoku/logs`, or `$XDG_STATE_HOME/ruqoku/logs` when that is set |
| macOS | `~/Library/Logs/Ruqoku` |
| Windows | `%LOCALAPPDATA%\Ruqoku\logs` |

The current log is `ruqoku.log`. Older ones are `ruqoku.log.1` to `ruqoku.log.4`. On Linux and macOS, starting Ruqoku from a terminal also shows the log there. To record more detail, start Ruqoku with the environment variable `RUQOKU_LOG=debug`.

## Report a problem

Report a problem on the [issue page](https://github.com/Lyroxide/Ruqoku/issues). Include these details:

- Your Ruqoku version, which **Help > About Ruqoku** shows under **About** in **Settings > General**
- Your system and its version
- For a typing problem, your input method
- The steps that show the problem, what you expected and what happened

Use a short invented example, never your own story. Start from a new **Blank** project if you can. A report could read like this:

```
1. Create a Blank project and add a document.
2. Type ｜猫《ねこ》が鳴いた。 and press Enter.
3. Select 猫 and press Ctrl+R.

Expected: the ruby box shows ねこ.
Happened: the ruby box is empty.
```

Before you attach a screenshot or the log, remove titles, file paths and web addresses. A project folder is named after the story's title, so paths can give it away.
