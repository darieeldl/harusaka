# Your first widget

**English** · [Español](primer-widget.md)

A Harusaka widget is a text file, `widget.json`, that says which data it uses
and how to draw it. There’s nothing to program or compile. This guide makes a
clock in a few minutes; the full reference is the
[`.hwidget` format, version 1](hwidget-v1.md) (in Spanish for now).

> **Rather not write files?** In Harusaka Studio, “Widgets” > “Create widget”
> does the same with clicks, and prepares the file to share too. Its
> “Code & AI” button shows the file next to the drawing and prepares the
> instructions to ask your AI for it. This guide is
> for making it by hand, with everything the format allows.

## 1. Create the folder

1. Press Win + R, type `%APPDATA%\Harusaka\widgets` and press Enter. This is
   where your widgets live: each subfolder is one widget.
2. Create a new folder inside it, for example `my-clock`.
3. In that folder, create a `widget.json` file with any text editor (Notepad
   works; [Visual Studio Code](https://code.visualstudio.com) points out JSON
   mistakes as you type).

## 2. Write the widget

Copy this into `widget.json` and save:

```json
{
  "format": 1,
  "id": "dev.yourname.my-clock",
  "name": "My clock",
  "version": "1.0.0",
  "description": "The time and the date.",
  "author": "Your name",
  "size": { "w": 260, "h": 120 },
  "data": {
    "now": { "provider": "time", "every": "1m" }
  },
  "ui": {
    "type": "column",
    "children": [
      { "type": "text", "value": "{{now.hh}}:{{now.mm}}", "style": "display" },
      { "type": "text", "value": "{{now.date_long}}", "style": "caption" }
    ]
  }
}
```

Harusaka notices when you save: in a moment the widget appears on your
desktop, with nothing to restart. Drag it wherever you like.

What each part does:

- `data` says where the data comes from. Here, a source called `now` with the
  time, updated every minute (`"1m"`).
- `ui` says how to draw it: a `column` with two texts.
- `{{now.hh}}` is replaced with the hour from the `now` source. Any piece of
  data is used the same way: `{{source.field}}`.
- `style` is the size and weight of the text: `display` (large), `title`,
  `body` (the normal one, if you don’t set any) and `caption` (small and
  dimmed).

## 3. Change it and save

Every time you save, Harusaka reloads the widget. Try this:

- Add the seconds: change `"every": "1m"` to `"1s"` and add a third text with
  `"{{now.ss}}"`. To put it next to the time, place both in a `row`:

  ```json
  { "type": "row", "children": [
    { "type": "text", "value": "{{now.hh}}:{{now.mm}}", "style": "display" },
    { "type": "text", "value": "{{now.ss}}", "style": "caption" }
  ]}
  ```

- Watch your PC: add a source `"sys": { "provider": "system", "every": "2s" }`
  and a bar `{ "type": "bar", "value": "{{sys.cpu}}" }` (CPU usage, from 0 to
  100). `ring` draws a ring with a text in the middle:
  `{ "type": "ring", "value": "{{sys.mem}}", "label": "{{sys.mem}}%" }`.

- Add color: put `"color"` on a text, a bar or a ring, with a name
  (`"accent"`, `"good"`, `"warn"`, `"bad"` or `"muted"`; Harusaka picks the
  shade, so it goes with everything else). Or make it depend on the data: with
  `"color": { "when": [ { "above": 90, "color": "bad" } ] }` the CPU bar turns
  red above 90%. More in
  [§3 of the format](hwidget-v1.md#color-colores-con-nombre-y-condiciones).

- Add an image: save a PNG in the widget’s `assets/` folder and add
  `{ "type": "image", "src": "assets/sun.png", "w": 48, "h": 48 }`. For a
  GIF, add it in Harusaka Studio, which turns it into an animated PNG. Draw it at
  twice the size or more, so it stays sharp on a scaled display. With
  `"color": "accent"`, a white icon takes Harusaka’s color. More in
  [§3 of the format](hwidget-v1.md#image).

Each provider’s fields are in
[§4 of the format](hwidget-v1.md#4-proveedores-de-datos).

### If something is wrong

If the file has a mistake, Harusaka tells you the line and column, and the
widget stays as it was until you fix it. For example:

```
C:\Users\…\widgets\my-clock\widget.json, line 14, column 9:
Invalid JSON: a "," is missing between keys, or a "}" to close the object
```

The most common mistakes:

- A missing comma between two keys or two items, or an extra one before `}` or
  `]`.
- Single quotes (`'hello'`): JSON uses double quotes (`"hello"`).
- Comments (`// …`): JSON doesn’t allow them.
- Data that doesn’t exist (`{{now.minutes}}` instead of `{{now.mm}}`): the
  message lists the fields you can use.

## 4. Good to know

- `id` identifies the widget forever: your name or domain backwards, then the
  widget’s name, in lowercase letters, digits, `-` and `_`
  (`dev.yourname.my-clock`). Don’t change it between versions: that’s how a new
  version replaces the old one when it’s installed.
- `version` is three numbers (`1.0.0`). Raise it when you share a change:
  `1.0.1` for a fix, `1.1.0` for something new.
- `name` is what people see in the gallery (up to 64 characters).
- Source names (`now`, `sys`) use only unaccented letters, digits and `_`.
- `size` is in pixels at 100% scale, from 40 to 1600. Harusaka scales it to the
  display.
- A widget can only connect to the internet with the `http-json` provider, and
  only to the domains it declares in `permissions` (see the weather example,
  `examples/weather`). People see that list before they install it.
- `description`, `author`, `license` and `homepage` are optional, but they help
  whoever finds your widget in the gallery.

### More than one language

Write your widget in one language, English if you can, and add the others in
`translations`: each original text, and what it says in that language.

```json
"translations": {
  "es": {
    "My clock": "Mi reloj",
    "The time and the date.": "La hora y la fecha."
  }
}
```

People who use Harusaka in Spanish will see the Spanish texts, and everyone
else the original ones. Dates already follow the language on their own.

## 5. Share it

A widget is shared as a `.hwidget` file, a zip of its folder:

1. Add a `preview.png` to the folder: a screenshot of the widget (for example
   with Win + Shift + S, cropped to the widget’s edge), up to 1 MB. The
   screenshot’s corners show whatever was behind the widget; to make them
   transparent, as in Harusaka, use the catalog’s tool
   [`redondear-vista-previa.ps1`](https://github.com/darieeldl/harusaka-widgets/blob/main/herramientas/redondear-vista-previa.ps1):

   ```powershell
   .\redondear-vista-previa.ps1 -Carpeta C:\path\to\my-clock
   ```
2. In PowerShell, inside the widget’s folder:

   ```powershell
   Compress-Archive -Path widget.json, preview.png -DestinationPath ..\my-clock.zip
   Rename-Item ..\my-clock.zip my-clock.hwidget
   ```

   If you use images, add `assets` to the `-Path` list too.
3. Whoever gets `my-clock.hwidget` installs it with a double-click. Before
   installing, Harusaka shows them its name, author and description, and which
   sites it connects to.

To put it in Studio’s gallery, for everyone, propose it in the
[widget catalog](https://github.com/darieeldl/harusaka-widgets).

## More

- Complete examples: [examples/](../examples/) (clock, system monitor, weather
  with city and unit settings, world clock, calendar, music, notes and search).
- Settings for each copy (city, units, time zone):
  [§4.2 of the format](hwidget-v1.md#42-ajustes-de-cada-copia-settings).
- Everything the format can do, and its limits: [hwidget-v1.md](hwidget-v1.md).
