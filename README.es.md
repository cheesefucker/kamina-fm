<p align="center">
  <img src="assets/kamina.svg" width="96" alt="Kamina">
</p>

<h1 align="center">Kamina</h1>

<p align="center">
  <a href="README.md">English</a> · <a href="README.ru.md">Русский</a> · <b>Español</b>
</p>

<p align="center">
  Un gestor de archivos para Linux ligero, rápido y bonito, con temas y atajos a tu gusto.<br>
  <a href="https://github.com/cheesefucker/kamina-fm/releases/latest"><b>⬇ Descargar la última versión</b></a>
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

## Qué hace

- **Se ve bien.** Su diseño sigue el de Nautilus e incluye 37 temas: Catppuccin, Rosé Pine, Gruvbox, Nord, Dracula, Tokyo Night, Everforest, Kanagawa, Solarized, Adwaita y más. El fondo puede ser transparente, por separado para los archivos y la barra lateral.
- **Es ligero.** Está escrito en Rust, sin GTK ni Qt. No consume CPU mientras no lo usas.
- **Se maneja con el teclado.** Puedes cambiar todos los atajos, también con secuencias como `g g`, y funcionan con cualquier distribución de teclado. Escribe una ruta con autocompletado, o simplemente empieza a escribir para buscar.
- **Trabaja con archivos comprimidos.** Comprime en ZIP, 7z y tar (gzip, xz, zstd), y los descomprime junto con bzip2, también los ZIP y 7z con contraseña. RAR, ISO y otros formatos menos comunes se descomprimen con `bsdtar`.
- **Entiende el panel táctil.** Dos dedos a la derecha para volver atrás, a la izquierda para avanzar.
- **Funciona con los dedos y con un lápiz.** Las listas se deslizan con inercia, mantener pulsado un archivo lo selecciona y en una tableta los controles son grandes. [Más sobre tabletas](#tabletas-y-lápiz)
- **Tiene lo de cada día.** Cuadrícula y lista, pestañas, miniaturas, marcadores, unidades, papelera, deshacer, una terminal en la carpeta actual y tus propios comandos en el menú.

Kamina también puede:

- mostrar un archivo con la barra espaciadora: imágenes, texto con colores, PDF o el contenido de un comprimido;
- renombrar muchos archivos a la vez, con números, fecha y reemplazos, viendo antes el resultado;
- buscar dentro de los archivos y filtrar por tipo, tamaño y fecha;
- abrir servidores SFTP y SMB, unidades cifradas con LUKS, y extraer memorias USB con seguridad;
- mostrar la velocidad y el tiempo restante al copiar, pausar la copia y comprobar antes el espacio;
- recordar la vista de cada carpeta, las carpetas frecuentes, los archivos recientes y las pestañas;
- poner dibujos en las carpetas según su nombre y contenido, con más de 600 para elegir a mano;
- mostrar qué ocupa espacio en el disco (`Ctrl+U`) y limpiar cachés, archivos de compilación, la papelera y archivos grandes;
- marcar los archivos cambiados en repositorios Git y mostrar la rama, los cambios, los commits y las ramas (`Ctrl+G`);
- mostrar las descargas del navegador y ser la ventana para elegir archivos en otros programas.

La interfaz está en español, inglés y ruso, según el idioma del sistema.

## Descargar

Abre la [**última versión**](https://github.com/cheesefucker/kamina-fm/releases/latest), baja hasta **Assets** y elige el archivo para tu sistema:

| Tu sistema | Archivo que debes descargar |
| --- | --- |
| Arch Linux | `kamina-…-x86_64.pkg.tar.zst` |
| Ubuntu 24.04+, Debian 13+, Linux Mint 22+ | `kamina_…_amd64.deb` |
| Otro Linux (Fedora, …) | `kamina-…-linux-x86_64.tar.gz` |

## Instalación

### Arch Linux

Este comando descarga la última versión y la instala. Ejecútalo de nuevo para actualizar:

```bash
curl -fLo /tmp/kamina.pkg.tar.zst "$(curl -fsSL https://api.github.com/repos/cheesefucker/kamina-fm/releases/latest | grep -o '"browser_download_url": *"[^"]*\.pkg\.tar\.zst' | cut -d'"' -f4)" && sudo pacman -U /tmp/kamina.pkg.tar.zst
```

O instala un archivo ya descargado:

```bash
sudo pacman -U ./kamina-…-x86_64.pkg.tar.zst
```

### Ubuntu / Debian / Linux Mint

Abre una terminal en la carpeta del archivo descargado y ejecuta:

```bash
sudo apt install ./kamina_*_amd64.deb
```

### Otro Linux

Descomprime el archivo y ejecuta el instalador. Se instala en tu carpeta personal, así que no hace falta `sudo`:

```bash
tar xf kamina-*-linux-x86_64.tar.gz
cd kamina-*-linux-x86_64
./install.sh
```

Para desinstalarlo: `./install.sh --uninstall`.

### Desde el código fuente

Necesitas [Rust](https://rustup.rs) y un compilador de C:

```bash
git clone https://github.com/cheesefucker/kamina-fm
cd kamina-fm
packaging/linux/install.sh
```

### Abrir las carpetas con Kamina por defecto

```bash
kamina --set-default
```

Desde entonces Kamina abre las carpetas, responde a «Mostrar en la carpeta» y elige archivos para los programas que usan el portal. Para que funcione la ventana de selección, vuelve a iniciar sesión. `kamina --unset-default` devuelve esas dos funciones a otros programas.

## Teclas útiles

| Teclas | Acción |
| --- | --- |
| `Ctrl+L`, `/`, `~` | Escribir una ruta; `Tab` la completa |
| cualquier letra | Buscar en esta carpeta |
| `Tab` | Seleccionar el archivo o resultado siguiente; `Shift+Tab`, el anterior |
| `Espacio` | Vista rápida; las flechas pasan de archivo |
| `Ctrl+Shift+P` | Buscar cualquier comando |
| `Ctrl+J` | Ir a una carpeta frecuente |
| `Ctrl+U` | Mostrar qué ocupa espacio |
| `Ctrl+Shift+F` | Buscar dentro de los archivos |
| `F2` | Renombrar uno o varios archivos |
| `Ctrl+Shift+D` / `Ctrl+M` | Duplicar / crear enlace |
| `F4`, `Ctrl+.` | Abrir una terminal aquí |
| `Backspace`, `Alt+←` / `Alt+→` | Atrás / adelante |
| `Alt+↑` | Carpeta superior |
| dos dedos a la derecha / izquierda | Atrás / adelante |
| `Ctrl+T` / `Ctrl+W` / `Ctrl+Shift+T` | Nueva pestaña / cerrar / reabrir la cerrada |
| `Ctrl+1` / `Ctrl+2` | Cuadrícula / lista |
| `Ctrl` + desplazamiento | Tamaño de los iconos |
| `Ctrl+Shift+E` / `Ctrl+Shift+A` | Extraer aquí / comprimir |
| `Ctrl+Z` / `Ctrl+Shift+Z` | Deshacer / rehacer |
| `F9` | Mostrar u ocultar la barra lateral |
| `Ctrl+,` / `F1` | Preferencias / todos los atajos |

Al arrastrar, los archivos se mueven dentro de la misma unidad y se copian a otra. Mantén `Ctrl` para copiar o `Shift` para mover. Los archivos se pueden arrastrar a otros programas y desde ellos, por ejemplo a un navegador o un chat.

## Tabletas y lápiz

| Gesto | Acción |
| --- | --- |
| tocar | Abrir |
| mantener pulsado | En modo tableta, seleccionar; después se añaden archivos tocándolos. Si no, abrir el menú |
| mantener y arrastrar | Mover archivos, también a otras ventanas |
| mantener pulsado un lugar vacío | Menú de la carpeta |
| deslizar a la derecha / izquierda | Atrás / adelante |
| separar / juntar dos dedos | Tamaño de los iconos |

El lápiz funciona como un ratón: selecciona dibujando un marco y su botón abre el menú. En modo tableta abre los archivos con un solo toque.

En modo tableta los controles son más grandes, y una barra debajo de los archivos copia, corta, renombra y elimina lo seleccionado. En ventanas estrechas la barra lateral se abre con un botón. El modo sigue por sí solo a [chili-shell](https://github.com/cheesefucker/chili-shell), incluido su gesto para volver desde el borde de la pantalla. Sin chili-shell se activa en **Preferencias** o en el archivo de ajustes:

```toml
[window]
touch = true
```

## Ajustes

Los temas, la opacidad y los iconos se cambian en **Preferencias** (`Ctrl+,`). Todo está en `~/.config/kamina/config.toml`, con cada opción explicada. Los cambios se aplican al guardar el archivo; solo la fuente, su grosor y el modo de dibujado necesitan reiniciar.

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

`kamina --list-actions` muestra los nombres de todas las acciones y `kamina --list-themes` todos los temas. `animations = false` desactiva las animaciones. El desenfoque detrás de una ventana transparente lo hace el compositor; en Hyprland es `decoration:blur`.

### El tema de chili-shell

Donde hay [chili-shell](https://github.com/cheesefucker/chili-shell), Kamina lo sigue por sí sola: `theme = "auto"` es el valor por defecto. `theme = "chili"` toma siempre los colores de [chili-shell](https://github.com/cheesefucker/chili-shell) y su aspecto: placas negras con grano, líneas finas y esquinas pequeñas. Las ventanas abiertas siguen cada cambio del fondo o de la paleta. El shell guarda sus colores cuando `programs`, en la sección `[theme]` de sus ajustes, nombra al menos un programa, por ejemplo `"kamina"`.

### Tu propio tema

Pon un archivo en `~/.config/kamina/themes/`. Su nombre es el identificador del tema:

```toml
name = "My Mocha"
inherits = "catppuccin-mocha"

[colors]
accent = "#f5c2e7"
folder = "#fab387"
```

Colores: `background`, `sidebar`, `surface`, `text`, `muted`, `accent`, `on_accent`, `folder`, `danger`. Sin `inherits`, los colores que falten se toman de Adwaita Dark. `lines = true` antes de `[colors]` dibuja líneas finas en lugar de rellenos, como en chili-shell, y `grain = true` pone en el fondo la textura de sus paneles.

## ¿Algo no funciona?

- **La ventana no es transparente.** Hace falta un controlador de Vulkan (`vulkan-radeon`, `vulkan-intel`, `nvidia-utils` en Arch, `mesa-vulkan-drivers` en Ubuntu) y un compositor.
- **No se montan las unidades.** Instala `udisks2`.
- **No se abren las carpetas de red.** Instala `gvfs` (en Ubuntu `gvfs-backends` y `gvfs-fuse`); para SMB en Arch también `gvfs-smb`.
- **No hay vista previa de PDF.** Instala `poppler` (en Ubuntu `poppler-utils`).
- **No se descomprime un RAR o un ISO.** Instala `bsdtar`: el paquete es `libarchive` en Arch y `libarchive-tools` en Ubuntu. Los RAR con contraseña no son compatibles.
- **Arrastrar archivos fuera de la ventana requiere Wayland.** Copiar y pegar archivos funciona en X11 y, en Wayland, con compositores que tengan el protocolo data-control (Hyprland, Sway, KDE).
- **Otra cosa**: [abre un issue](https://github.com/cheesefucker/kamina-fm/issues) y describe lo que pasó.

## 💖 Apoyar el proyecto

Kamina es gratis y seguirá siéndolo. Si te gusta, apoya el desarrollo con cripto:

| | |
|---|---|
| <img src="docs/donate/btc.png" width="90" alt="Código QR de la dirección Bitcoin"> | **₿ Bitcoin**<br>[`bc1qaz03zypnf7c9m5at5muvatxg3mjdm0c5832edh`](https://blockstream.info/address/bc1qaz03zypnf7c9m5at5muvatxg3mjdm0c5832edh) |
| <img src="docs/donate/eth.png" width="90" alt="Código QR de la dirección Ethereum"> | **Ξ Ethereum**<br>[`0x175d110451a5cf436d24055fC933625fCf73D65E`](https://etherscan.io/address/0x175d110451a5cf436d24055fC933625fCf73D65E) |

## Licencia

Kamina es software libre: puedes redistribuirlo y/o modificarlo bajo los términos de la GNU General Public License publicada por la Free Software Foundation, versión 3.

El texto completo está en el archivo [LICENSE](LICENSE). `vendor/iced_wgpu` es una copia modificada de una parte de [iced](https://iced.rs) y conserva su propia licencia MIT. `vendor/clipboard_wayland` se basa en [window_clipboard](https://github.com/hecrj/window_clipboard) y conserva la licencia Apache 2.0. Los dibujos de las carpetas provienen de [Material Symbols](https://github.com/google/material-design-icons) (Apache 2.0) y [Simple Icons](https://simpleicons.org) (CC0); los logotipos pertenecen a sus dueños.
