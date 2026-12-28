---
title: Targets and statistics
description: Set character targets and a deadline, follow each writing session, and read the statistics and writing history of a project.
---

Ruqoku counts the characters of your story as you write. You can give a document or the whole manuscript a target, set a deadline, and aim for a number of characters in each sitting. The statistics and the writing history show how far you have come.

## How Ruqoku counts characters

Every character you see counts once, even one made of several code points, such as an emoji or a kana with a combining sound mark. Targets and writing statistics use these rules:

- Line breaks between paragraphs never count.
- Ruby counts its base text only. In `｜鷺坂《さぎさか》` the count is 2, for 鷺坂. The reading and the notation marks don't count.
- Emphasis doesn't change the count. 余白 with emphasis dots is 2 characters.
- By default, spaces, full-width spaces and tabs don’t count. Turn on **Settings > Project > Include spaces in character count** to count each as one character, including paragraph indents.

[Proofread](../proofreading/) counts only letters and digits. Its count leaves out punctuation and spaces, even when you include spaces in your target.

### What the manuscript count includes

The manuscript count adds up every document and folder with text inside **Manuscript**. Items in **Research** and **Trash** don't count. An item whose **Include in export** box is cleared in the inspector's **Details** tab doesn't count either. See [Planning](../planning/).

## Set a document target

A document target is the length you want one document to reach.

1. Open the document.
2. Click the document's character count on the band along the bottom of the window. It is the last line at the end of the band away from the spine.
3. Type the number of characters and press **Enter**.

You can use half-width or full-width digits and commas: `10,000` and `１０，０００` set the same target. Press **Esc** to cancel. To remove the target, clear the field, or type 0, and press **Enter**.

The inspector's **Details** tab has the same **Target** field under **Metadata**, and an **Upper limit** below it. Press **Ctrl+Shift+I** to open the inspector. The upper limit is the most the document may hold. Ruqoku ignores a limit lower than the target. If a number is too long to fit beside its label, it appears on the line below.

A low or slim band has no room for the document's count. Set the target in **Details** there, or make the band taller with **Height of the band** in **Settings > Appearance**.

### Where a document's progress shows

- The band shows the count, the target, a bar and a percentage. Among the bars that stand for the text, dashes after a scene are what is left to its target.
- The tree can end each row with a bar and the percentage. Choose **Target progress** in **Settings > Views > Badge at the end of each row**. **Character count** shows each item's characters there instead, its contents included. At first the tree shows the status.
- Cards and the outline show a bar for each document with a target. See [Views](../views/).
- The bar of [focus mode](../focus-mode/) shows the count and the target.

The percentage stays below 100% until you reach the target, and above 0% once the document has a character. When you reach the target, the bar is full. When the document passes its upper limit, the band adds **over** and the inspector shows **Over limit**.

## Set a target for new episodes

In **Project > Targets > New manuscript documents**, enter a target and an optional upper limit. This edits the same defaults as **Details** on the Manuscript folder. For example, set 2,500 and 3,000. A new episode in any chapter starts with that target unless a folder closer to it overrides it. Choose **None** to suppress even a template's suggested target, or **Inherit** to use the nearest folder setting, then the sheet's target if no folder specifies one. This never changes existing episodes or the whole manuscript goal.

## Set the manuscript target and deadline

Choose **Project > Targets**. Settings opens at **Targets**, and the project's own targets are under **Project targets**.

| Setting | What it does |
|---|---|
| **Manuscript target** | The length you want the whole manuscript to reach. |
| **Deadline** | The day you want to reach it. Type it as YYYY-MM-DD, such as 2027-03-31. |
| **Writing days** | The days of the week you write on. All seven are on at first. Ruqoku spreads the remaining characters over these days only. |
| **Session target** | What you aim for in one sitting: **None**, **Fixed** or **Daily**. |

A row you changed shows **Reset to default**, an arrow that puts it back.

With a target and a deadline, a line under the deadline tells you where you stand:

- **Deadline 2027-03-31 · 40 writing days left · 1,250 chars/day** gives the characters you need on each writing day, today included.
- **target met** means the manuscript has reached its target.
- **no writing days left** means no day before the deadline is one of your writing days.
- **has passed** means the deadline is behind you.

Ruqoku works out the daily figure from the manuscript as it stood when the writing day began. It holds steady while you write that day.

The end of the band under the spine, **Written**, says how much of the manuscript target you have written, as a percentage. Without a target it shows the characters, from a million on as **1.2M**.
You can share the manuscript count on Discord in [Settings > General](../settings/). A manuscript target adds a progress bar to the count. Hover over the Ruqoku logo in the activity to see the percentage.

### Choose a session target

- **Fixed** sets a number of characters for every session. It starts at 1,000. Type another number beside **Fixed**. Switching to **None** or **Daily** hides the field.
- **Daily** uses the daily figure from the deadline. It needs a manuscript target and a deadline, and shows the current figure below it.

## Follow the writing session

A session starts when you open the project. The band shows it at the end away from the spine: **Session +320 chars**, or **Session +320 / 1,000 chars** with a bar when you have a session target. Under it is the manuscript count with its target. Click either one to open the statistics. Without a manuscript target, that line reads **Set a target** and opens **Settings > Targets**.

A slim band has no room for the session. Choose **Project > Statistics** to see it.

The session figure is the characters you added to the manuscript minus the characters you deleted from it. Writing outside the manuscript, such as in Research, is counted separately.

Typing, input-method text, deleting, pasting, cutting, typing assists and replacing one match at a time all count. **Replace all** and quick fixes don't count. Undoing an edit takes it back out of the session.

Active time adds up the time between your edits. A pause longer than two minutes doesn't count.

### When a writing day begins

A writing day starts at 04:00 by default, so writing after midnight still counts toward the evening before. Change the hour in **Settings > Targets > Writing day starts at**. Earlier edits stay on the day they were recorded. If changing the hour returns you to that day, new edits add to its existing count.

The session goes on across the change of day. Turn on **Restart session when the writing day changes** to start a new session at that hour instead.

### Reset the session

Choose **Project > Reset session** to start a new session, for example when you sit down again later the same day. The **Reset session** button in the statistics and in **Settings > Targets** does the same. Resetting doesn't change your text, and the session it ends stays in the writing history.

### Notices when you reach a target

Ruqoku shows a notice once when the manuscript, the session or a document reaches its target. Turn the notices off with **Settings > Targets > Show a notice when a target is reached**.

## Read the statistics

Choose **Project > Statistics**, or click the session or the manuscript count on the band. The statistics open above the band. Press **Esc** or click outside to close them.

The table has a column for the **Document** the active pane shows, for the **Selection** when text is selected, and for the **Manuscript**. In a Continuous view, the document column covers all the documents in the view.

| Row | What it shows |
|---|---|
| **Characters** | Characters counted using the project setting. |
| **Paragraphs** | Paragraphs that are not empty. |
| **400-character pages** | An estimate in sheets of Japanese manuscript paper, 20 lines of 20 characters. Each paragraph starts a new line, and an empty paragraph takes one line. For the actual PDF page count, use [Export](../export/). |
| **Reading time** | The characters divided by your reading speed, rounded up to a minute. |
| **Documents** | Documents and folders with text. Shown for the manuscript and for a column that covers several documents. |
| **Average length** | The characters divided by the number of documents. |

Set the reading speed in **Settings > Targets > Reading speed (chars/min)**. It is 500 at first and goes from 100 to 5,000.

Below the table are the session, the manuscript target with the deadline line, and the target of the current document, each with its bar. The session also shows the active time, the characters added and deleted, and changes outside the manuscript.

The links at the bottom open the **Writing history**, go to **Settings > Targets** with **Configure targets…**, and start a new session with **Reset session**.

## Look back at the writing history

Choose **Project > Writing history** to see every day you wrote in this project. The current space setting applies to past days too.

- **Current streak** and **Longest streak** count writing days in a row. A day counts when you added at least one character. A day that is not one of your writing days doesn't break a streak, and today doesn't break it before you start.
- **Average per writing day** and **Average active time** are taken over the days you wrote.
- **Manuscript net** is a chart of what the manuscript gained or lost. Choose **Days**, **Weeks** or **Months** to see the last 30 days, 26 weeks or 12 months. A bar has its full colour when every day in it that had a target met it, and is pale otherwise. A grey bar under the line is a day, week or month that lost characters. In **Days**, a dashed line marks the target for the latest recorded day.
- **Past year** is a calendar of this week and the 52 before it. Each column is a week, with Monday at the top. A square is empty when the manuscript gained nothing that day, and stronger the nearer the day came to its target. The key under it shows the colours for **Target met** and **Twice the target**. If you have never had a target, the squares compare each day with your average instead.
- The table lists each day, newest first, with the characters gained in the **Manuscript**, the change **Outside** it, the characters **Added** and **Deleted**, the **Active** time and the **Target**.

The target of a day is your fixed session target, or else the daily figure from the deadline.

Point at a bar or a square to see its date, its characters, its target and the active time. From the keyboard, press **Tab** to reach the bars or the squares and move with the arrow keys, **Home** and **End**.

When the history goes back further than a year, **Previous year** and **Next year** show the chart, the calendar and the table for one whole year. **Page Up** and **Page Down** do the same from the chart and the calendar.

Click **Export CSV…** to save the table as a spreadsheet file. The file has one row per day, with the date, manuscript change, outside change, added, deleted, active minutes, target, and whether the target was met.

Ruqoku keeps the history in the project folder, so it moves with the project. See [The project folder](../project-files/).

## Commands without a default shortcut

**Targets**, **Statistics**, **Writing history** and **Reset session** have no default shortcut. Find them in the **Project** menu or the command palette (**Ctrl+Shift+P**), or give them keys in [Keyboard shortcuts](../shortcuts/).
