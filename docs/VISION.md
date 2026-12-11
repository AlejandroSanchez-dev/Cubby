# Vision: the file manager that sorts itself

Dec 5, 2026 · Alejandro S.L

**The file manager that sorts itself: move something once and it learns.** A Linux app written in Rust, built in two phases: first a core that sorts what arrives (with a "To sort" window), then the full file manager on top of that core.

## 1. Problem and audience

Downloads fills up with unsorted PDFs and `(1)` copies, and finding anything means clicking through several folder levels (Documents › University › Logic › PDF). No current file manager sorts what arrives for you.

- **Audience:** developers and Linux users, starting with people on Hyprland or other tiling window managers.
- **Goal:** a portfolio repo that earns GitHub stars; money is secondary.

## 2. A layer on top of real folders

The program works on your usual folders, so what you see in the app is the same as what you see with `ls`, Dolphin or Nautilus. "Contexts" (virtual tags) were rejected: they only exist inside the app and lock the user into it.

- **Only moves from input folders:** Downloads and Desktop.
- **Never touches** anything already inside your folders.
- **Everything can be undone**, and deleting means moving to the trash.

## 3. Scope by phase

Phase 1 is the MVP: the core that sorts what arrives, usable with any file manager. Nothing is dropped from the project; whatever is not in now goes to a later phase.

| Feature | When |
| --- | --- |
| Watch Downloads and Desktop | Phase 1 · v0.1 |
| Suggest a folder from file names and type, learned from the folders you already organised | Phase 1 · v0.1 |
| Move with Undo; use the download origin as an extra signal when the browser records it | Phase 1 · v0.1 |
| Detect copies of incoming files (size + SHA-256) | Phase 1 · v0.1 |
| Terminal command and desktop notifications | Phase 1 · v0.1 |
| "To sort" window with minimal settings (inputs and rules) | Phase 1 · v0.2 |
| Navigation with color per place and gradient path | Phase 2 |
| Instant search and real previews | Phase 2 |
| Home with most used and recent | Phase 2 |
| Right click, properties and two split panes | Phase 2 |
| Learn from what you move with other file managers | Phase 2 |
| Full tiling, stars, vim-style shortcuts, themes from pywal | After phase 2 |
| Duplicates across the whole disk | After phase 2 |
| Windows and built-in AI | Later |

## 4. Platform and stack

Linux first; Windows later. The core is Rust and the UI is Tauri, which reuses the HTML/CSS of the design demo.

- **Rust core:** watch folders (`notify` crate), match file names against the folders you already organised, compute hashes, and store move history in SQLite. The download origin (`user.xdg.origin.url`) is an optional extra: Chrome does not always write it.
- **Tauri UI:** lightweight executables and web-technology design.
- **Rejected:** Electron (hundreds of MB, bad reputation on Linux), Python with Qt (hard to distribute, slower on large disks) and a 100% Rust UI (slower to build).

## 5. What makes it different

Rules come from what you do, not from what you type: the program learns from the folders you have already organised, and moves a new file where similar ones live. When it is not sure it asks instead of guessing. (Measured on a real folder with leave-one-out: ~96% correct on the files it moves by itself.)

| Tool | Does well | Doesn't do |
| --- | --- | --- |
| Nautilus, Dolphin | Browsing, favorites, recents | Doesn't sort what arrives or warn about copies |
| Everything, FSearch | Instant search by name | Doesn't organize anything |
| Hazel, `organize` | Move files by rules | You write the rules yourself |
| Spotlight, Raycast | Open things fast | Don't organize files |

**Four README pillars:**

1. **Fast:** Rust core and instant search.
2. **Adapts on its own:** learns rules, shows what you use most first and detects copies on arrival.
3. **Beautiful and comfortable:** Hyprland-style tiled panes, color per place and real previews.
4. **Customizable:** theme and shortcuts in a config file, with colors taken from the Hyprland theme or pywal.

## 6. Portfolio and paid version

The project is open source under GPL-3.0 from the first commit, and how to charge is decided once phase 2 has real users.

- **Open options:** donations (GitHub Sponsors, Ko-fi), charging for the ready-to-install binary (Aseprite model), or charging for extras such as Windows or AI.
- **Keep in mind:** if code from other people is accepted, their permission will be needed to change the license later.

## 7. Plan by phase

With 3 real hours per week, phase 1 adds up to about 53 hours: v0.1 (terminal) arrives around March and v0.2 (window) around April or May 2027.

| Milestone | What exists at the end | Hours |
| --- | --- | --- |
| 0. Setup | Rust installed, public repo with GPL-3.0 and README | ~6 h |
| 1. Watch | Program that reports when a file arrives in Downloads (`notify`) | ~8 h |
| 2. Understand the file | Reads origin when present, detects copies by size then SHA-256 | ~8 h |
| 3. Sort and learn | Move history in SQLite for Undo; suggests a folder from file names and type | ~10 h |
| 4. v0.1 (terminal) | Terminal command and desktop notifications with Undo; first release | ~6 h |
| Exam break (January) | Nothing | — |
| 5. v0.2 | "To sort" window with Tauri | ~15 h |

Hours are estimates; a week with more time moves the whole plan forward. In phase 1 the program learns from the folders you already organised; it does not yet watch moves made in other file managers (phase 2).
