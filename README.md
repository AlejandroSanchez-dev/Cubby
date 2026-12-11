# Cubby

**The file manager that sorts itself: move something once and it learns.**

![Cubby moves a download to the folder where similar files live, then opens that folder from the notification](docs/cubby-demo.gif)

A Linux app written in Rust. It watches Downloads and Desktop and moves each new file to the folder where similar files already live, with Undo. It learns from the folders you have already organised, so there is nothing to configure. It works on your real folders: what you see in Cubby is the same as what you see with `ls`, Dolphin or Nautilus.

> Status: **v0.1** (terminal + desktop notifications). The "To sort" window arrives in v0.2.

## Install

**Arch / CachyOS** (build from source with the PKGBUILD in `contrib/aur`):

```bash
git clone https://github.com/AlejandroSanchez-dev/Cubby.git
cd Cubby/contrib/aur
makepkg -si
```

**Any distro** (requires a recent Rust toolchain):

```bash
git clone https://github.com/AlejandroSanchez-dev/Cubby.git
cd Cubby
cargo install --path crates/cubby-cli
```

## How it learns

Cubby learns from the folders you have already organised. It indexes the file names inside them, and a new file goes where similar names live (rare words weigh more than common ones; the file type alone never moves anything). If one folder clearly wins, the file is moved and you get a notification with **Undo**. If not, it waits and offers the most likely folders as buttons. No rules to write, and nothing is stored about your files: move a file by hand and Cubby learns from it, because it simply looks at what is on disk. Only a short move history (for Undo) is kept, in `~/.local/share/cubby`.

A name cannot tell what a brand-new subject is about, so there is an optional extra clue: the title of the page a download came from ([browser history](#browser-history-optional-off-by-default), off by default). Run `cubby explain file.pdf` any time to see why a file would go where it would.

## Usage

```bash
cubby                          # watch Downloads and Desktop, sort what arrives
cubby sort --dry-run           # show what Cubby would do with what is already in Downloads/Desktop
cubby sort                     # do it, once
cubby suggest file.pdf         # show where Cubby would put a file, without moving it
cubby explain file.pdf         # ...and why: which words point to which folder
cubby history                  # what Cubby did recently (and what you undid)
cubby config                   # settings in effect (see below)
cubby move file.pdf ~/Docs/PDF # move a file yourself (and remember its origin, if known)
cubby undo                     # put the last move back
cubby rules                    # list origin rules
cubby forget campus.uni.es     # forget an origin rule
```

By default Cubby learns from `~/Documents`, `~/Pictures`, `~/Videos` and `~/Music`. A folder needs at least 2 files before it can be suggested.

Every notification has **Undo** and **Open folder** (it opens your file manager with the file selected). When Cubby is not sure, the buttons are **Move to <folder>**.

## Settings

`cubby config init` creates `~/.config/cubby/config.toml`; every line is optional.

```toml
auto_move = true          # false: only suggest, never move on its own
notifications = true
browser_history = false   # see below
# watch  = ["~/Downloads", "~/Desktop"]
# roots  = ["~/Documents", "~/Pictures"]
# ignore = ["*.iso", "keep-*"]
```

`cubby config` shows what is in effect, and a typo in the file is reported instead of silently ignored. Restart the service after editing (`systemctl --user restart cubby`).

### Browser history (optional, off by default)

A file name cannot tell what a brand-new subject is about, but the page you downloaded it from can ("Software Engineering I - Campus Virtual"). With `browser_history = true` Cubby reads the download history of Chrome, Chromium, Brave, Vivaldi or Edge to get the **title of that page** and uses its words as extra clues.

- Read-only and local: the history file is copied to a temporary file, one row is read, the copy is deleted.
- Nothing from your history is stored or sent anywhere.
- Prefer to not even have the code? Build without it: `cargo install --path crates/cubby-cli --no-default-features`.
- Firefox is not supported yet.

## Start it automatically

As a systemd user service (works on Hyprland and any other desktop):

```bash
mkdir -p ~/.config/systemd/user
cp contrib/systemd/cubby.service ~/.config/systemd/user/
systemctl --user daemon-reload
systemctl --user enable --now cubby
```

Useful commands:

```bash
systemctl --user status cubby    # is it running?
journalctl --user -u cubby -f    # live log of what it does
systemctl --user restart cubby   # after updating the binary
systemctl --user disable --now cubby
```

Prefer a single line in `hyprland.conf`? Use the full path, because Hyprland does not have `~/.cargo/bin` in its `PATH`:

```
exec-once = ~/.cargo/bin/cubby watch
```

Do not use both at once.

## Roadmap

- **v0.1 (now):** the watcher, learning from names, notifications, settings, history and `explain`.
- **v0.2:** a small "To sort" window for what is waiting, instead of only notifications.
- **Later:** a full file manager on the same idea, with themes following your desktop colours (Hyprland, pywal), and learning from moves made in other file managers.

Cubby is young and has been tested on one setup (CachyOS, Hyprland, Chrome). Bug reports and ideas are very welcome in the [issues](https://github.com/AlejandroSanchez-dev/Cubby/issues).

## Safety rules

- It only moves files from input folders (Downloads and Desktop).
- It never touches anything already inside your folders.
- Everything can be undone; deleting means moving to the trash.

More detail in [docs/VISION.md](docs/VISION.md).

## License

GPL-3.0-or-later
