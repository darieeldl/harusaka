// Harusaka Studio: el panel «Código e IA» del editor (ver crear.js).
//
// Tres pestañas junto al dibujo: el widget.json, para escribirlo a mano; las
// instrucciones para pedírselo a una IA, que el usuario copia y pega él mismo
// (Studio no se conecta a ninguna), y una guía corta de lo que hay.
//
// Lo que llega de aquí pasa primero por el motor: hasta que no lo da por
// válido, el widget que se edita no cambia.
"use strict";

const cv = {
  on: false,
  tab: "code",
  synced: null,     // ed.w en JSON, tal como está escrito en el campo
  bad: null,        // { msg, line } de lo escrito, si no vale
  turn: 0, timer: 0,
  ask: "", fresh: false,
  reply: null,      // { ok, msg } de lo último que se pegó de la IA
};

// --- Leer JSON diciendo dónde está cada cosa -----------------------------------------

// Los sitios de cada valor, por su ruta («ui.children[0].value»). Si el texto
// no es JSON, lanza { msg, at }: los errores de JSON.parse están en inglés y
// no siempre dicen dónde.
function scan(s) {
  const spots = new Map();
  let i = 0;
  const fail = (en, es, at = i) => { throw { msg: tr(en, es), at: Math.min(at, s.length) }; };
  const skip = () => { while (i < s.length && " \t\r\n".includes(s[i])) i++; };
  const last = () => { let k = i - 1; while (k > 0 && " \t\r\n".includes(s[k])) k--; return k; };
  const string = () => {
    const from = i++;
    while (s[i] !== '"') {
      if (i >= s.length || s[i] === "\n") fail("This text has no closing quote", "Falta cerrar las comillas de este texto", from);
      i += s[i] === "\\" ? 2 : 1;
    }
    i++;
    try { return JSON.parse(s.slice(from, i)); } catch { return fail("This text has a character that isn’t allowed", "Este texto tiene un carácter que no vale", from); }
  };
  const value = (path, depth) => {
    skip();
    if (depth > 100) fail("Too many levels", "Demasiados niveles");
    const from = i, c = s[i];
    if (c === "{" || c === "[") {
      const list = c === "[", end = list ? "]" : "}";
      i++;
      skip();
      for (let n = 0; s[i] !== end; n++) {
        if (n) {
          if (s[i] !== ",") {
            if (i >= s.length) fail(`A “${end}” is missing to close this`, `Falta un «${end}» que cierre esto`, from);
            fail("A comma is missing at the end of this line", "Falta una coma al final de esta línea", last());
          }
          i++;
          skip();
          if (s[i] === end) fail("There’s an extra comma", "Sobra una coma", last());
        }
        if (list) value(`${path}[${n}]`, depth + 1);
        else {
          if (i >= s.length) fail("A “}” is missing to close this", "Falta un «}» que cierre esto", from);
          if (s[i] !== '"') fail("A name in quotes was expected here", "Aquí tiene que ir un nombre entre comillas");
          const key = string();
          skip();
          if (s[i] !== ":") fail(`A “:” is missing after "${key}"`, `Faltan los dos puntos «:» después de "${key}"`, last());
          i++;
          value(path ? `${path}.${key}` : key, depth + 1);
        }
        skip();
      }
      i++;
    } else if (c === '"') string();
    else {
      const word = /^(true|false|null|-?(0|[1-9]\d*)(\.\d+)?([eE][-+]?\d+)?)(?![\w.])/.exec(s.slice(i, i + 40))?.[0];
      if (!word) fail("A value is missing or not valid here. Texts go in quotes.", "Aquí falta un valor o no vale. Los textos van entre comillas.");
      i += word.length;
    }
    spots.set(path, [from, i]);
  };
  value("", 0);
  skip();
  if (i < s.length) fail("There’s something left over after the end", "Sobra algo después del final");
  return spots;
}

const lineAt = (s, at) => s.slice(0, at).split("\n").length;

// La línea de un error del motor: empiezan por la ruta de lo que está mal y
// suelen decir entre comillas qué es.
function lineOfError(text, spots, msg) {
  let path = /^[\w.[\]-]+(?=:)/.exec(msg)?.[0] ?? "";
  while (path && !spots.has(path)) path = path.replace(/(\.[^.[\]]*|\[\d+\]|^[^.[\]]+)$/, "");
  if (!path) return null;
  const [from, to] = spots.get(path);
  for (const [quoted] of msg.slice(path.length).matchAll(/"[^"]+"/g)) {
    const at = text.indexOf(quoted, from);
    if (at >= 0 && at < to) return lineAt(text, at);
  }
  return lineAt(text, from);
}

// Como lo escribiría una persona: lo que cabe en una línea, en una línea.
function pretty(v, pad = "") {
  if (!v || typeof v !== "object") return JSON.stringify(v);
  const list = Array.isArray(v), all = Object.entries(v);
  if (!all.length) return list ? "[]" : "{}";
  const flat = (x) => (!x || typeof x !== "object" ? JSON.stringify(x)
    : Array.isArray(x) ? `[${x.map(flat).join(", ")}]` : `{ ${Object.entries(x).map(([k, y]) => `${JSON.stringify(k)}: ${flat(y)}`).join(", ")} }`);
  const one = flat(v);
  if (pad && one.length + pad.length <= 76 && !one.includes('"children"')) return one;
  const inner = pad + "  ";
  const rows = all.map(([k, x]) => inner + (list ? "" : JSON.stringify(k) + ": ") + pretty(x, inner));
  return `${list ? "[" : "{"}\n${rows.join(",\n")}\n${pad}${list ? "]" : "}"}`;
}

// --- De lo escrito al widget ------------------------------------------------------------

// Pone en el editor el widget de `text`, si vale. `ai`: viene de una IA, así
// que el alto lo pone el contenido y el texto se vuelve a escribir limpio.
// Devuelve null, o { msg, line }.
async function runCode(text, ai) {
  const turn = ++cv.turn, was = ed.w;
  let spots, w;
  try {
    spots = scan(text);
    w = JSON.parse(text);
  } catch (e) {
    return e.msg ? { msg: e.msg, line: lineAt(text, e.at) } : { msg: String(e), line: null };
  }
  const no = (msg) => ({ msg, line: lineOfError(text, spots, msg) });
  if (!w || typeof w !== "object" || Array.isArray(w)) return { msg: tr("The widget goes between { and }", "El widget va entre { y }"), line: 1 };
  // El id dice en qué carpeta se guarda: lo pone Studio.
  w = { format: 1, ...w, id: was.id };
  if (ai) w = { ...w, version: was.version, name: w.name ?? was.name };
  if (/"type"\s*:\s*"(input|list)"/.test(text)) return no(tr("Search widgets can’t be made in Studio", "Los buscadores no se pueden hacer en Studio"));
  // Los iconos de los botones de la música, por si los usa.
  if (/"type"\s*:\s*"button"/.test(text)) await call("iconos");
  const r = await call("ver", { widget: w, opts: drawOptions(), unsaved: false });
  if (turn !== cv.turn || ed.w !== was) return cv.bad;
  if (!r.ok) return no(r.error);
  if (w.ui.type !== "column" && w.ui.type !== "free") w.ui = { type: "column", children: [w.ui] };
  const before = snapshot(), json = JSON.stringify(w);
  if (json === before.json) return null;
  remember(before, ai ? null : "code");
  ed.w = w;
  ed.sel = before.sel ? nodeAt(before.sel) : null;
  ed.auto = !!ai && w.ui.type !== "free";
  $("ed-name").value = w.name;
  cv.synced = ai ? null : json;
  touched(true);
  return null;
}

async function typed() {
  clearTimeout(cv.timer);
  const text = $("code-text").value;
  const bad = await runCode(text);
  if ($("code-text").value !== text) return;
  cv.bad = bad;
  paintCode();
}

// El widget cambió por otro lado (el dibujo, deshacer…): se vuelve a escribir.
// `mine`: lo cambió el usuario; si no, no se toca lo que esté a medias.
function syncCode(mine) {
  if (!cv.on || !ed.w || cv.tab !== "code") return;
  const json = JSON.stringify(ed.w), field = $("code-text");
  if (!field || json === cv.synced || (!mine && (cv.bad || cv.timer))) return;
  clearTimeout(cv.timer);
  cv.timer = 0;
  cv.turn++;
  cv.synced = json;
  cv.bad = null;
  const { scrollTop } = field;
  field.value = pretty(ed.w);
  field.scrollTop = scrollTop;
  paintCode();
}

// --- El campo del código ------------------------------------------------------------------

const TOKENS = /("(?:[^"\\\n]|\\.)*")(\s*:)?|(-?\d[\d.eE+-]*)|\b(true|false|null)\b/g;

function paintCode() {
  const text = $("code-text").value, out = [];
  let at = 0;
  const put = (cls, t) => out.push(cls ? el("span", { class: cls, text: t }) : t);
  for (const m of text.matchAll(TOKENS)) {
    put("", text.slice(at, m.index));
    if (m[1] && m[2]) { put("k", m[1]); put("", m[2]); }
    else if (m[1]) m[1].split(/(\{\{[^{}]*\}\})/).forEach((t, i) => t && put(i % 2 ? "t" : "s", t));
    else put("n", m[0]);
    at = m.index + m[0].length;
  }
  put("", text.slice(at) + "\n");
  $("code-paint").replaceChildren(...out);
  const lines = text.split("\n").length, bad = cv.bad?.line;
  $("code-lines").replaceChildren(...Array.from({ length: lines }, (_, i) => el("div", { class: i + 1 === bad ? "bad" : "", text: String(i + 1) })));
  const msg = $("code-msg");
  msg.classList.toggle("bad", !!cv.bad);
  msg.replaceChildren(cv.bad
    ? el("button", { class: "code-error", onclick: () => bad && goToLine(bad), text: (bad ? tr(`Line ${bad}: `, `Línea ${bad}: `) : "") + cv.bad.msg })
    : tr("Right. The drawing uses sample data.", "Correcto. El dibujo usa datos de ejemplo."));
  followScroll();
}

function followScroll() {
  const f = $("code-text");
  $("code-paint").style.transform = `translate(${-f.scrollLeft}px, ${-f.scrollTop}px)`;
  $("code-lines").style.transform = `translateY(${-f.scrollTop}px)`;
}

const LINE_H = 20;
function goToLine(n) {
  const f = $("code-text"), rows = f.value.split("\n");
  const at = rows.slice(0, n - 1).join("\n").length + (n > 1 ? 1 : 0);
  f.focus();
  f.setSelectionRange(at, at + (rows[n - 1]?.length ?? 0));
  f.scrollTop = Math.max(0, (n - 1) * LINE_H - f.clientHeight / 3);
}

// Al elegir una pieza en el dibujo, su código queda marcado.
function showInCode(node) {
  if (!cv.on || cv.tab !== "code" || !node || cv.bad || !$("code-text")) return;
  const path = "ui" + pathOf(node).split(".").map((i) => `.children[${i}]`).join("");
  const f = $("code-text");
  let spot;
  try { spot = scan(f.value).get(path); } catch { return; }
  if (!spot) return;
  f.setSelectionRange(...spot);
  f.scrollTop = Math.max(0, (lineAt(f.value, spot[0]) - 1) * LINE_H - f.clientHeight / 3);
}

function codeKeys(e) {
  const f = e.target;
  // Escape y después Tab sale del campo con el teclado.
  if (e.key === "Escape") { f.dataset.leave = "1"; return; }
  const leave = f.dataset.leave;
  if (e.key !== "Shift") delete f.dataset.leave;
  // execCommand, y no `value`: así Ctrl+Z del campo sigue funcionando.
  if (e.key === "Tab" && !e.shiftKey && !leave) {
    e.preventDefault();
    document.execCommand("insertText", false, "  ");
  } else if (e.key === "Enter" && !e.isComposing) {
    e.preventDefault();
    const before = f.value.slice(0, f.selectionStart);
    const pad = /[^\n]*$/.exec(before)[0].match(/^ */)[0];
    document.execCommand("insertText", false, "\n" + pad + (/[{[]\s*$/.test(before) ? "  " : ""));
  }
}

function codeTab() {
  const field = el("textarea", { id: "code-text", class: "code-text", spellcheck: "false", autocomplete: "off", wrap: "off", "aria-label": tr("The widget’s code", "El código del widget"), "aria-describedby": "code-msg" });
  field.addEventListener("input", () => {
    cv.bad = null;
    paintCode();
    clearTimeout(cv.timer);
    cv.timer = setTimeout(() => { cv.timer = 0; typed(); }, 300);
  });
  field.addEventListener("scroll", followScroll);
  field.addEventListener("keydown", codeKeys);
  return [
    el("div", { class: "code-box" }, el("div", { class: "code-gutter", "aria-hidden": "true" }, el("div", { id: "code-lines" })),
      el("div", { class: "code-area" }, el("pre", { id: "code-paint", "aria-hidden": "true" }), field)),
    el("div", { class: "code-msg", id: "code-msg", role: "status" }),
  ];
}

// --- Con una IA --------------------------------------------------------------------------------

// Va en inglés para cualquier IA; el widget, en el idioma del usuario. Todo lo
// que dice sale de docs/hwidget-v1.md: si cambia el formato, cambia aquí.
const FORMAT_FOR_AI = `Harusaka shows small widgets on the Windows 11 desktop. A widget is ONE JSON file. It is declarative: there are no scripts, no HTML, no CSS, no formulas and no programs to run. Use only what is listed here; anything else is an error.

TOP LEVEL
{
  "format": 1,
  "name": "Clock",                      // 1 to 64 characters
  "version": "1.0.0",
  "size": { "w": 260, "h": 120 },       // 40 to 1600; the usual width is 220 to 380. There is a 16 px margin inside.
  "data": { ... },                      // where the values come from (optional)
  "settings": { ... },                  // what the user can choose (optional)
  "permissions": { "network": [ ... ] },// only with "http-json"
  "ui": { "type": "column", "children": [ ... ] }
}
(The real answer must be plain JSON, without comments.)

PIECES ("type")
- column: { "children": [...] } stacks from top to bottom. The first one may add "scroll": true, and what doesn't fit in the widget's height is seen with the mouse wheel. Other columns may use "scroll": the visible height in px; not inside row, grid or another scroll, and without a note inside.
- row: { "children": [...] } side by side.
- grid: { "columns": 1-12, "align": "center" | "start", "children": [...] } equal columns, filled left to right.
- text: { "value": "{{now.hh}}:{{now.mm}}", "style": "display" | "title" | "body" | "caption", "size": 8-200, "font": "bahnschrift" | "palatino" | "consolas" | "ink-free" | "segoe-script" | "impact" | "comic-sans", "color": COLOR }. Default sizes: display 48, title 20, body 14, caption 14 and dimmed. One line; if it is too long it ends in "…". "size", "font" and "color" are optional.
- bar: { "value": "{{sys.cpu}}", "color": COLOR } full width.
- ring: { "value": "{{sys.cpu}}", "label": "{{sys.cpu}}%", "color": COLOR } 64 px, fixed size.
- sparkline: { "value": "{{sys.cpu}}", "points": 10-120, "h": 16-128, "color": COLOR } line chart, full width, only for "system" fields.
- calendar: { "source": "now" } this month; needs a "time" source. Full width, 168 px high.
- divider: { } a thin line, full width.
- note: { "h": 40-1200, "placeholder": "..." } a note the user writes. Only one per widget.
- image: { "src": "assets/x.png", "w": 8-256, "h": 8-256, "crop": { "shape": "square" | "rounded" | "circle" | "flower" | "hexagon", "x": 0-100, "y": 0-100, "zoom": 1-4, "radius": 0-128 } } only with the image files listed at the end. "crop" is optional: the image fills the box and is cut to the shape; "x" and "y" say which part shows (50 is the center). An animated image moves by itself; there is nothing to set.
- button: { "icon": "assets/x.png", "do": "media.toggle" | "media.next" | "media.previous", "size": 24-96 } music only. Needs a "media" source. Icons that always exist: "assets/anterior.png" (previous), "assets/siguiente.png" (next) and "assets/estado-{{music.playing}}.png" (play or pause, where "music" is the name of the media source).
- free: { "children": [...] } only as the first piece of "ui", instead of column. Each child adds "x" and "y": "start", "center", "end" or a number of px from the left or top edge, and full width pieces can add "w". Pieces may overlap. Images are drawn below everything else.

Full width pieces (bar, sparkline, calendar, divider, note, grid) cannot go inside row or grid. "value" of bar, ring and sparkline must be exactly one field, "{{source.field}}", and for bar and ring it must be a percentage (marked %) or a fixed number from 0 to 100.

COLOR
A name: "accent", "good", "warn", "bad" or "muted". Never a code like #ff0000. Or rules, where the first one that is true wins:
{ "from": "{{sys.cpu}}", "when": [ { "above": 90, "color": "bad" }, { "above": 70, "color": "warn" } ], "default": "good" }
"from" is required in text. The background, its transparency and the accent color are chosen by the user, not by the widget.

DATA
Each source has a name (letters, digits and _). Texts use it as {{name.field}}. Every source and field that is used must exist.
- { "provider": "time", "every": "1s" }: hh, mm, ss (24 hours), date_long, day, month, year, month_name, weekday, diff. Use "1m" if ss isn't shown. Another city: add "zone": "<name of a zone setting>".
- { "provider": "system", "every": "2s" }: cpu %, mem %, mem_mb, disk_free %, battery %, battery_min, plugged (1 or 0), charging (1 or 0), net_down and net_up (KB/s).
- { "provider": "media" }: title, artist, album, playing (1 or 0), active (1 or 0). The song that is playing.
- { "provider": "http-json", "url": "https://...", "every": "15m", "fields": { ... } }: data from the internet. Rules: a public https address that answers JSON (under 256 KB) to a plain GET, without keys, accounts or headers; "every" at least "5m"; at most 4 of these; the exact domain must also be in "permissions": { "network": ["api.example.com"] }. Each field is a path inside the JSON ("current.temp", or "list.0.name" for lists) or { "path": "current.code", "decimals": 0, "percent": true, "map": { "0": "Clear", "3": "Cloudy" } }. Never invent an address or a path. If you are not sure that a public address exists and what it answers, say so instead of guessing.

SETTINGS (at most 8), used as {{settings.name.field}} in texts and in the url after the domain
- { "type": "place", "label": "City", "default": { "name": "Madrid", "lat": 40.4168, "lon": -3.7038 } }: name, lat, lon.
- { "type": "zone", "label": "City", "default": { "id": "Tokyo Standard Time", "name": "Tokyo" } }: name. The id is a Windows time zone.
- { "type": "choice", "label": "Units", "default": "c", "options": { "c": { "label": "°C", "unit": "celsius" }, "f": { "label": "°F", "unit": "fahrenheit" } } }: label and your own text fields, the same ones in every option.

A COMPLETE EXAMPLE
${"`"}${"`"}${"`"}json
{
  "format": 1,
  "name": "Weather and time",
  "version": "1.0.0",
  "size": { "w": 280, "h": 170 },
  "permissions": { "network": ["api.open-meteo.com"] },
  "settings": {
    "city": { "type": "place", "label": "City", "default": { "name": "Madrid", "lat": 40.4168, "lon": -3.7038 } }
  },
  "data": {
    "now": { "provider": "time", "every": "1m" },
    "wx": {
      "provider": "http-json",
      "url": "https://api.open-meteo.com/v1/forecast?latitude={{settings.city.lat}}&longitude={{settings.city.lon}}&current=temperature_2m,relative_humidity_2m",
      "every": "15m",
      "fields": {
        "temp": { "path": "current.temperature_2m", "decimals": 0 },
        "hum": { "path": "current.relative_humidity_2m", "percent": true }
      }
    }
  },
  "ui": {
    "type": "column",
    "children": [
      { "type": "text", "value": "{{now.hh}}:{{now.mm}}", "style": "display" },
      { "type": "row", "children": [
        { "type": "text", "value": "{{wx.temp}}°", "style": "title", "color": "accent" },
        { "type": "text", "value": "{{settings.city.name}}", "style": "caption" }
      ] },
      { "type": "bar", "value": "{{wx.hum}}" }
    ]
  }
}
${"`"}${"`"}${"`"}`;

const imagesOf = (w) => [...new Set(JSON.stringify(w).match(/assets\/[\w./-]+\.png/g) ?? [])];

function instructions(ask, fresh) {
  const w = { ...ed.w };
  delete w.id;
  const images = fresh ? [] : imagesOf(w);
  const lang = tr("English", "Spanish");
  return [
    "I want you to make a desktop widget for Harusaka. These are the rules of its format, and what I want is at the end.",
    FORMAT_FOR_AI,
    `IMAGES YOU CAN USE\n${images.length ? images.join("\n") : "None, except the music icons."}`,
    fresh ? null : `MY WIDGET NOW\n${"```"}json\n${pretty(w)}\n${"```"}\nChange only what I ask for and keep the rest.`,
    `WHAT I WANT\n${ask.trim()}`,
    `HOW TO ANSWER\nGive me the whole widget in a single json code block, never just a part, and one or two sentences about it. Write the texts of the widget, and your sentences, in ${lang}. If something I ask for can’t be done with these pieces, tell me and make the closest thing that can.`,
  ].filter(Boolean).join("\n\n");
}

// La respuesta entera, o solo el código: vale el bloque, o de la primera llave
// a la última.
function fromReply(text) {
  const blocks = [...text.matchAll(/```[a-z]*\s*\n([\s\S]*?)```/gi)].map((m) => m[1].trim()).filter((t) => t.startsWith("{"));
  if (blocks.length) return blocks.reduce((a, b) => (b.length > a.length ? b : a));
  const a = text.indexOf("{"), b = text.lastIndexOf("}");
  return a >= 0 && b > a ? text.slice(a, b + 1) : null;
}

async function copyText(text) {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    const t = el("textarea", { class: "sr" });
    t.value = text;
    document.body.append(t);
    t.select();
    const ok = document.execCommand("copy");
    t.remove();
    return ok;
  }
}

function copyButton(label, done, make, cls = "btn") {
  const b = el("button", { class: cls, text: label });
  b.addEventListener("click", async () => {
    const ok = await copyText(make());
    b.textContent = ok ? done : tr("It couldn’t be copied", "No se pudo copiar");
    setTimeout(() => { b.textContent = label; }, 2500);
  });
  return b;
}

async function takeReply(text) {
  const w = ed.w, code = fromReply(text);
  const bad = !code ? { msg: tr("There’s no widget in that text. Copy your AI’s whole answer.", "En ese texto no hay ningún widget. Copia la respuesta entera de tu IA."), line: null } : await runCode(code, true);
  if (ed.w !== w && bad) return;
  cv.reply = bad ? { ok: false, msg: bad.msg, code, line: bad.line } : { ok: true };
  if (cv.tab === "ai") renderReply();
}

function renderReply() {
  const r = cv.reply, box = $("ai-reply");
  if (!box) return;
  if (!r) return box.replaceChildren();
  if (r.ok) {
    return box.replaceChildren(el("div", { class: "note", text: tr("Done, there it is. If something isn’t right, change it by hand or ask your AI again. Undo takes you back.", "Listo, ahí lo tienes. Si algo no te convence, cámbialo a mano o vuelve a pedírselo a tu IA. Con Deshacer vuelves atrás.") }));
  }
  const where = r.line ? tr(`Line ${r.line}: `, `Línea ${r.line}: `) : "";
  box.replaceChildren(...[
    el("div", { class: "note bad", text: tr("It can’t be used yet. ", "Todavía no se puede usar. ") + where + r.msg }),
    r.code ? el("div", { class: "card-sub", text: tr("AIs make mistakes sometimes. Copy the error, paste it in the same chat and bring back the new answer.", "Las IA a veces se equivocan. Copia el error, pégalo en el mismo chat y trae la respuesta nueva.") }) : null,
    r.code ? copyButton(tr("Copy the error for your AI", "Copiar el error para tu IA"), tr("Copied. Paste it in the same chat", "Copiado. Pégalo en el mismo chat"),
      () => `Harusaka can’t use that widget. The error is:\n\n${where}${r.msg}\n\nFix it following the rules of the format, and give me the whole widget again in a single json code block.`) : null,
  ].filter(Boolean));
}

function aiTab() {
  const blank = empty();
  const ask = el("textarea", { class: "input area", id: "ai-ask", rows: "3", maxlength: "4000", placeholder: tr("For example: the time in big letters, today’s date and how much memory I’m using, with a bar that turns red when it’s almost full", "Por ejemplo: la hora en grande, la fecha de hoy y cuánta memoria uso, con una barra que se ponga roja cuando casi no quede") });
  ask.value = cv.ask;
  const copy = copyButton(tr("Copy instructions", "Copiar instrucciones"), tr("Copied. Paste them in your AI", "Copiadas. Pégalas en tu IA"), () => instructions(cv.ask, cv.fresh || empty()), "btn primary");
  copy.id = "ai-copy";
  copy.disabled = !cv.ask.trim();
  ask.addEventListener("input", () => { cv.ask = ask.value; copy.disabled = !ask.value.trim(); });
  const paste = el("textarea", { class: "input area code", id: "ai-paste", rows: "4", spellcheck: "false", placeholder: tr("Paste its answer here (Ctrl+V)", "Pega aquí su respuesta (Ctrl+V)") });
  let timer = 0;
  paste.addEventListener("input", () => {
    clearTimeout(timer);
    if (paste.value.trim()) timer = setTimeout(() => takeReply(paste.value), 300);
    else { cv.reply = null; renderReply(); }
  });
  const step = (n, title, ...body) => el("div", { class: "step" }, el("span", { class: "step-n", text: String(n) }), el("div", { class: "step-body" }, el("h3", { text: title }), ...body));
  return [el("div", { class: "code-page" },
    el("p", { class: "soft", text: tr("Use the AI you already have: ChatGPT, Claude, Gemini or any other. Studio prepares the instructions and you take them there.", "Usa la IA que ya tengas: ChatGPT, Claude, Gemini o cualquier otra. Studio prepara las instrucciones y tú se las llevas.") }),
    step(1, tr("Say what you want", "Di qué quieres"), ask,
      blank ? null : segmented(tr("Starting point", "Punto de partida"), [[false, tr("Change this widget", "Cambiar este widget")], [true, tr("Start over", "Empezar de cero")]], cv.fresh, (v) => { cv.fresh = v; renderCode(); })),
    step(2, tr("Copy the instructions and paste them in your AI", "Copia las instrucciones y pégalas en tu IA"), copy,
      el("div", { class: "card-sub", text: tr("They explain to it what Harusaka can do. ", "Le explican qué sabe hacer Harusaka. ")
        + (blank || cv.fresh ? "" : tr("They include your widget as it is now, with its city if it has one. ", "Llevan tu widget como está ahora, con su ciudad si tiene. "))
        + tr("Studio doesn’t send anything by itself.", "Studio no envía nada por su cuenta.") })),
    step(3, tr("Bring back its answer", "Trae su respuesta"), paste, el("div", { id: "ai-reply", role: "status" })))];
}

// --- La guía -----------------------------------------------------------------------------------------

const GUIDE = [
  [tr("What a widget is", "Qué es un widget"), [
    tr("A text file, widget.json, that says what to show and where. It isn’t a program: Harusaka reads it and does the drawing. That’s why it uses almost no memory and can’t harm your computer.", "Un archivo de texto, widget.json, que dice qué enseñar y dónde. No es un programa: Harusaka lo lee y se encarga de dibujar. Por eso casi no gasta memoria y no puede dañar tu equipo."),
    tr("It’s written in JSON: names and texts in quotes, a comma between one thing and the next, and everything that opens with { or [ has to close.", "Se escribe en JSON: nombres y textos entre comillas, una coma entre una cosa y la siguiente, y todo lo que se abre con { o [ se tiene que cerrar.")]],
  [tr("The parts", "Las partes"), [], [
    ["name", tr("Its name", "Su nombre")],
    ["size", tr("Width and height, in pixels", "Ancho y alto, en píxeles")],
    ["data", tr("Where the values come from: the time, the computer, the music or the internet", "De dónde salen los valores: la hora, el equipo, la música o internet")],
    ["ui", tr("What you see: the pieces, in order", "Lo que se ve: las piezas, en orden")],
    ["settings", tr("What each person can choose, such as the city", "Lo que cada persona puede elegir, como la ciudad")],
    ["permissions", tr("The websites it can connect to. No others.", "Los sitios de internet a los que se puede conectar. A ninguno más.")]]],
  [tr("Show a value", "Enseñar un valor"), [
    tr("First give a source a name in “data”, and then use it between double braces in a text:", "Primero se le pone nombre a una fuente en «data», y después se usa entre llaves dobles en un texto:")], null,
    `"data": { "now": { "provider": "time", "every": "1m" } }\n\n{ "type": "text", "value": "${tr("It’s", "Son las")} {{now.hh}}:{{now.mm}}" }`],
  [tr("Where values come from", "De dónde salen los valores"), [], [
    ["time", "hh, mm, ss, date_long, day, month, year, month_name, weekday"],
    ["system", "cpu, mem, mem_mb, disk_free, battery, net_down, net_up"],
    ["media", "title, artist, album, playing"],
    ["http-json", tr("What an internet address answers, every 5 minutes at most", "Lo que responde una dirección de internet, cada 5 minutos como mucho")]]],
  [tr("The pieces", "Las piezas"), [], [
    ["text", tr("A text. With “style”, “size”, “font” and “color”", "Un texto. Con «style», «size», «font» y «color»")],
    ["bar, ring", tr("A bar and a ring, from 0 to 100", "Una barra y un anillo, de 0 a 100")],
    ["sparkline", tr("A chart of the last values of the computer", "Una gráfica con los últimos valores del equipo")],
    ["calendar", tr("The month", "El mes")],
    ["image", tr("A PNG image. Add it from the drawing, not from here", "Una imagen PNG. Se añade desde el dibujo, no desde aquí")],
    ["button", tr("Pause and change songs", "Pausar y cambiar de canción")],
    ["note", tr("A note to write on", "Una nota para escribir")],
    ["divider", tr("A line that separates", "Una línea que separa")],
    ["column, row, grid", tr("Group others: stacked, side by side or in columns", "Agrupan otras: una debajo de otra, al lado o en columnas")],
    ["free", tr("Each piece where you say, with “x” and “y”", "Cada pieza donde digas, con «x» e «y»")]]],
  [tr("Colors that warn", "Colores que avisan"), [
    tr("Colors are names, so that everything matches: accent (yours), good, warn, bad and muted. They can depend on a value:", "Los colores son nombres, para que todo combine: accent (el tuyo), good, warn, bad y muted. Pueden depender de un valor:")], null,
    `{ "type": "bar", "value": "{{sys.cpu}}",\n  "color": { "when": [ { "above": 90, "color": "bad" } ] } }`],
  [tr("What isn’t possible", "Lo que no se puede"), [
    tr("Run programs or scripts, open files, read what you write in your notes or connect to a website without your permission. It’s on purpose: that’s how you can install someone else’s widget without worrying.", "Ejecutar programas o scripts, abrir archivos, leer lo que escribes en tus notas ni conectarse a un sitio sin tu permiso. Es a propósito: así se puede instalar el widget de otra persona con tranquilidad.")]],
];
const FORMAT_DOC = "https://github.com/Darieeldl/harusaka/blob/main/docs/hwidget-v1.md";

function guideTab() {
  return [el("div", { class: "code-page guide" },
    ...GUIDE.map(([title, texts, list, code]) => el("section", {}, el("h3", { text: title }),
      ...texts.map((t) => el("p", { text: t })),
      list ? el("dl", {}, ...list.flatMap(([k, v]) => [el("dt", { text: k }), el("dd", { text: v })])) : null,
      code ? el("pre", { text: code }) : null)),
    el("button", { class: "btn", text: tr("See everything, in detail (in Spanish)", "Verlo todo, con detalle"), onclick: () => send({ cmd: "open", url: FORMAT_DOC }) }))];
}

// --- El panel --------------------------------------------------------------------------------------------

const TABS = [["code", tr("Code", "Código"), codeTab], ["ai", tr("With your AI", "Con tu IA"), aiTab], ["guide", tr("Guide", "Guía"), guideTab]];

function renderCode() {
  const box = $("ed-code");
  $("ed-body").classList.toggle("coding", cv.on);
  $("ed-code-open").setAttribute("aria-pressed", cv.on ? "true" : "false");
  box.hidden = !cv.on;
  if (!cv.on) return box.replaceChildren();
  box.replaceChildren(
    el("div", { class: "segmented code-tabs", role: "group", "aria-label": tr("Code and AI", "Código e IA") },
      ...TABS.map(([id, t]) => el("button", { "data-tab": id, "aria-pressed": cv.tab === id ? "true" : "false", text: t, onclick: () => showCode(id) }))),
    ...TABS.find(([id]) => id === cv.tab)[2]());
  cv.synced = null;
  syncCode(true);
  renderReply();
}

// Abre el panel en una pestaña, o lo cierra con null. Lo que esté a medio
// escribir se prueba antes; si no vale, se queda lo último que valía.
async function showCode(tab) {
  if (cv.timer) await typed();
  cv.timer = 0;
  cv.on = tab != null;
  if (tab) cv.tab = tab;
  cv.bad = null;
  renderCode();
  if (ed.w) draw();
}
