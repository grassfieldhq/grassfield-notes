# Changelog

All notable changes to Grassfield Notes are listed here.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/).

## [Unreleased]

## [1.1.0] - 2026-12-27

### Notes are never lost
Fixes for the audit of the whole app of December 2026.
- A library that cannot be read (permissions, a damaged file, a newer version) is said on its own screen and left as it is. The screen says how many notes can be found again, and offers *Get my notes back*: every note that can be read in the file, and those of the last good copy, which also gives back the text of a note with unreadable characters. *Try again*, *Open the folder* and *Start a new notebook* are there too. A library file that has disappeared is said the same way, and the sample notes never replace it.
- A copy of the library is kept for each of the last three days you opened it (`copies/`). A note erased for good is taken out of them too.
- A failed save stays marked as unsaved, is tried again, and a banner says why. Closing the window asks first.
- A second window shows your real notes, read-only, follows what the first one saves, and takes over when it is closed. The lock belongs to the system, so nothing blocks the app after a crash.
- Questions before anything that cannot be undone: *Delete forever*, removing a document, removing or merging a tag, leaving a sketch or a crop, cropping a sketch.
- Keyboard shortcuts no longer act on a note hidden behind the settings or a Markdown file.
- A sketch too large to be opened again is refused when it is saved, and one that cannot be read is never replaced by an empty page.
- Crop keeps the original picture (*Back to the original*).
- A Markdown file that cannot be saved can be saved elsewhere, tried again or given up; on a full disk its old text stays whole.

### Sync
- Changing the repository, an interrupted sync, a git in another language, a personal git configuration (signing, hooks) or a damaged local copy no longer lose notes or block sync.
- Pinned, archived and trashed states, and removed documents, reach the other computers.
- A note that cannot be read in the repository is kept here. A note changed on two computers keeps the older text as a separate note. A note erased elsewhere goes to the trash.
- Notes lost with a damaged library come back from the repository, instead of being erased there.
- When half of your notes or more disappear from the repository, sync stops and asks. The notes in the trash count too, and keeping the notes keeps them all, with their documents.
- A picture or a sketch changed while a sync runs is kept, and the next sync sends it.
- Files in the repository that are not from the app are left alone. The sample notes of a new computer are not added to a notebook that has notes.
- Every git command has a time limit. Automatic syncs are silent when nothing changed.

### Exports
- PDF and JPG: paragraphs of any length, page breaks between lines, bold, italic, links, nested lists, code in a fixed-width font, transparency, emoji and other scripts. A very long note becomes several JPG files.
- Word and RTF include pictures, links and nested lists. HTML and ePub convert links, `[[note links]]`, `__bold__` and numbered lists. A link that leads neither to the web, nor to a mail address, nor to a file beside the page is written as text.
- TXT keeps the text as written (`E=mc2`, web addresses, code).
- A TextBundle of a standalone Markdown file includes its pictures.
- A file is replaced only once the new one is complete, and exporting several notes says which ones failed.

### Added
- Tables: columns in line in the editor, `Tab` from cell to cell, *Insert a table*, and real tables in every export.
- *Print…* (`Ctrl+P`), through the system's Print panel. The PDF made for it is removed once the panel has answered.
- The app's menus in the desktop's menu bar (Grassfield, KDE): File, Edit, Format, Note and View, with their shortcuts and ticks.
- Screen readers read the window: its buttons, its list and what is typed. Every row and button has a name, and a ring shows what the keyboard is on.
- The desktop's own Open and Save panels (XDG desktop portal), with the built-in chooser as a fallback.
- The desktop entry has a generic name and keywords: « bloc-notes », « notepad » and « texte » find the app.
- In the Grassfield desktop, the "Open .md files with Grassfield Notes" button is hidden: the session sets the default itself.
- Release builds for all three systems: a Linux archive with icon and desktop file, a Windows zip, and a universal macOS `Grassfield Notes.app` (Apple Silicon and Intel).
- Windows: *Open .md files with Grassfield Notes* registers the app in *Open with*.
- macOS: shortcuts are shown with ⌘.
- `--version` and `--write-icon <file.png>` command-line options.
- Every download carries the notices of the libraries built into the app (`THIRD-PARTY-NOTICES.txt`, written by `tools/notices.py`).

### Changed
- **The window takes Grassfield's form.** Two new themes, Grassfield light and Grassfield dark, are the default: they follow the desktop's appearance, and in a Grassfield session its accent colour and contrast (XDG Settings portal). A library still on the first theme, the former default, follows too; a theme you chose is kept. The 28 other themes stay in *Settings → Appearance*.
- Inter for the interface and Fraunces for the titles, from the system's fonts (none ships with the app); the former fonts are the fallback.
- One bar at the top of the window. In a Grassfield session the app draws it, with the window's buttons in Grassfield's capsule; elsewhere the desktop's title bar stays.
- The toolbar's buttons are grouped in capsules, and every icon is drawn as lines (`assets/symbols`): no more emoji in buttons, lists and menus.
- A new app icon, a notebook on red earth. The former one stays in *Settings → App icon* ("Prairie").
- French says *Réglages* and *Coffre* (the system's vault for passwords; in Grassfield, *Coffre* and *Vault* alone), with typographic apostrophes and spaces; counts are written "1 note", "3 notes".
- The time is written with AM and PM where the rest of the screen writes it so (Grassfield's clock setting, else the computer's region).
- Search heeds neither accents nor capitals: `elodie` finds *Élodie*.
- A click in the blank under or beside a note's text writes there.
- WebP, GIF, BMP and TIFF pictures are shown, cropped and exported, and phone photos are turned the right way.
- Pictures named like `photo (1).png` are shown in the text, on the full width of the column.
- Scanned PDFs are read (with `pdftoppm` and Tesseract), and documents added before Tesseract was installed are read once it is.
- Duplicating a note copies its documents. Emptying the trash erases them, once the library is saved without the notes.
- `_italic_`, `~~~` code blocks, addresses with parentheses, and `Ctrl+click` on `[text](address)` work in notes.
- Tags: `#section` in a link and boxes in a code block no longer count; the tree is in the right order; invalid names are refused.
- Markdown files: closing a tab in the background keeps the one on screen, mixed line endings are kept, encoded links such as `caf%C3%A9.md` open.
- The light/dark button returns to the theme you had chosen, and the width of the sidebar is kept.
- Windows and macOS: the app starts in the system's language, and the file chooser reaches the other disks.
- `Ctrl+Shift+Z` redoes in sketches. The list of shortcuts is complete.
- The libraries the app is built from are up to date (`egui` 0.38, `ashpd` 0.14, `dirs` 7, `keyring-core` 1.1). Your notes stay in the same folder.

### Fixed
- Opening links, attachments, images and folders did nothing on every system. They now open with the system's default app.
- Windows: running git, tesseract or pdftotext no longer flashes a console window.
- Markdown files with Windows line endings keep them when saved.
- Fonts are found in the standard macOS and Windows font folders, including per-user fonts.
- The background of highlighted words, tags and code is no longer lower than its text, and the line under a link is right below its words.
- macOS: the extra `-psn_…` launch argument is no longer mistaken for a file to open.

### Security
- A D-Bus message with something unknown in its header no longer cuts the app off from the menu bar, the keyring, the system's panels and screen readers (RUSTSEC-2026-0724): `zbus` 6.9.0, and its repair brought back to the 5.19.0 the others are built with (`vendor/zbus/BACKPORT.md`).
Fixes for the security audit of 2026-11-08; details in [docs/SECURITY-AUDIT-2026-11-08.md](docs/SECURITY-AUDIT-2026-11-08.md).
- Sync never follows links committed to the repository, and never reads or writes outside its folders.
- The GitHub token moves to the system keyring and reaches git through `GIT_ASKPASS`, never its command line; a token saved by 1.0.0 is moved at the next start. The data folder is private (0700, library 0600).
- Styling is linear in the text size and capped; files over 1 MiB open read-only and plain; named pipes are never opened.
- Web links, and files outside a document's folder, open only after you see them; only pictures and PDFs open in other apps, other attachments are shown in their folder.
- Picture paths in documents, exports and *Add to my notes* stay inside the document's folder and must be real pictures.
- Text reading runs two documents at a time, with memory, CPU and time limits.
- Markdown files are saved atomically with their permissions, never through a link, and a change made by another program is never overwritten without asking (*Keep mine / Keep theirs / Save as*).
- SSH sync refuses unknown host keys.
- Renaming tags with letters such as "İ" no longer crashes; note ids can no longer overflow.
- Re-audit of 2026-11-09: the token is only used with `https://` repositories (plain `http://` and other schemes are refused) and reaches git's askpass helper through a private file, never git's environment; sketch data is bounded; a keystroke only restyles its own line (styling stops at 512 KiB); saves keep the owner, group, attributes and ACLs, or write in place after a backup; only a data folder the app created is made private; exports keep the name chosen in the Save panel; the portal has a timeout.
- Releases: only the job that publishes may write to the repository, every action is pinned to a commit, and each program carries a signed statement of its origin. `cargo audit` runs with every change; `serde_json` 1.0.157.

## [1.0.0]
First public release.

### Added
- Three-column notebook: sections and tag tree, note list with previews, live Markdown editor.
- Live styling for headings, bold, italic, strikethrough, highlight, inline and block code, quotes, lists, dividers and links; clickable to-do checkboxes; `[[note links]]` with backlinks.
- Tags with nesting, renaming and removal; Pinned, To-do, Today, Untagged, Archive and Trash sections; search by words or `#tag`.
- Sketches (pen, pencil, highlighter, ruler, eraser) that stay editable; inline images with crop, rotate and resize.
- Document scanning: photos, scans and PDFs attached to notes, with their text read in the background (Tesseract, pdftotext) and included in search.
- Standalone Markdown files: open any `.md` from the command line, by drag and drop or with `Ctrl+O`; reading and editing modes, tabs, autosave, change detection, links between files, and *Add to my notes*.
- Export to TXT, Markdown, TextBundle, RTF, PDF, JPG, HTML, DOCX and ePub, with pictures where the format allows.
- Two-way sync with a GitHub (or any git) repository, one Markdown file per note.
- 28 themes, 15 app icons, editor font, size, spacing and width settings.
- Interface in English, French, Spanish, German, Italian and Portuguese.
- Single-window protection for the notebook, with a read-only second window.

### Security
- Attachment names coming from a sync repository are restricted to plain file names, and git commands keep addresses and branch names from being read as options.
