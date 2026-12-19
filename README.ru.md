<p align="center">
  <img src="assets/kamina.svg" width="96" alt="Kamina">
</p>

<h1 align="center">Kamina</h1>

<p align="center">
  <a href="README.md">English</a> · <b>Русский</b> · <a href="README.es.md">Español</a>
</p>

<p align="center">
  Лёгкий, быстрый и красивый файловый менеджер для Linux, с темами и горячими клавишами под себя.<br>
  <a href="https://github.com/cheesefucker/kamina-fm/releases/latest"><b>⬇ Скачать последнюю версию</b></a>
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

## Что умеет

- **Красиво выглядит.** Интерфейс в духе Nautilus и 37 встроенных тем: Catppuccin, Rosé Pine, Gruvbox, Nord, Dracula, Tokyo Night, Everforest, Kanagawa, Solarized, Adwaita и другие. Фон можно сделать прозрачным, отдельно для файлов и боковой панели.
- **Мало весит и быстро работает.** Написан на Rust, без GTK и Qt. Пока ты его не трогаешь, процессор не нагружает.
- **Управляется с клавиатуры.** Любую клавишу можно поменять, есть последовательности вроде `g g`, и всё работает в любой раскладке. Путь можно набрать текстом с автодополнением, а для поиска достаточно начать печатать.
- **Работает с архивами.** Упаковывает ZIP, 7z и tar (gzip, xz, zstd), распаковывает их же и bzip2, в том числе ZIP и 7z с паролем. RAR, ISO и другие редкие форматы распаковывает через `bsdtar`.
- **Понимает тачпад.** Два пальца вправо — назад, влево — вперёд.
- **Умеет всё повседневное.** Плитка и список, вкладки, миниатюры, закладки, диски, корзина, отмена действий, терминал в текущей папке и свои команды в меню.

> Интерфейс программы на английском.

## Скачать

Открой [**последний релиз**](https://github.com/cheesefucker/kamina-fm/releases/latest), пролистай до **Assets** и выбери файл для своей системы:

| Твоя система | Какой файл скачать |
| --- | --- |
| Arch Linux | `kamina-…-x86_64.pkg.tar.zst` |
| Ubuntu 24.04+, Debian 13+, Linux Mint 22+ | `kamina_…_amd64.deb` |
| Другой Linux (Fedora, …) | `kamina-…-linux-x86_64.tar.gz` |

## Установка

### Arch Linux

Команда скачает последний релиз и установит его. Для обновления запусти её ещё раз:

```bash
curl -fLo /tmp/kamina.pkg.tar.zst "$(curl -fsSL https://api.github.com/repos/cheesefucker/kamina-fm/releases/latest | grep -o '"browser_download_url": *"[^"]*\.pkg\.tar\.zst' | cut -d'"' -f4)" && sudo pacman -U /tmp/kamina.pkg.tar.zst
```

Или установи уже скачанный файл:

```bash
sudo pacman -U ./kamina-…-x86_64.pkg.tar.zst
```

### Ubuntu / Debian / Linux Mint

Открой терминал в папке со скачанным файлом и выполни:

```bash
sudo apt install ./kamina_*_amd64.deb
```

### Другой Linux

Распакуй архив и запусти установщик. Он ставит программу в домашнюю папку, `sudo` не нужен:

```bash
tar xf kamina-*-linux-x86_64.tar.gz
cd kamina-*-linux-x86_64
./install.sh
```

Удалить: `./install.sh --uninstall`.

### Из исходников

Нужны [Rust](https://rustup.rs) и компилятор C:

```bash
git clone https://github.com/cheesefucker/kamina-fm
cd kamina-fm
packaging/linux/install.sh
```

### Открывать папки в Kamina по умолчанию

```bash
xdg-mime default kamina.desktop inode/directory
```

## Полезные клавиши

| Клавиши | Действие |
| --- | --- |
| `Ctrl+L`, `/`, `~` | Набрать путь; `Tab` дополняет |
| любая буква | Поиск в этой папке |
| `F4`, `Ctrl+.` | Открыть здесь терминал |
| `Backspace`, `Alt+←` / `Alt+→` | Назад / вперёд |
| `Alt+↑` | Родительская папка |
| два пальца вправо / влево | Назад / вперёд |
| `Ctrl+T` / `Ctrl+W` | Новая вкладка / закрыть вкладку |
| `Ctrl+1` / `Ctrl+2` | Плитка / список |
| `Ctrl` + прокрутка | Размер значков |
| `Ctrl+Shift+E` / `Ctrl+Shift+A` | Распаковать сюда / упаковать |
| `Ctrl+Z` | Отменить |
| `F9` | Показать или скрыть боковую панель |
| `Ctrl+,` / `F1` | Настройки / все клавиши |

Перетаскивание перемещает файлы в пределах диска и копирует на другой диск. С `Ctrl` файлы копируются, с `Shift` — перемещаются. Файлы можно перетаскивать в другие программы и из них, например в браузер или чат.

## Настройка

Темы, прозрачность и значки меняются в окне **Preferences** (`Ctrl+,`). Все настройки лежат в `~/.config/kamina/config.toml`, каждая там описана. Изменения применяются при сохранении файла; перезапуск нужен только для шрифта, его толщины и способа отрисовки.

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

`kamina --list-actions` покажет названия всех действий, `kamina --list-themes` — все темы. `animations = false` отключает анимации. Размытие за прозрачным окном делает композитор, в Hyprland это `decoration:blur`.

### Своя тема

Положи файл в `~/.config/kamina/themes/`. Его имя станет именем темы:

```toml
name = "My Mocha"
inherits = "catppuccin-mocha"

[colors]
accent = "#f5c2e7"
folder = "#fab387"
```

Цвета: `background`, `sidebar`, `surface`, `text`, `muted`, `accent`, `on_accent`, `folder`, `danger`. Без `inherits` недостающие цвета берутся из Adwaita Dark.

## Что-то не работает?

- **Окно непрозрачное.** Для прозрачности нужны драйвер Vulkan (`vulkan-radeon`, `vulkan-intel`, `nvidia-utils` в Arch, `mesa-vulkan-drivers` в Ubuntu) и композитор.
- **Не подключаются диски.** Установи `udisks2`.
- **Не распаковывается RAR или ISO.** Установи `bsdtar`: в Arch это пакет `libarchive`, в Ubuntu — `libarchive-tools`. RAR с паролем не поддерживается.
- **Перетаскивать файлы из окна можно только на Wayland.** Для копирования и вставки файлов нужен композитор с протоколом data-control (Hyprland, Sway, KDE).
- **Что-то другое**: [создай issue](https://github.com/cheesefucker/kamina-fm/issues) и опиши, что случилось.

## 💖 Поддержать проект

Kamina бесплатная и останется такой. Если она тебе нравится, поддержи разработку криптой:

| | |
|---|---|
| <img src="docs/donate/btc.png" width="90" alt="QR-код адреса Bitcoin"> | **₿ Bitcoin**<br>[`bc1qaz03zypnf7c9m5at5muvatxg3mjdm0c5832edh`](https://blockstream.info/address/bc1qaz03zypnf7c9m5at5muvatxg3mjdm0c5832edh) |
| <img src="docs/donate/eth.png" width="90" alt="QR-код адреса Ethereum"> | **Ξ Ethereum**<br>[`0x175d110451a5cf436d24055fC933625fCf73D65E`](https://etherscan.io/address/0x175d110451a5cf436d24055fC933625fCf73D65E) |

## Лицензия

Kamina — свободное ПО: вы можете распространять и/или изменять его на условиях GNU General Public License, опубликованной Фондом свободного ПО, версии 3.

Полный текст — в файле [LICENSE](LICENSE). `vendor/iced_wgpu` — изменённая копия части [iced](https://iced.rs), у неё своя лицензия MIT. `vendor/clipboard_wayland` сделана на основе [window_clipboard](https://github.com/hecrj/window_clipboard) и сохраняет лицензию Apache 2.0.
