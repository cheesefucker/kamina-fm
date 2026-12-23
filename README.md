<p align="center">
  <img src="assets/kamina.svg" width="96" alt="Kamina">
</p>

<h1 align="center">Kamina</h1>

<p align="center">
  <b>English</b> · <a href="README.ru.md">Русский</a> · <a href="README.es.md">Español</a>
</p>

<p align="center">
  A light, fast and beautiful file manager for Linux, with themes and shortcuts you can make your own.<br>
  <a href="https://github.com/cheesefucker/kamina-fm/releases/latest"><b>⬇ Download the latest version</b></a>
</p>

<p align="center">
  <img src="docs/screenshots/demo-1.gif" width="75%" alt="Kamina">
</p>

<p align="center">
  <img src="docs/screenshots/demo-2.gif" width="75%" alt="Kamina">
</p>

<p align="center">
  <img src="docs/screenshots/demo-3.gif" width="75%" alt="Kamina">
</p>

## What it does

- **Looks good.** The layout follows Nautilus, with 37 built-in themes: Catppuccin, Rosé Pine, Gruvbox, Nord, Dracula, Tokyo Night, Everforest, Kanagawa, Solarized, Adwaita and more. The background can be transparent, separately for the files and the sidebar.
- **Is light.** Written in Rust, without GTK or Qt. It uses no CPU while you are not touching it.
- **Is driven from the keyboard.** Every shortcut can be changed, including sequences like `g g`, and they work in any keyboard layout. Type a path with completion, or just start typing to search.
- **Handles archives.** Packs ZIP, 7z and tar (gzip, xz, zstd), and unpacks them along with bzip2, also when ZIP and 7z are protected by a password. RAR, ISO and other rare formats are unpacked with `bsdtar`.
- **Understands a touchpad.** Two fingers to the right go back, to the left go forward.
- **Works with fingers and a pen.** Lists scroll and glide, holding a file selects it, and a tablet gets large controls. [More about tablets](#tablets-and-a-pen)
- **Has the everyday things.** Grid and list, tabs, thumbnails, bookmarks, drives, trash, undo, a terminal in the current folder and your own commands in the menu.

Kamina can also:

- show a file on Space: a picture, highlighted text, a PDF or what is in an archive;
- rename many files at once, with numbers, the date and replacements, showing the result first;
- search inside files and narrow a search by type, size and date;
- open SFTP and SMB servers and LUKS encrypted drives, and remove USB drives safely;
- show the speed and time left of a copy, pause it, and check for free space beforehand;
- remember the view of single folders, frequent folders, recent files and tabs;
- put pictures on folders by their names and contents, with over 600 to choose from by hand;
- show what takes up space on a drive (`Ctrl+U`) and clean up caches, build files, the trash and large files;
- mark changed files in Git repositories and show the branch, changes, commits and branches (`Ctrl+G`);
- show downloads from a browser and be the window where other programs choose files.

The interface is in English, Russian and Spanish, following the language of the system.

## Download

Open the [**latest release**](https://github.com/cheesefucker/kamina-fm/releases/latest), scroll to **Assets** and take the file for your system:

| Your system | File to download |
| --- | --- |
| Arch Linux | `kamina-…-x86_64.pkg.tar.zst` |
| Ubuntu 24.04+, Debian 13+, Linux Mint 22+ | `kamina_…_amd64.deb` |
| Any other Linux (Fedora, …) | `kamina-…-linux-x86_64.tar.gz` |

## Install

### Arch Linux

This downloads the latest release and installs it. Run it again to update:

```bash
curl -fLo /tmp/kamina.pkg.tar.zst "$(curl -fsSL https://api.github.com/repos/cheesefucker/kamina-fm/releases/latest | grep -o '"browser_download_url": *"[^"]*\.pkg\.tar\.zst' | cut -d'"' -f4)" && sudo pacman -U /tmp/kamina.pkg.tar.zst
```

Or install a file you have downloaded:

```bash
sudo pacman -U ./kamina-…-x86_64.pkg.tar.zst
```

### Ubuntu / Debian / Linux Mint

Open a terminal in the folder with the downloaded file and run:

```bash
sudo apt install ./kamina_*_amd64.deb
```

### Other Linux

Unpack the archive and run the installer. It installs to your home folder, so `sudo` is not needed:

```bash
tar xf kamina-*-linux-x86_64.tar.gz
cd kamina-*-linux-x86_64
./install.sh
```

To uninstall: `./install.sh --uninstall`.

### From source

You need [Rust](https://rustup.rs) and a C compiler:

```bash
git clone https://github.com/cheesefucker/kamina-fm
cd kamina-fm
packaging/linux/install.sh
```

### Open folders with Kamina by default

```bash
kamina --set-default
```

Kamina then opens folders, answers "Show in folder" and chooses files for programs that use the portal. Log in again for the file chooser to work. `kamina --unset-default` gives showing and choosing files back to other programs.

## Useful keys

| Keys | Action |
| --- | --- |
| `Ctrl+L`, `/`, `~` | Type a path; `Tab` completes it |
| any letter | Search in this folder |
| `Tab` | Select the next file or search result; `Shift+Tab` the previous one |
| `Space` | Quick look; the arrows step through files |
| `Ctrl+Shift+P` | Find any command |
| `Ctrl+J` | Go to a frequent folder |
| `Ctrl+U` | Show what takes up space |
| `Ctrl+Shift+F` | Search inside files |
| `F2` | Rename one or many files |
| `Ctrl+Shift+D` / `Ctrl+M` | Duplicate / create a link |
| `F4`, `Ctrl+.` | Open a terminal here |
| `Backspace`, `Alt+←` / `Alt+→` | Back / forward |
| `Alt+↑` | Parent folder |
| two fingers right / left | Back / forward |
| `Ctrl+T` / `Ctrl+W` / `Ctrl+Shift+T` | New tab / close tab / reopen it |
| `Ctrl+1` / `Ctrl+2` | Grid / list |
| `Ctrl` + scroll | Icon size |
| `Ctrl+Shift+E` / `Ctrl+Shift+A` | Extract here / compress |
| `Ctrl+Z` / `Ctrl+Shift+Z` | Undo / redo |
| `F9` | Show or hide the sidebar |
| `Ctrl+,` / `F1` | Preferences / all shortcuts |

Dragging moves files on the same drive and copies them to another one. Hold `Ctrl` to copy or `Shift` to move. Files can be dragged to other programs and from them, for example into a browser or a chat.

## Tablets and a pen

| Gesture | Action |
| --- | --- |
| tap | Open |
| hold | Tablet mode: select, then add files with taps. Otherwise: open the menu |
| hold and drag | Move files, also to other windows |
| hold an empty place | Menu of the folder |
| swipe right / left | Back / forward |
| two fingers apart / together | Size of the icons |

A pen works like a mouse: it selects by drawing a frame, and its button opens the menu. In tablet mode it opens files with one tap.

In tablet mode controls are larger, and a bar below the files copies, moves, renames and deletes what is selected. Narrow windows show the sidebar on demand. The mode follows [chili-shell](https://github.com/cheesefucker/chili-shell) by itself, including its swipe back from the edge of the screen. Without chili-shell turn it on in **Preferences** or in the settings file:

```toml
[window]
touch = true
```

## Settings

Themes, opacity and icons can be changed in **Preferences** (`Ctrl+,`). Everything is in `~/.config/kamina/config.toml`, where each option is explained. Changes apply when you save the file; only the font family, its weight and the renderer need a restart.

```toml
theme = "rose-pine"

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

`kamina --list-actions` prints the names of all actions, `kamina --list-themes` all themes. `animations = false` turns the animations off. Blur behind a transparent window comes from the compositor; in Hyprland it is `decoration:blur`.

### The theme of chili-shell

Where [chili-shell](https://github.com/cheesefucker/chili-shell) runs, Kamina follows it by itself: `theme = "auto"` is the default. `theme = "chili"` always takes the colors of [chili-shell](https://github.com/cheesefucker/chili-shell) and its look: black plates with a grain, thin lines and small corners. Open windows follow every change of the wallpaper or the palette. The shell writes its colors down when `programs` in the `[theme]` section of its settings names at least one program, for example `"kamina"`.

### Your own theme

Put a file in `~/.config/kamina/themes/`. Its name is the theme id:

```toml
name = "My Mocha"
inherits = "catppuccin-mocha"

[colors]
accent = "#f5c2e7"
folder = "#fab387"
```

Colors: `background`, `sidebar`, `surface`, `text`, `muted`, `accent`, `on_accent`, `folder`, `danger`. Without `inherits`, missing colors come from Adwaita Dark. `lines = true` above `[colors]` draws thin lines instead of shades, as in chili-shell, and `grain = true` puts the texture of its panels on the background.

## Something not working?

- **The window is not transparent.** Transparency needs a Vulkan driver (`vulkan-radeon`, `vulkan-intel`, `nvidia-utils` on Arch, `mesa-vulkan-drivers` on Ubuntu) and a compositor.
- **Drives are not mounted.** Install `udisks2`.
- **Network folders do not open.** Install `gvfs` (on Ubuntu `gvfs-backends` and `gvfs-fuse`), and for SMB on Arch also `gvfs-smb`.
- **PDF files have no preview.** Install `poppler` (on Ubuntu `poppler-utils`).
- **A RAR or ISO is not unpacked.** Install `bsdtar`: the package is `libarchive` on Arch and `libarchive-tools` on Ubuntu. RAR files with a password are not supported.
- **Dragging files out of the window needs Wayland.** Copying and pasting files works on X11, and on Wayland in compositors with a data-control protocol (Hyprland, Sway, KDE).
- **Something else**: [open an issue](https://github.com/cheesefucker/kamina-fm/issues) and describe what happened.

## 💖 Support the project

Kamina is free and stays free. If you like it, you can support development with crypto:

| | |
|---|---|
| <img src="docs/donate/btc.png" width="90" alt="Bitcoin address QR code"> | **₿ Bitcoin**<br>[`bc1qaz03zypnf7c9m5at5muvatxg3mjdm0c5832edh`](https://blockstream.info/address/bc1qaz03zypnf7c9m5at5muvatxg3mjdm0c5832edh) |
| <img src="docs/donate/eth.png" width="90" alt="Ethereum address QR code"> | **Ξ Ethereum**<br>[`0x175d110451a5cf436d24055fC933625fCf73D65E`](https://etherscan.io/address/0x175d110451a5cf436d24055fC933625fCf73D65E) |

## License

Kamina is free software: you can redistribute it and/or modify it under the terms of the GNU General Public License as published by the Free Software Foundation, version 3 of the License.

See the [LICENSE](LICENSE) file for the full text. `vendor/iced_wgpu` is a modified copy of a part of [iced](https://iced.rs) and keeps its own MIT license. `vendor/clipboard_wayland` is based on [window_clipboard](https://github.com/hecrj/window_clipboard) and keeps the Apache 2.0 license. The pictures on folders come from [Material Symbols](https://github.com/google/material-design-icons) (Apache 2.0) and [Simple Icons](https://simpleicons.org) (CC0); logos belong to their owners.
