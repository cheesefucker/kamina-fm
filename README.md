# Kamina

A light, fast and themeable file manager for Linux, written in Rust with
[iced](https://iced.rs). It looks like Nautilus but does not need GTK or Qt.

- Grid and list views, tabs, thumbnails, drag and drop inside the window, undo
- Packs and unpacks archives: ZIP, 7z and tar with gzip, xz, zstd or bzip2, also with passwords
- Two-finger swipes go back and forward; short animations that can be turned off
- 37 bundled themes: Adwaita, Catppuccin, Rosé Pine, Gruvbox, Nord, Dracula, Tokyo Night,
  Everforest, Kanagawa, Solarized and more
- Your own themes in small TOML files, with inheritance
- Separate background opacity for the files and the sidebar
- Every shortcut can be changed, including sequences like `g g`; shortcuts work in any
  keyboard layout
- Type a path with completion, open a terminal in the current folder, add your own commands

## Install

```sh
./install.sh
```

This builds the program and copies it to `~/.local`. Set `PREFIX` to install elsewhere.

`xdg-open` opens files, `lsblk` and `udisksctl` list and mount drives. Any installed
freedesktop thumbnailer (for example `ffmpegthumbnailer` for videos) is picked up.
RAR, ISO and other rare archives are unpacked with `bsdtar` (package `libarchive`).

## Getting around

| Shortcut | Action |
| --- | --- |
| `Ctrl+L`, `/` or `~` | Type a path; `Tab` completes, arrows choose |
| any letter | Search in this folder and below |
| `F4` or `Ctrl+.` | Open a terminal here |
| `Backspace`, `Alt+Left` / `Alt+Up` | Back / parent folder |
| `Ctrl+T`, `Ctrl+W` | New tab, close tab |
| `Ctrl+1`, `Ctrl+2`, `Ctrl+Scroll` | Grid, list, zoom |
| Two fingers right / left | Back (or parent folder) / forward |
| `Ctrl+Shift+E`, `Ctrl+Shift+A` | Extract here, compress |
| `Ctrl+Z` | Undo |
| `Ctrl+,`, `F1` | Preferences, all shortcuts |

Dragging moves files on the same drive and copies them to another one. Hold `Ctrl` to
copy or `Shift` to move.

## Configuration

`~/.config/kamina/config.toml` is created on the first start with every option
explained. Changes apply when you save the file.

```toml
theme = "rose-pine"
animations = true

[window]
opacity = 0.85
sidebar_opacity = 0.7

[font]
family = "JetBrains Mono"
weight = "medium"
size = 16

[keys]
cursor-down = ["down", "j"]
go-top = ["home", "g g"]

[[commands]]
name = "Open in Zed"
run = "zed {files}"
key = "ctrl+e"
```

`kamina --list-actions` prints all action names, `kamina --list-themes` all themes.

Blur behind a transparent window comes from the compositor. In Hyprland it is
`decoration:blur`.

### Themes

Put a file in `~/.config/kamina/themes/`; its name is the theme id.

```toml
name = "My Mocha"
inherits = "catppuccin-mocha"

[colors]
accent = "#f5c2e7"
folder = "#fab387"
```

Colors: `background`, `sidebar`, `surface`, `text`, `muted`, `accent`, `on_accent`,
`folder`, `danger`. Without `inherits`, missing colors come from Adwaita Dark.

## Limits

- Files cannot be dragged to or from other windows yet. Copy and paste works.
- Sharing copied files with other programs needs a Wayland compositor with a data-control
  protocol (Hyprland, Sway, KDE). Copied files leave the clipboard when Kamina closes.
- Password protected ZIP and 7z archives can be opened, but not created. Protected RAR
  archives are not supported.
- No network locations (SFTP, SMB) unless they are mounted as folders.
