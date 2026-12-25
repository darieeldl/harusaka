<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo/logotipo-oscuro.svg">
    <img src="assets/logo/logotipo-claro.svg" alt="Harusaka" width="278" height="60">
  </picture>
</h1>

**English** · [Español](README.es.md)

**A beautiful Windows 11 desktop, the easy and light way. And you can pass it on to a friend.**

![A night desktop with a sakura clock, the date, a phrase and a music player](docs/img/pink-night.jpg)

**[Download for Windows 11](https://github.com/darieeldl/harusaka/releases/latest)** · Free and open source · No ads, no accounts, no tracking

Harusaka puts widgets on your desktop: clocks, a system monitor, the weather,
or an app search that opens with a shortcut. It works with whatever wallpaper
you have, animated ones included (Wallpaper Engine, Lively…), and the panels
are see-through, with the wallpaper blurred behind them.

- **Twenty widgets** to start with, installed with one click.
- **Make your own** in a visual editor, with no code.
- **Share your whole desktop** as a file. Whoever opens it sees it first, and
  their own is saved.
- **Safe by design:** widgets run no code, and you see which websites each one
  connects to before you use it.

## Try one of these

Install Harusaka, download one and double-click it. The wallpaper is included.

| ![Pink night](docs/img/pink-night.jpg) | ![Quiet forest](docs/img/quiet-forest.jpg) | ![Soft light](docs/img/soft-light.jpg) |
|:---:|:---:|:---:|
| [Pink night](https://github.com/darieeldl/harusaka/raw/main/desktops/pink-night.hdesk) | [Quiet forest](https://github.com/darieeldl/harusaka/raw/main/desktops/quiet-forest.hdesk) | [Soft light](https://github.com/darieeldl/harusaka/raw/main/desktops/soft-light.hdesk) |

The pictures show what’s in each file: published widgets, drawn by Harusaka with
sample song and weather.

## Actually lightweight

A single process, with no browser inside. Measured on a Windows 11 PC with a
clock and a system monitor on screen:

| | |
|---|---|
| Memory (private working set) | about 4.6 MB |
| CPU when idle | under 0.1% of one core |
| Size of Harusaka and Studio | 2.3 MB (plus the uninstaller) |

Each extra widget costs a few hundred KB. The full measurements and how they
were taken are in [CLAUDE.md](CLAUDE.md#mediciones-base) (in Spanish).

## Install

1. Download `Harusaka-<version>-instalador.exe` from
   [Releases](https://github.com/darieeldl/harusaka/releases).
2. Open it and pick your language. It doesn’t ask for administrator rights: it
   installs for your user only.

You need Windows 11 (64-bit).

> **Note:** Harusaka isn’t signed yet. Windows will show a blue warning
> (SmartScreen): click “More info” and then “Run anyway”. If *Smart App
> Control* is on, Windows won’t let you open it until it’s signed; we’re
> working on it. See [docs/FIRMA.md](docs/FIRMA.md) (in Spanish).

## Use

- **Move a widget:** drag it. Right-click for its options: settings, a light,
  dark or colored background and its transparency, another copy, remove it, or
  lock its position.
- **Notes** (add it from “Widgets” in Studio): write something with a click or
  with `Alt+N`. It saves by itself, in a text file on your PC.
- **Search:** `Alt+Space` opens apps or searches the web. You can change the
  shortcut in Harusaka Studio.
- **Harusaka Studio** (in the Start menu or from the tray icon): your widgets
  on a miniature of your desktop, a gallery to add more, and the settings, such
  as the language or starting with Windows.
- **Several desktops:** keep more than one arrangement and switch between them
  in Studio. **Share** puts yours in a `.hdesk` file: the widgets, their places
  and colors, and your wallpaper only if you choose. It never includes your
  notes, your city or your files. Whoever opens it sees it first, and their own
  desktop is saved.
- **Install a widget:** double-click a `.hwidget` file, or choose “Install
  widget…” from the tray icon.

Harusaka comes in English and Spanish. Change it any time in Studio,
under Settings > Language.

## Make widgets

A widget is a `.hwidget` file: a zip with a `widget.json` that describes which
data it uses and how to draw it, plus its images. It runs no code, and it can
only connect to the domains it declares.

- **No coding:** in Harusaka Studio, “Widgets” > “Create widget”. Choose where
  to start, add pieces (time, weather, images, graphs…) and change each one with
  a click. It saves by itself, shows up on your desktop, and you can share it as
  a file.
- **With your AI, or writing it:** the editor’s “Code & AI” button prepares the
  instructions to ask whichever AI you use (Studio doesn’t connect to any), and
  shows the `widget.json` next to the drawing so you can change it by hand.
- By hand: [Your first widget](docs/first-widget.md), a clock in a few
  minutes. Harusaka reloads the widget every time you save its `widget.json`,
  and if something is wrong it tells you the line and column.
- Share it in the [widget catalog](https://github.com/darieeldl/harusaka-widgets),
  and anyone can install it from Studio.
- Shared desktops: [docs/hdesk-v1.md](docs/hdesk-v1.md) (in Spanish).
- The format, version 1: [docs/hwidget-v1.md](docs/hwidget-v1.md) (in Spanish
  for now). It’s stable: future versions of Harusaka will keep reading format 1
  widgets.
- Examples to start from: [examples/](examples/).

## Build

With stable Rust (`stable-msvc`):

```
cargo build --release --workspace
```

The installer is built with [Inno Setup 6](https://jrsoftware.org/isinfo.php):
`powershell -ExecutionPolicy Bypass -File installer\build.ps1`.

Roadmap: [docs/PROXIMOS-PASOS.md](docs/PROXIMOS-PASOS.md) (in Spanish).

## Privacy

No telemetry. Harusaka connects to the internet only for:

- The data of the widgets that ask for it (for example, the weather from
  [Open-Meteo](https://open-meteo.com/)), and only to the domains each widget
  declares.
- Finding a city, when you type one in a widget’s settings (Open-Meteo).
- The widget catalog on GitHub, when you open it in Studio.
- Once a day, asking GitHub whether there’s a new version of Harusaka or of
  your widgets. You can turn this off in Harusaka Studio > Settings.

## The mejiro

<img src="assets/mascota/mejiro-rama.svg" alt="A pixel-art mejiro perched on a cherry branch" width="120" height="120" align="left">

Harusaka’s mascot is a mejiro, or Japanese white-eye: the little green bird
with a white ring around its eye that visits Japan’s cherry trees in spring.
You’ll meet it in Harusaka Studio, waving hello the first time, searching when
there are no results, or asleep when Harusaka isn’t running.

<br clear="left">

## License

- Harusaka and Harusaka Studio: [GPL-3.0](LICENSE).
- The `.hwidget` format and the examples: [Apache-2.0](examples/LICENSE).
- The logo: you can use it to talk about Harusaka, but not in other programs or
  in modified versions (see [assets/logo/LICENSE](assets/logo/LICENSE)). The
  same goes for the mejiro (see [assets/mascota/LICENSE](assets/mascota/LICENSE)).
