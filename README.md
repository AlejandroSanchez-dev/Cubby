# Cubby

**A file sorter for Linux that learns where things go. Move a file once and it remembers.**

![Cubby moves a download to the folder where similar files live, then opens that folder from the notification](docs/cubby-demo.gif)

Cubby watches your Downloads and Desktop and moves each new file to the folder where similar files already are. You get a notification with Undo. There is nothing to configure: it looks at the folders you have already organised and works from there. It uses your real folders, so what Cubby shows is exactly what `ls`, Dolphin or Nautilus show.

It is written in Rust. Right now it is v0.1: terminal plus desktop notifications. A "To sort" window comes in v0.2.

## Install

**Arch / CachyOS** (builds from the PKGBUILD in `contrib/aur`):

```bash
git clone https://github.com/AlejandroSanchez-dev/Cubby.git
cd Cubby/contrib/aur
makepkg -si
```

**Any other distro** (needs a recent Rust toolchain):

```bash
git clone https://github.com/AlejandroSanchez-dev/Cubby.git
cd Cubby
cargo install --path crates/cubby-cli
```

## How it works

Cubby reads the file names inside your organised folders. When a new file arrives, it goes to the folder with the most similar names. Rare words count more than common ones, and the file type alone never moves anything.

If one folder clearly wins, the file is moved and you can Undo from the notification. If it is not sure, it moves nothing and offers the most likely folders as buttons.

It keeps no database of your files. If you move a file by hand, Cubby learns from it because it just looks at what is on disk. The only thing it stores is a short move history for Undo, in `~/.local/share/cubby`.

A name sometimes says nothing about a new subject, so there is an optional extra clue: the title of the page the file was downloaded from (see [browser history](#browser-history-optional)). To see why Cubby would put a file somewhere, run `cubby explain file.pdf`.

## Usage

```bash
cubby                          # watch Downloads and Desktop and sort what arrives
cubby sort --dry-run           # show what it would do with what is already there
cubby sort                     # do it, once
cubby suggest file.pdf         # where would this go? (moves nothing)
cubby explain file.pdf         # same, plus which words point to which folder
cubby history                  # recent moves, and what you undid
cubby config                   # settings in effect
cubby move file.pdf ~/Docs/PDF # move a file yourself
cubby undo                     # put the last move back
cubby rules                    # list origin rules
cubby forget campus.uni.es     # forget an origin rule
```

By default it learns from `~/Documents`, `~/Pictures`, `~/Videos` and `~/Music`. A folder needs at least 2 files before Cubby will suggest it.

Notifications have **Undo** and **Open folder** (opens your file manager with the file selected). When Cubby is unsure, the buttons are **Move to <folder>**.

## Settings

`cubby config init` creates `~/.config/cubby/config.toml`. Every line is optional.

```toml
auto_move = true          # false: only suggest, never move
notifications = true
browser_history = false   # see below
# watch  = ["~/Downloads", "~/Desktop"]
# roots  = ["~/Documents", "~/Pictures"]
# ignore = ["*.iso", "keep-*"]
```

`cubby config` shows what is in effect, and a typo in the file gives an error instead of being ignored. After editing, restart with `systemctl --user restart cubby`.

### Browser history (optional)

Off by default. With `browser_history = true`, Cubby reads the download history of Chrome, Chromium, Brave, Vivaldi or Edge and uses the title of the page a file came from as an extra clue ("Software Engineering I - Campus Virtual", for example).

- It only reads. The history file is copied to a temp file, one row is read, and the copy is deleted.
- Nothing is stored or sent anywhere.
- If you would rather not have the code at all: `cargo install --path crates/cubby-cli --no-default-features`.
- Firefox is not supported yet.

## Run it at login

As a systemd user service (works on Hyprland and any other desktop):

```bash
mkdir -p ~/.config/systemd/user
cp contrib/systemd/cubby.service ~/.config/systemd/user/
systemctl --user daemon-reload
systemctl --user enable --now cubby
```

Handy commands:

```bash
systemctl --user status cubby    # running?
journalctl --user -u cubby -f    # live log
systemctl --user restart cubby   # after updating the binary
systemctl --user disable --now cubby
```

If you prefer a line in `hyprland.conf`, use the full path, since Hyprland does not have `~/.cargo/bin` in its `PATH`:

```
exec-once = ~/.cargo/bin/cubby watch
```

Use one or the other, not both.

## Safety

- It only moves files out of the input folders (Downloads and Desktop).
- It never touches files already inside your folders.
- Everything can be undone, and deleting means moving to the trash.

More in [docs/VISION.md](docs/VISION.md).

## Roadmap

- **v0.1 (now):** watcher, learning from names, notifications, settings, history, `explain`.
- **v0.2:** a small "To sort" window for files waiting for you, instead of only notifications.
- **Later:** a full file manager built on the same idea, with themes that follow your desktop colours (Hyprland, pywal), and learning from moves made in other file managers.

Cubby is young and I have only tested it on one setup (CachyOS, Hyprland, Chrome). If something breaks or you have an idea, open an [issue](https://github.com/AlejandroSanchez-dev/Cubby/issues).

## License

GPL-3.0-or-later
