---
title: Privacy
description: What Ruqoku sends over the network and when, what it never does, what stays on your computer, and what its log records.
---

Ruqoku works on your computer. It has no account and collects nothing about you or your writing. This page explains its web requests, optional sharing through Discord and what the log records.

## When Ruqoku uses the network

Ruqoku makes web requests only to save a web page for reading offline, or to check for updates when you ask. Optional Discord sharing uses the Discord app on your computer.

### Save a web page

Ruqoku saves a web page in these cases:

- You add a page with **File > Add web page…** or from the tree's menu.
- You paste one or more web addresses into the tree with **Ctrl+V**.
- You choose **Capture again** for a saved page.

For each of these, Ruqoku fetches the page, then the pictures that the saved copy keeps. Those pictures can come from other sites that the page uses. Each request works like this:

- It is a plain request for the page or the picture. Nothing from your project goes with it.
- It names Ruqoku and its version as the program asking, and nothing else. It sends no cookies and keeps none, and it doesn't tell the site which page linked there.
- An `http` address is tried over `https` first.
- It follows at most five redirects, and only to `http` or `https` addresses.
- A capture stops after 30 seconds. It keeps at most 15 MB of the page and 200 pictures.
- Ruqoku never runs a page's scripts.

As with any visit, the site sees your network address and the time of the request. [Research](../research/) explains how web pages are saved and read.

Reading a saved page makes no request. Its pictures come only from the copy in the project folder.

Reading and searching an imported PDF also work offline. **Open in system viewer** passes the project copy to your computer's PDF app.

### Check for updates

Ruqoku checks for a new version only when you choose **Check for updates** in **Settings > General**, under **About**. It then makes one request to GitHub, for `https://api.github.com/repos/Lyroxide/Ruqoku/releases/latest`. GitHub answers with the number of the latest release and the address of its page.

- Nothing from your projects or settings goes with the request.
- Like a capture, it names Ruqoku and its version as the program asking, and nothing else. It sends no cookies and keeps none.
- It follows at most five redirects. It stops after 15 seconds and reads at most 1 MB of the answer.
- Ruqoku compares the number with its own version and shows the result under **Updates**. It downloads nothing.

GitHub sees your network address and the time of the request.

## Sharing progress on Discord

**Show writing progress on Discord** is off by default in [Settings > General](../settings/). The preview works without contacting Discord.

When you turn sharing on, Ruqoku passes an activity to the Discord desktop app on this computer. Discord publishes it according to your Discord privacy settings. Sharing applies to every project you open, including one reopened at launch.

- The activity includes the manuscript character count, its target if set, and the public address of the Ruqoku logo on GitHub. Discord fetches the logo. Ruqoku never uploads the cover from Collections.
- The project title is included only if you also turn on **Include the project title**. Ruqoku doesn't share your text, document titles, notes, file paths or author name.
- Ruqoku shares one project at a time. Switching to another project's main window or separate pane switches the shared progress to that project. Closing all projects, quitting Ruqoku or switching sharing off clears it.

## Links that open in your browser

Some links open in your web browser:

- **Open original in browser** for a saved web page
- A link that you click in a saved web page
- A link to a website in this guide
- **Download**, and the **Open** buttons of **Release notes** and **Source code**, under **About** in **Settings > General**
- **Profile** and **All contributors** under **Team** in **Settings > General**

Ruqoku hands the address to the browser you use, and the browser makes the request with its own settings. Only `http` and `https` addresses open.

## What Ruqoku never does

- It has no account, sign-in or licence check.
- It sends no usage statistics and no crash reports.
- It doesn't check for updates by itself, and it never updates itself. To look for a new version, choose **Check for updates** in **Settings > General**. When one is out, **Download** opens its page in your browser.
- It never fetches a page or checks for updates on its own.
- It doesn't sync or upload your projects. A project stays where you put it.

## What stays on your computer

- Your projects, in the folders you chose. See [The project folder](../project-files/).
- Your settings, shortcuts, imported fonts and focus-mode presets, in Ruqoku's settings folder.
- The list of recent projects for the start screen, in Ruqoku's own folder on this computer, not in the project. For each project it holds the title, the folder, the length, when you began it and last opened it, its target, deadline and writing days, the scene you were last in, and **the last line of that scene**, shortened if it is long. If you had no scene open, it keeps the one before, or else the first scene of the book. **Remove from list** on the start screen removes a project's entry.
- Copied text, which goes to your system's clipboard like any other copy.

## What the log records

Ruqoku keeps a log of what it does, for finding the cause of a problem. The log stays on your computer and is never sent anywhere. [Troubleshooting](../troubleshooting/) says where it is.

The log records events such as these:

- Ruqoku starting, with its version
- A file that could not be saved or read, with the system's error message
- A document read again after another program changed it, named by the item's ID, not its title
- An operation finished or undone after a crash
- A font that could not be loaded
- A web page captured, with its size and number of pictures

The log never contains your text, synopses, notes, item titles or web addresses. It can contain the paths of files and folders. A project's folder is named after the story's title, so remove paths before you share the log.

The log is `ruqoku.log`. When it reaches 5 MB, Ruqoku starts a new one and keeps the four before it, `ruqoku.log.1` to `ruqoku.log.4`. You can delete these files while Ruqoku is closed.
