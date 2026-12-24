// Harusaka Studio: crear y editar widgets. El widget se toca directamente en
// el centro; a la izquierda, las piezas que se pueden añadir, y a la derecha,
// las opciones de la elegida.
//
// Lo que se edita es el propio widget.json (docs/hwidget-v1.md), sin un
// formato intermedio: lo que el editor no conoce se queda como está. El dibujo
// lo hace Harusaka (studio/src/maker.rs), que dice también dónde quedó cada
// pieza; aquí solo se ponen encima las zonas que se pulsan.
"use strict";

const OWN = "local.";
const isOwn = (w) => w.id.startsWith(OWN);
const WX_HOST = "api.open-meteo.com";
const MAX_CHILD_COLUMNS = 6;
const SAVE_MS = 900;

let wxModel = null;   // el widget «Clima» de serie: de ahí sale su fuente de datos

const ed = {
  w: null,            // el widget.json que se edita
  sel: null,          // el nodo elegido (el objeto, dentro de ed.w.ui)
  auto: true,         // alto a la medida del contenido
  undo: [], redo: [], lastKey: null, lastAt: 0,
  boxes: new Map(),   // nodo → [x, y, w, h] del último dibujo
  over: false,
  moving: null,       // en colocación libre, la pieza que se arrastra y su caja
  zoom: 1,
  drawing: false, again: false,
  rev: 0, savedRev: 0, saving: false, saveTimer: 0,
  folder: null,       // su carpeta entre los widgets, una vez guardado
  error: null,
  sharing: false,
  scroll: 0,          // lo recorrido con la rueda, si el widget se recorre
  reveal: false,      // enseñar la pieza elegida tras el próximo dibujo
};
// Todo el widget se recorre con la rueda.
const scrolls = () => ed.w.ui.type === "column" && !!ed.w.ui.scroll;

async function call(what, body) {
  try {
    const res = await fetch("taller/" + what, { method: "POST", body: body instanceof Blob ? body : JSON.stringify(body ?? {}) });
    return await res.json();
  } catch {
    return { ok: false, error: tr("Studio didn’t answer", "Studio no respondió") };
  }
}

// --- El árbol ------------------------------------------------------------------

const kidsOf = (n) => (Array.isArray(n.children) ? n.children : null);
const isLeaf = (n) => !kidsOf(n);
// Ocupan todo el ancho: no caben al lado de otra pieza.
const FULL = new Set(["bar", "divider", "sparkline", "calendar", "note", "grid"]);
const isFull = (n) => FULL.has(n.type) || !!kidsOf(n)?.some(isFull);

function* walk(n, path = "") {
  yield [path, n];
  for (const [i, k] of (kidsOf(n) ?? []).entries()) yield* walk(k, path ? `${path}.${i}` : String(i));
}

function parentOf(node) {
  for (const [, n] of walk(ed.w.ui)) if (kidsOf(n)?.includes(node)) return n;
  return null;
}
// La línea del widget en la que está: el antepasado que cuelga de la raíz.
function lineOf(node) {
  let n = node, p;
  while ((p = parentOf(n)) && p !== ed.w.ui) n = p;
  return n;
}
const pathOf = (node) => { for (const [p, n] of walk(ed.w.ui)) if (n === node) return p; return null; };
const nodeAt = (path) => { for (const [p, n] of walk(ed.w.ui)) if (p === path) return n; return null; };
const swap = (parent, old, ...now) => parent.children.splice(parent.children.indexOf(old), 1, ...now);

// Quita lo que dejan los cambios: filas vacías o de una sola pieza, columnas
// de cuadrícula de más.
function tidyTree(n) {
  const kids = kidsOf(n);
  if (!kids) return;
  kids.forEach(tidyTree);
  n.children = kids.flatMap((k) => {
    const own = kidsOf(k);
    if (!own) return [k];
    if (!own.length) return [];
    // Una columna que se recorre con la rueda no es solo un grupo.
    if (k.type === "grid" || k.scroll) return [k];
    if (own.length === 1 || k.type === n.type) return own;
    return [k];
  });
  if (n.type === "grid" && n.children.length && n.children.length < n.columns) n.columns = n.children.length;
}

// --- Los datos -------------------------------------------------------------------

// Lo que se puede enseñar. En `v`, @time, @sys… son la fuente de cada tipo,
// se llame como se llame en este widget; @city, @units y @place, sus ajustes.
const G = {
  time: tr("Time", "Hora"), date: tr("Date", "Fecha"), wx: tr("Weather", "Clima"),
  sys: tr("Your computer", "Tu equipo"), media: tr("Music", "Música"),
};
const FIELDS = [
  { id: "hhmm", g: "time", v: "{{@time.hh}}:{{@time.mm}}", t: tr("Hour and minutes", "Hora y minutos") },
  { id: "hhmmss", g: "time", v: "{{@time.hh}}:{{@time.mm}}:{{@time.ss}}", t: tr("With seconds", "Con segundos") },
  { id: "hh", g: "time", v: "{{@time.hh}}", t: tr("Only the hour", "Solo la hora") },
  { id: "mm", g: "time", v: "{{@time.mm}}", t: tr("Only the minutes", "Solo los minutos") },
  { id: "ss", g: "time", v: "{{@time.ss}}", t: tr("Only the seconds", "Solo los segundos") },
  { id: "place", g: "time", v: "{{@place.name}}", t: tr("Name of the city", "Nombre de la ciudad"), zoned: true },
  { id: "diff", g: "time", v: "{{@time.diff}}", t: tr("Difference with your time", "Diferencia con tu hora"), zoned: true },
  { id: "date_long", g: "date", v: "{{@time.date_long}}", t: tr("Full date", "Fecha completa") },
  { id: "weekday", g: "date", v: "{{@time.weekday}}", t: tr("Day of the week", "Día de la semana") },
  { id: "day", g: "date", v: "{{@time.day}}", t: tr("Day number", "Número del día") },
  { id: "month_name", g: "date", v: "{{@time.month_name}}", t: tr("Month", "Mes") },
  { id: "year", g: "date", v: "{{@time.year}}", t: tr("Year", "Año") },
  { id: "temp", g: "wx", v: "{{@wx.temp}}°", t: tr("Temperature", "Temperatura") },
  { id: "sky", g: "wx", v: "{{@wx.sky}}", t: tr("Sky", "Cielo") },
  { id: "minmax", g: "wx", v: tr("High {{@wx.max}}° · Low {{@wx.min}}°", "Máx {{@wx.max}}° · Mín {{@wx.min}}°"), t: tr("High and low", "Máxima y mínima") },
  { id: "max", g: "wx", v: "{{@wx.max}}°", t: tr("High", "Máxima") },
  { id: "min", g: "wx", v: "{{@wx.min}}°", t: tr("Low", "Mínima") },
  { id: "wind", g: "wx", v: "{{@wx.wind}} {{@units.wind_label}}", t: tr("Wind", "Viento") },
  { id: "humidity", g: "wx", v: "{{@wx.humidity}}%", t: tr("Humidity", "Humedad"), pct: "{{@wx.humidity}}" },
  { id: "city", g: "wx", v: "{{@city.name}}", t: tr("Name of the city", "Nombre de la ciudad") },
  { id: "cpu", g: "sys", v: "{{@sys.cpu}}%", t: tr("Processor (CPU)", "Procesador (CPU)"), pct: "{{@sys.cpu}}", graph: true },
  { id: "mem", g: "sys", v: "{{@sys.mem}}%", t: tr("Memory", "Memoria"), pct: "{{@sys.mem}}", graph: true },
  { id: "disk_free", g: "sys", v: "{{@sys.disk_free}}%", t: tr("Free disk", "Disco libre"), pct: "{{@sys.disk_free}}", low: true },
  { id: "battery", g: "sys", v: "{{@sys.battery}}%", t: tr("Battery", "Batería"), pct: "{{@sys.battery}}", low: true },
  { id: "net_down", g: "sys", v: "{{@sys.net_down}} KB/s", t: tr("Download", "Descarga"), num: "{{@sys.net_down}}", graph: true },
  { id: "net_up", g: "sys", v: "{{@sys.net_up}} KB/s", t: tr("Upload", "Subida"), num: "{{@sys.net_up}}", graph: true },
  { id: "title", g: "media", v: "{{@media.title}}", t: tr("Song", "Canción") },
  { id: "artist", g: "media", v: "{{@media.artist}}", t: tr("Artist", "Artista") },
  { id: "album", g: "media", v: "{{@media.album}}", t: tr("Album", "Álbum") },
];
const fieldOf = (id) => FIELDS.find((f) => f.id === id);
const TAG = /\{\{\s*([^{}]*?)\s*\}\}/g;

const sources = () => Object.entries(ed.w.data ?? {});
const isWeather = (d) => d.provider === "http-json" && d.url === wxModel?.data.wx.url;

function sourceOf(kind, zone) {
  const is = {
    time: (d) => d.provider === "time" && (d.zone ?? null) === (zone ?? null),
    sys: (d) => d.provider === "system",
    media: (d) => d.provider === "media",
    wx: isWeather,
  }[kind];
  const have = sources().find(([, d]) => is(d));
  if (have) return have[0];
  const base = { time: "time", sys: "sys", media: "music", wx: "wx" }[kind];
  const name = freeKey(ed.w.data ?? {}, base);
  const def = {
    time: () => ({ provider: "time", every: "1m", ...(zone ? { zone } : {}) }),
    sys: () => ({ provider: "system", every: "2s" }),
    media: () => ({ provider: "media" }),
    wx: () => {
      for (const k of ["city", "units"]) (ed.w.settings ??= {})[k] ??= structuredClone(wxModel.settings[k]);
      const net = ((ed.w.permissions ??= {}).network ??= []);
      if (!net.includes(WX_HOST)) net.push(WX_HOST);
      return structuredClone(wxModel.data.wx);
    },
  }[kind]();
  (ed.w.data ??= {})[name] = def;
  return name;
}

function freeKey(o, base) {
  if (!(base in o)) return base;
  let i = 2;
  while (base + i in o) i++;
  return base + i;
}

function newZone(place) {
  // El formato admite 8 ajustes; se deja sitio para los dos del clima. Si ya
  // no caben más ciudades, se usa la última.
  const have = Object.keys(ed.w.settings ?? {});
  const last = have.findLast((k) => ed.w.settings[k].type === "zone");
  if (last && have.length >= (have.includes("units") ? 8 : 6)) return last;
  const key = freeKey(ed.w.settings ?? {}, "zone");
  const n = Object.values(ed.w.settings ?? {}).filter((s) => s.type === "zone").length;
  (ed.w.settings ??= {})[key] = { type: "zone", label: tr("City", "Ciudad") + (n ? ` ${n + 1}` : ""), default: place };
  return key;
}

// De la plantilla de FIELDS a la de este widget, creando lo que falte.
const emit = (v, zone) => v.replace(TAG, (_, t) => {
  const [head, field] = t.split(".");
  if (head === "@place") return `{{settings.${zone}.${field}}}`;
  if (head === "@city" || head === "@units") { sourceOf("wx"); return `{{settings.${head.slice(1)}.${field}}}`; }
  return `{{${sourceOf(head.slice(1), zone)}.${field}}}`;
});

// Al revés: { v, zone }, o null si lleva algo que el editor no conoce.
function canon(text) {
  let zone = null, known = true;
  const v = text.replace(TAG, (_, t) => {
    const [head, a, b] = t.split(".");
    if (head === "settings") {
      const s = ed.w.settings?.[a];
      if (s?.type === "zone") { zone = a; return `{{@place.${b}}}`; }
      if ((a === "city" || a === "units") && sources().some(([, d]) => isWeather(d))) return `{{@${a}.${b}}}`;
      known = false;
      return "";
    }
    const d = ed.w.data?.[head];
    const kind = d && (isWeather(d) ? "wx" : { time: "time", system: "sys", media: "media" }[d.provider]);
    if (!kind) { known = false; return ""; }
    if (kind === "time" && d.zone) zone = d.zone;
    return `{{@${kind}.${a}}}`;
  });
  return known ? { v, zone } : null;
}

// Qué enseña un texto: propio, un dato (con algo delante o detrás), o una
// mezcla escrita a mano.
function readText(text) {
  if (!text.includes("{{")) return { own: true };
  const c = canon(text);
  if (c) {
    const hits = FIELDS.filter((f) => c.v.includes(f.v)).sort((a, b) => b.v.length - a.v.length);
    for (const f of hits) {
      const [before, after] = split2(c.v, f.v);
      if (!(before + after).includes("{{")) return { f, zone: c.zone, before, after };
    }
  }
  return { raw: true };
}
const split2 = (s, by) => { const i = s.indexOf(by); return [s.slice(0, i), s.slice(i + by.length)]; };
const pctField = (value) => {
  const c = typeof value === "string" ? canon(value) : null;
  return c && FIELDS.find((f) => (f.pct ?? f.num) === c.v);
};

// Datos, ajustes y permisos que ya no usa ninguna pieza; y cada cuánto se lee
// la hora: cada segundo solo si se ven los segundos.
// Lo que ya sobraba antes del cambio (`idle`) se queda: quien escribe el código
// puede declarar una fuente antes de usarla.
function tidyData(idle) {
  const w = ed.w;
  const ui = JSON.stringify(w.ui);
  const buttons = ui.includes('"button"');
  // El atajo de una nota se va con ella: sin nota, sería el de un buscador.
  if (!hasNote()) delete w.action;
  for (const [name, d] of sources()) {
    const used = new RegExp(`\\{\\{\\s*${name}\\.`).test(ui) || ui.includes(`"source":"${name}"`) || (buttons && d.provider === "media");
    if (!used) { if (!idle.has("data." + name)) delete w.data[name]; }
    else if (d.provider === "time") d.every = new RegExp(`\\{\\{\\s*${name}\\.ss\\s*\\}\\}`).test(ui) ? "1s" : "1m";
  }
  const data = JSON.stringify(w.data ?? {});
  for (const k of Object.keys(w.settings ?? {})) {
    const used = (ui + data).includes(`settings.${k}.`) || sources().some(([, d]) => d.zone === k);
    if (!used && !idle.has("settings." + k)) delete w.settings[k];
  }
  if (!sources().some(([, d]) => d.provider === "http-json")) delete w.permissions;
  else if (!sources().some(([, d]) => isWeather(d)) && !data.includes(WX_HOST)) {
    w.permissions.network = w.permissions.network?.filter((d) => d !== WX_HOST);
  }
  for (const k of ["data", "settings"]) if (w[k] && !Object.keys(w[k]).length) delete w[k];
}

// Las fuentes y los ajustes que no usa nadie.
function unused(w) {
  const ui = JSON.stringify(w.ui), data = JSON.stringify(w.data ?? {}), out = new Set();
  for (const [name, d] of Object.entries(w.data ?? {})) {
    if (!new RegExp(`\\{\\{\\s*${name}\\.`).test(ui) && !ui.includes(`"source":"${name}"`) && !(d.provider === "media" && ui.includes('"button"'))) out.add("data." + name);
  }
  for (const k of Object.keys(w.settings ?? {})) {
    if (!(ui + data).includes(`settings.${k}.`) && !Object.values(w.data ?? {}).some((d) => d.zone === k)) out.add("settings." + k);
  }
  return out;
}

// --- Las piezas -------------------------------------------------------------------

const SVG = {
  text: ["M5 6h14", "M12 6v13"],
  time: ["M12 3a9 9 0 1 0 0 18a9 9 0 1 0 0-18z", "M12 7v5l3 2"],
  date: ["M4 6h16v14H4z", "M4 10h16", "M8 3v4", "M16 3v4"],
  zone: ["M12 3a9 9 0 1 0 0 18a9 9 0 1 0 0-18z", "M3 12h18", "M12 3c3.5 3 3.5 15 0 18", "M12 3c-3.5 3-3.5 15 0 18"],
  wx: ["M7 18a4 4 0 0 1 0-8a5.5 5.5 0 0 1 10.500-1.500a4.500 4.500 0 0 1 0 9.500z"],
  ring: ["M12 4a8 8 0 1 0 8 8", "M15.500 4.800a8 8 0 0 1 3.700 3.700"],
  bar: ["M5 9h14a3 3 0 0 1 0 6H5a3 3 0 0 1 0-6z", "M5 12h6"],
  sparkline: ["M3 16l5-6l4 4l4-7l5 6"],
  gif: ["M4 5h16v14H4z", "M10 9l5 3l-5 3z"],
  image: ["M4 5h16v14H4z", "M4 16l5-5l4 4l3-3l4 4", "M15 9h.01"],
  media: ["M9 18V6l10-2v12", "M9 18a2.500 2.500 0 1 1-5 0a2.500 2.500 0 1 1 5 0", "M19 16a2.500 2.500 0 1 1-5 0a2.500 2.500 0 1 1 5 0"],
  calendar: ["M4 6h16v14H4z", "M4 10h16", "M8 14h.01", "M12 14h.01", "M16 14h.01", "M8 17h.01", "M12 17h.01"],
  note: ["M6 3h9l4 4v14H6z", "M9 11h7", "M9 15h5"],
  divider: ["M4 12h16"],
  button: ["M12 3a9 9 0 1 0 0 18a9 9 0 1 0 0-18z", "M10 9l5 3l-5 3z"],
  up: ["M12 19V5", "M6 11l6-6l6 6"],
  down: ["M12 5v14", "M6 13l6 6l6-6"],
  copy: ["M9 9h11v11H9z", "M5 15H4V4h11v1"],
  trash: ["M5 7h14", "M9 7V4h6v3", "M7 7l1 13h8l1-13"],
  file: ["M6 3h9l4 4v14H6z", "M14 3v5h5"],
  share: ["M12 16V4", "M7 9l5-5l5 5", "M5 20h14"],
};

const text = (value, style, color) => ({ type: "text", value, style, ...(color ? { color } : {}) });
const PIECES = [
  { id: "text", t: tr("Text", "Texto"), make: () => [text(tr("Your text", "Tu texto"), "body")] },
  { id: "time", t: tr("Time", "Hora"), make: () => [text(emit(fieldOf("hhmm").v), "display")] },
  { id: "date", t: tr("Date", "Fecha"), make: () => [text(emit(fieldOf("date_long").v), "body")] },
  { id: "zone", t: tr("Another city", "Otra ciudad"), make: () => {
    const zone = newZone({ id: "Tokyo Standard Time", name: tr("Tokyo", "Tokio") });
    return [{ type: "row", children: [text(emit(fieldOf("hhmm").v, zone), "title"), text(emit(fieldOf("place").v, zone), "caption")] }];
  } },
  { id: "wx", t: tr("Weather", "Clima"), make: () => [{ type: "row", children: [text(emit(fieldOf("temp").v), "title"), text(emit(fieldOf("sky").v), "body")] }] },
  { id: "calendar", t: tr("Calendar", "Calendario"), full: true, make: () => [{ type: "calendar", source: sourceOf("time") }] },
  { id: "ring", t: tr("Ring", "Anillo"), make: () => [{ type: "row", children: [{ type: "ring", value: emit(fieldOf("cpu").pct), label: emit(fieldOf("cpu").v) }, text("CPU", "caption")] }] },
  { id: "bar", t: tr("Bar", "Barra"), full: true, make: () => [{ type: "bar", value: emit(fieldOf("mem").pct) }] },
  { id: "sparkline", t: tr("Graph", "Gráfica"), full: true, make: () => [{ type: "sparkline", value: emit(fieldOf("cpu").pct), points: 40, h: 48 }] },
  { id: "media", t: tr("Music", "Música"), full: true, before: () => call("iconos"), make: () => {
    const m = sourceOf("media");
    const b = (icon, act, size, color) => ({ type: "button", icon: `assets/${icon}.png`, do: "media." + act, size, ...(color ? { color } : {}) });
    return [text(`{{${m}.title}}`, "title"), text(`{{${m}.artist}}`, "caption"),
      { type: "grid", columns: 3, children: [b("anterior", "previous", 40), b(`estado-{{${m}.playing}}`, "toggle", 56, "accent"), b("siguiente", "next", 40)] }];
  } },
  { id: "image", t: tr("Image", "Imagen"), before: pickImage, make: (img) => [{ type: "image", src: img.src, w: img.w, h: img.h }] },
  { id: "gif", t: "GIF", before: () => pickImage("image/gif,image/webp,image/png,image/apng"), make: (img) => [{ type: "image", src: img.src, w: img.w, h: img.h }] },
  { id: "note", t: tr("Note", "Nota"), full: true, once: true, make: () => [{ type: "note", h: 100, placeholder: tr("Click to write", "Haz clic para escribir") }] },
  { id: "divider", t: tr("Line", "Línea"), full: true, make: () => [{ type: "divider" }] },
];
const hasNote = () => [...walk(ed.w.ui)].some(([, n]) => n.type === "note");
// Por qué no se puede poner una nota, o nada si se puede.
const noNote = () => (hasNote() ? tr("A widget can only have one note", "Un widget solo puede tener una nota")
  : scrolls() ? tr("A note already scrolls by itself: turn off “Scroll with the wheel” to add one", "Una nota ya se recorre sola: para ponerla, quita «Recorrer con la rueda»") : "");

// El nombre y el icono de una pieza que ya está en el widget.
function describe(n) {
  if (n.type === "text") {
    const r = readText(n.value);
    if (r.f) return { t: r.f.g === "time" && r.zone ? tr("Another city", "Otra ciudad") : G[r.f.g], i: { time: r.zone ? "zone" : "time", date: "date", wx: "wx", sys: "sparkline", media: "media" }[r.f.g] };
    return { t: tr("Text", "Texto"), i: "text" };
  }
  if (n.type === "button") return { t: tr("Button", "Botón"), i: "button" };
  const p = PIECES.find((p) => p.id === n.type);
  return p ? { t: p.t, i: p.id } : { t: n.type, i: "text" };
}

// Una imagen del equipo: se reduce aquí a lo que admite el formato y se pasa
// a PNG, sea cual sea el original.
function pickImage(accept = "image/png,image/jpeg,image/webp,image/gif,image/bmp") {
  return new Promise((done) => {
    const input = el("input", { type: "file", accept });
    input.addEventListener("cancel", () => done(null));
    input.addEventListener("change", async () => {
      try {
        done(await importImage(input.files[0]));
      } catch {
        setStatus(tr("That image can’t be used", "Esa imagen no se puede usar"), true);
        done(null);
      }
    });
    input.click();
  });
}

async function importImage(file) {
  const bmp = await createImageBitmap(file);
  const moving = await importMoving(file).catch(() => null);
  let k = Math.min(1, 512 / Math.max(bmp.width, bmp.height)), blob = moving?.blob;
  while (!blob || (!moving && blob.size > 700000)) {
    const c = document.createElement("canvas");
    c.width = Math.max(1, Math.round(bmp.width * k));
    c.height = Math.max(1, Math.round(bmp.height * k));
    const g = c.getContext("2d");
    g.imageSmoothingQuality = "high";
    g.drawImage(bmp, 0, 0, c.width, c.height);
    blob = await new Promise((r) => c.toBlob(r, "image/png"));
    k *= 0.75;
  }
  const name = "img-" + randomId(10) + ".png";
  const r = await call("imagen/" + name, blob);
  if (!r.ok) throw new Error(r.error);
  const side = (n) => Math.max(8, Math.round(96 * n / Math.max(bmp.width, bmp.height)));
  natural.set("assets/" + name, bmp.width / bmp.height);
  if (moving) movingImages.set("assets/" + name, moving.lost);
  return { src: "assets/" + name, w: side(bmp.width), h: side(bmp.height) };
}

// --- GIF ---
//
// Un GIF (o un WebP o PNG animado) se pasa a PNG animado, que es lo que lee el
// motor (docs/hwidget-v1.md, `image`). Para que quepa en 1 MB sin perder
// fotogramas: una paleta de 255 colores para todos, y de cada uno solo lo que
// cambia. Si aun así no cabe, primero pierde tamaño, y solo después fluidez.

// Por ruta: lo que se perdió, para decirlo (`cut`, `small`, `slow`).
const movingImages = new Map();
const GIF = { side: 256, least: 112, frames: 120, ms: 40, seconds: 12, slowest: 200, bytes: 980000 };

// `null`: no se mueve.
async function importMoving(file) {
  if (!window.ImageDecoder || !(await ImageDecoder.isTypeSupported(file.type))) return null;
  const dec = new ImageDecoder({ data: await file.arrayBuffer(), type: file.type });
  try {
    await dec.tracks.ready;
    await dec.completed;
    const count = dec.tracks.selectedTrack.frameCount;
    if (!dec.tracks.selectedTrack.animated || count < 2) return null;
    const at = async (i) => (await dec.decode({ frameIndex: i })).image;
    // Cuánto dura cada uno; sin duración o casi, 100 ms, como el navegador.
    const times = [];
    let total = 0, side = 0;
    for (let i = 0; i < Math.min(count, 1000) && total < GIF.seconds * 1000; i++) {
      const f = await at(i);
      const ms = f.duration > 10000 ? f.duration / 1000 : 100;
      side = Math.max(f.displayWidth, f.displayHeight);
      f.close();
      times.push(ms);
      total += ms;
    }
    const lost = { cut: times.length < count };
    let k = Math.min(1, GIF.side / side), step = Math.max(GIF.ms, total / GIF.frames);
    for (let tries = 0; tries < 16; tries++) {
      const blob = await movingPng(at, times, step, k);
      if (blob.size <= GIF.bytes) return { blob, lost };
      // Lo que falta, de una vez: el peso va con el cuadrado del lado.
      const less = Math.min(0.92, Math.sqrt(GIF.bytes / blob.size) * 0.98);
      if (side * k > GIF.least) {
        k = Math.max(GIF.least / side, k * less);
        lost.small = true;
      } else if (step < GIF.slowest) {
        step = Math.min(GIF.slowest, step * 1.3);
        lost.slow = true;
      } else k *= less;
    }
    return null;
  } finally {
    dec.close();
  }
}

async function movingPng(at, times, step, k) {
  const c = document.createElement("canvas"), g = c.getContext("2d", { willReadFrequently: true });
  const frames = [];
  let now = 0, next = 0;
  for (const [i, ms] of times.entries()) {
    const start = now;
    now += ms;
    // Más seguidos de lo que se mueve: el anterior dura más.
    if (frames.length && (start < next - 1 || frames.length === GIF.frames)) { frames.at(-1).ms += ms; continue; }
    next = Math.max(next + step, start);
    const f = await at(i);
    if (!frames.length) {
      c.width = Math.max(1, Math.round(f.displayWidth * k));
      c.height = Math.max(1, Math.round(f.displayHeight * k));
      g.imageSmoothingQuality = "high";
    }
    g.clearRect(0, 0, c.width, c.height);
    g.drawImage(f, 0, 0, c.width, c.height);
    f.close();
    frames.push({ ms, px: new Uint8Array(g.getImageData(0, 0, c.width, c.height).data.buffer) });
  }
  const { palette, index } = paletteOf(frames);
  let before = null;
  for (const f of frames) {
    const now = index(f.px);
    // Solo lo que cambia, con lo demás transparente. No vale si algo pasa a
    // ser transparente: eso no se puede poner encima.
    let over = !!before;
    for (let i = 0; over && i < now.length; i++) over = now[i] === before[i] || palette[now[i]][3] === 255;
    f.over = over;
    f.data = await deflateRows(over ? now.map((v, i) => (v === before[i] ? 0 : v)) : now, c.width);
    before = now;
  }
  return joinPng(frames, palette, c.width, c.height);
}

// Una paleta para todos los fotogramas: se parte una y otra vez el grupo de
// colores que más varía. El 0 es el transparente.
function paletteOf(frames) {
  const key = (p, i) => (p[i] >> 3) << 13 | (p[i + 1] >> 3) << 8 | (p[i + 2] >> 3) << 3 | p[i + 3] >> 5;
  const n = new Uint32Array(1 << 18), sum = [0, 1, 2, 3].map(() => new Float64Array(1 << 18));
  for (const { px } of frames) for (let i = 0; i < px.length; i += 4) {
    if (px[i + 3] < 8) continue;
    const q = key(px, i);
    n[q]++;
    for (let c = 0; c < 4; c++) sum[c][q] += px[i + c];
  }
  const all = [];
  for (let q = 0; q < n.length; q++) if (n[q]) all.push({ q, n: n[q], c: sum.map((s) => s[q] / n[q]) });
  const box = (list) => {
    const total = list.reduce((a, x) => a + x.n, 0);
    const mean = [0, 1, 2, 3].map((c) => list.reduce((a, x) => a + x.c[c] * x.n, 0) / total);
    const vary = [0, 1, 2, 3].map((c) => list.reduce((a, x) => a + (x.c[c] - mean[c]) ** 2 * x.n, 0));
    return { list, mean, most: vary.indexOf(Math.max(...vary)), error: list.length > 1 ? Math.max(...vary) : 0 };
  };
  const boxes = all.length ? [box(all)] : [];
  while (boxes.length && boxes.length < 255) {
    const worst = boxes.reduce((a, b) => (b.error > a.error ? b : a));
    if (!worst.error) break;
    const { list, mean, most } = worst;
    const low = list.filter((x) => x.c[most] <= mean[most]), high = list.filter((x) => x.c[most] > mean[most]);
    if (!low.length || !high.length) { worst.error = 0; continue; }
    boxes.splice(boxes.indexOf(worst), 1, box(low), box(high));
  }
  const palette = [[0, 0, 0, 0], ...boxes.map((b) => b.mean.map((v, c) => (c === 3 && v > 247 ? 255 : Math.round(v))))];
  const to = new Uint8Array(1 << 18);
  boxes.forEach((b, i) => { for (const x of b.list) to[x.q] = i + 1; });
  const index = (px) => {
    const out = new Uint8Array(px.length / 4);
    for (let i = 0; i < out.length; i++) out[i] = px[i * 4 + 3] < 8 ? 0 : to[key(px, i * 4)];
    return out;
  };
  return { palette, index };
}

// Las filas de un PNG, cada una con su byte de filtro (ninguno), comprimidas.
async function deflateRows(px, w) {
  const h = px.length / w, rows = new Uint8Array((w + 1) * h);
  for (let y = 0; y < h; y++) rows.set(px.subarray(y * w, (y + 1) * w), y * (w + 1) + 1);
  const zip = new Blob([rows]).stream().pipeThrough(new CompressionStream("deflate"));
  return new Uint8Array(await new Response(zip).arrayBuffer());
}

function movingNote({ cut, small, slow }) {
  return (cut ? tr(" It was long: only the first seconds were kept.", " Era largo: se quedaron los primeros segundos.") : "") +
    (slow ? tr(" It was too heavy: it lost sharpness and some frames.", " Pesaba demasiado: perdió nitidez y algunos fotogramas.")
      : small ? tr(" It was heavy: it lost a little sharpness.", " Pesaba mucho: perdió algo de nitidez.") : "");
}

const CRC = Uint32Array.from({ length: 256 }, (_, n) => { for (let k = 0; k < 8; k++) n = n & 1 ? 0xedb88320 ^ (n >>> 1) : n >>> 1; return n; });

function joinPng(frames, palette, w, h) {
  const parts = [new Uint8Array([137, 80, 78, 71, 13, 10, 26, 10])];
  const chunk = (type, ...data) => {
    const n = data.reduce((a, d) => a + d.length, 0), b = new Uint8Array(n + 12), v = new DataView(b.buffer);
    v.setUint32(0, n);
    for (let i = 0; i < 4; i++) b[4 + i] = type.charCodeAt(i);
    let at = 8, crc = -1;
    for (const d of data) { b.set(d, at); at += d.length; }
    for (let i = 4; i < at; i++) crc = CRC[(crc ^ b[i]) & 255] ^ (crc >>> 8);
    v.setUint32(at, ~crc >>> 0);
    parts.push(b);
  };
  const nums = (...pairs) => {
    const b = new Uint8Array(pairs.reduce((a, [size]) => a + size, 0)), v = new DataView(b.buffer);
    let at = 0;
    for (const [size, n] of pairs) { v["setUint" + size * 8](at, n); at += size; }
    return b;
  };
  let seq = 0;
  // 8 bits por píxel, con paleta.
  chunk("IHDR", nums([4, w], [4, h], [1, 8], [1, 3], [1, 0], [1, 0], [1, 0]));
  chunk("acTL", nums([4, frames.length], [4, 0]));
  chunk("PLTE", Uint8Array.from(palette.flatMap((c) => c.slice(0, 3))));
  chunk("tRNS", Uint8Array.from(palette.map((c) => c[3])));
  for (const [i, f] of frames.entries()) {
    chunk("fcTL", nums([4, seq++], [4, w], [4, h], [4, 0], [4, 0], [2, Math.min(65535, Math.round(f.ms))], [2, 1000], [1, 0], [1, f.over ? 1 : 0]));
    if (i) chunk("fdAT", nums([4, seq++]), f.data); else chunk("IDAT", f.data);
  }
  chunk("IEND");
  return new Blob(parts, { type: "image/png" });
}

const randomId = (n) => Array.from(crypto.getRandomValues(new Uint8Array(n)), (b) => (b % 36).toString(36)).join("");

// --- Empezar y abrir ----------------------------------------------------------------

const STARTS = [
  ["clock", tr("Clock", "Reloj"), tr("The time and the date", "La hora y la fecha"), tr("My clock", "Mi reloj")],
  ["weather", tr("Weather", "Clima"), tr("The weather in your city", "El tiempo de tu ciudad"), tr("My weather", "Mi clima")],
  ["system", tr("System", "Sistema"), tr("Processor, memory, disk and network", "Procesador, memoria, disco y red"), tr("My system", "Mi sistema")],
  ["calendar", tr("Calendar", "Calendario"), tr("The month, with today marked", "El mes, con el día de hoy"), tr("My calendar", "Mi calendario")],
  ["world-clock", tr("World clock", "Reloj mundial"), tr("The time in four cities", "La hora en cuatro ciudades"), tr("My cities", "Mis ciudades")],
  ["music", tr("Music", "Música"), tr("What’s playing, with its buttons", "Lo que suena, con sus botones"), tr("My music", "Mi música")],
  ["notes", tr("Notes", "Notas"), tr("Something to remember, always in view", "Algo que recordar, siempre a la vista"), tr("My notes", "Mis notas")],
];

function renderStart() {
  const color = (state?.color ?? "").slice(1);
  if ($("starts").dataset.color === color) return;
  $("starts").dataset.color = color;
  const card = (title, sub, art, i, onclick) => el("button", { class: "card start", onclick },
    el("span", { class: "card-art alt" + (i % 4) }, art),
    el("span", { class: "card-body" }, el("strong", { text: title }), el("span", { class: "card-sub", text: sub })));
  $("starts").replaceChildren(
    card(tr("Blank", "En blanco"), tr("You place each piece", "Tú pones cada pieza"), el("span", { class: "blank", text: "+" }), 0, () => openEditor("blank", { name: tr("My widget", "Mi widget") })),
    card(tr("With your AI", "Con tu IA"), tr("Say what you want and your AI makes it", "Di qué quieres y tu IA lo hace"), el("span", { class: "blank", text: "{ }" }), 1, () => openEditor("blank", { name: tr("My widget", "Mi widget"), tab: "ai" })),
    ...STARTS.map(([id, name, sub, mine], i) => card(name, sub, el("img", { src: `plantilla/${id}.png?c=${color}`, alt: "" }), i + 2,
      () => openEditor("template:" + id, { name: mine }))));
}

// Los textos en el idioma de la página: el widget que sale de aquí lleva uno.
function localize(w) {
  const texts = w.translations?.[LANG];
  delete w.translations;
  if (!texts) return w;
  const say = (s) => (typeof s === "string" && Object.hasOwn(texts, s) ? texts[s] : s);
  const go = (v) => {
    if (Array.isArray(v)) return v.forEach(go);
    if (!v || typeof v !== "object") return;
    for (const [k, x] of Object.entries(v)) {
      if (typeof x === "string") { if (["name", "description", "label", "value", "placeholder"].includes(k)) v[k] = say(x); }
      else if (k === "map" && x) for (const m of Object.keys(x)) x[m] = say(x[m]);
      else go(x);
    }
  };
  go(w);
  return w;
}

const slug = (name) => fold(name).replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "").slice(0, 40) || "widget";
const author = () => stored("autor") ?? "";

// `from`: «blank», «template:<nombre>» o «widget:<carpeta>». Uno propio se
// sigue editando; de los demás sale uno nuevo.
async function openEditor(from, { name, own, tab = null } = {}) {
  if (!wxModel) {
    try { wxModel = localize(await (await fetch("clima.json")).json()); } catch { return; }
  }
  if (ed.w) await saveNow();
  const r = await call("abrir", { from });
  if (!r.ok) return confirmDialog(tr("It can’t be opened", "No se puede abrir"), r.error, "OK", () => {});
  let w = r.widget ?? { format: 1, id: "", name: tr("My widget", "Mi widget"), version: "1.0.0", size: { w: 260, h: 120 }, surface: "glass", ui: { type: "column", children: [] } };
  // Uno propio puede traer sus idiomas, puestos a mano en el código.
  if (!own) w = localize(w);
  const free = w.ui.type === "free";
  if (!free && w.ui.type !== "column") w.ui = { type: "column", children: [w.ui] };
  if (!own) {
    const based = from.startsWith("widget:") && w.author ? tr(`Based on “${w.name}”, by ${w.author}.`, `Basado en «${w.name}», de ${w.author}.`) : "";
    w.name = (name ?? tr(`${w.name} (my version)`, `${w.name} (mi versión)`)).slice(0, 64);
    w.id = `${OWN}${slug(w.name)}-${randomId(6)}`;
    w.version = "1.0.0";
    for (const k of ["description", "author", "homepage"]) delete w[k];
    // La licencia del original sigue valiendo en una versión suya.
    if (!based) delete w.license;
    else w.description = based.slice(0, 280);
    if (author()) w.author = author();
  }
  clearTimeout(ed.saveTimer);
  Object.assign(ed, { w, sel: null, auto: !own && !free, undo: [], redo: [], lastKey: null, boxes: new Map(), over: false, rev: 0, savedRev: 0, folder: own ? from.slice(7) : null, error: null, sharing: false, own, scroll: 0, reveal: false });
  Object.assign(cv, { on: tab != null, tab: tab ?? "code", bad: null, ask: "", fresh: false, reply: null, turn: cv.turn + 1 });
  $("ed-img").removeAttribute("src");
  $("ed-name").value = w.name;
  go("editor");
  renderEditor();
  renderCode();
  setStatus(own ? tr("On your desktop", "En tu escritorio") : tr("Nothing saved yet", "Todavía sin guardar"));
  await draw(own && !free);
}

// --- Cambios, deshacer y guardar -----------------------------------------------------

const snapshot = () => ({ json: JSON.stringify(ed.w), sel: ed.sel && pathOf(ed.sel), auto: ed.auto });

// Todo cambio pasa por aquí. Los seguidos con la misma `key` (escribir, mover
// una barra) se deshacen de una vez, y no rehacen las opciones a medias.
function change(fn, key) {
  const before = snapshot(), idle = unused(ed.w);
  fn();
  tidyTree(ed.w.ui);
  tidyData(idle);
  if (ed.sel && pathOf(ed.sel) == null) ed.sel = null;
  if (JSON.stringify(ed.w) === before.json && ed.auto === before.auto) return;
  remember(before, key);
  touched(!key);
}

// Un paso más para deshacer; los seguidos con la misma `key` son uno solo.
function remember(before, key) {
  const now = Date.now();
  if (!key || key !== ed.lastKey || now - ed.lastAt > 1500) {
    ed.undo.push(before);
    if (ed.undo.length > 100) ed.undo.shift();
  }
  ed.lastKey = key ?? null;
  ed.lastAt = now;
  ed.redo = [];
}

function touched(all) {
  ed.rev++;
  setStatus(tr("Saving…", "Guardando…"));
  if (all) renderEditor();
  else renderBar();
  syncCode(true);
  draw();
}

function travel(from, to) {
  const s = from.pop();
  if (!s) return;
  to.push(snapshot());
  ed.w = JSON.parse(s.json);
  ed.sel = s.sel ? nodeAt(s.sel) : null;
  ed.auto = s.auto;
  ed.lastKey = null;
  if (document.activeElement !== $("ed-name")) $("ed-name").value = ed.w.name;
  touched(true);
}
const undo = () => travel(ed.undo, ed.redo);
const redo = () => travel(ed.redo, ed.undo);

const empty = () => !ed.w.ui.children.length;
const drawOptions = () => ({ scale: Math.max(1, ed.zoom * devicePixelRatio), fit: ed.auto && !scrolls(), scroll: ed.scroll, accent: state?.color });

// Pide el dibujo; si algo cambia mientras llega, pide otro al acabar.
// `measure`: al abrir uno propio, ver si su alto es el del contenido.
async function draw(measure) {
  if (ed.drawing) { ed.again = true; return; }
  ed.drawing = true;
  do {
    ed.again = false;
    placeStage();
    const { w, rev } = ed;
    const refs = new Map(walk(w.ui));
    const r = await call("ver", { widget: w, opts: drawOptions(), unsaved: rev !== ed.savedRev && !empty() });
    if (ed.w !== w) { ed.again = true; continue; }
    ed.error = r.ok ? null : r.error;
    if (!r.ok) { setStatus(r.error, true); continue; }
    if (measure) { ed.auto = !scrolls() && Math.abs(r.content - w.size.h) < 1; measure = false; }
    ed.scroll = r.scroll ?? 0;
    // Una pieza recién puesta puede quedar fuera de la vista.
    const fresh = ed.reveal && r.nodes.find((n) => refs.get(n.path) === ed.sel)?.box;
    ed.reveal = false;
    if (fresh && scrolls()) {
      const past = fresh[1] + fresh[3] - (w.size.h - MARGIN);
      const by = past > 0 ? past : Math.min(0, fresh[1] - MARGIN);
      if (Math.abs(by) > 1) { ed.scroll += by; ed.again = true; continue; }
    }
    const img = new Image();
    img.src = `taller/${r.n}.png`;
    await img.decode().catch(() => {});
    if (ed.w !== w) { ed.again = true; continue; }
    if (ed.auto && !scrolls()) w.size.h = r.h;
    syncCode(false);
    $("ed-img").src = img.src;
    ed.boxes = new Map(r.nodes.filter((n) => refs.has(n.path)).map((n) => [refs.get(n.path), n.box]));
    // La que se está moviendo va por delante del dibujo.
    if (ed.moving) ed.boxes.set(ed.moving.node, ed.moving.box);
    ed.over = r.over;
    placeStage();
    renderHits();
    if (ed.rev === rev && ed.savedRev !== rev) {
      clearTimeout(ed.saveTimer);
      ed.saveTimer = setTimeout(saveNow, SAVE_MS);
    }
  } while (ed.again);
  ed.drawing = false;
}

async function saveNow(ask) {
  clearTimeout(ed.saveTimer);
  if (!ed.w || ed.rev === ed.savedRev || ed.error || ed.saving) return;
  if (empty()) return setStatus(tr("Nothing saved yet", "Todavía sin guardar"));
  const { w, rev } = ed;
  ed.saving = true;
  const r = await call("guardar", { widget: w, ask: ask === true });
  ed.saving = false;
  if (ed.w !== w) return;
  if (!r.ok) {
    setStatus(tr("Not saved: ", "Sin guardar: ") + r.error, true);
    $("ed-allow").hidden = !r.hosts;
    return;
  }
  ed.savedRev = rev;
  ed.folder = r.folder;
  previewVersion.set(r.folder, Date.now());
  if (ed.rev === rev) setStatus(tr("Saved · it’s on your desktop", "Guardado · ya está en tu escritorio"));
  else ed.saveTimer = setTimeout(saveNow, SAVE_MS);
  celebrate();
}

function setStatus(msg, bad) {
  $("ed-status").textContent = msg;
  $("ed-status").classList.toggle("bad", !!bad);
  renderMejiro();
  $("ed-allow").hidden = true;
}

async function leave(done) {
  while (ed.drawing || ed.saving) await new Promise((r) => setTimeout(r, 30));
  await saveNow();
  if (ed.rev === ed.savedRev || empty()) return closeEditor(done);
  confirmDialog(tr("Leave without saving?", "¿Salir sin guardar?"), ed.error ?? $("ed-status").textContent, tr("Leave", "Salir"), () => closeEditor(done));
}

function closeEditor(done) {
  const folder = ed.folder;
  ed.w = null;
  const c = done && folder && state?.copies.find((c) => c.widget === folder);
  if (c) selected = { copy: c.copy, widget: c.widget };
  // Recién guardado, puede que Harusaka aún no lo haya contado.
  else if (done && folder) pending = { widget: folder, copy: null };
  go(done ? "escritorio" : "widgets");
}

// --- La página ---------------------------------------------------------------------------

function renderEditor() {
  if (!ed.w) return go("crear");
  $("ed-share").hidden = !ed.sharing;
  $("ed-body").hidden = ed.sharing;
  renderBar();
  renderPieces();
  if (ed.sharing) return;
  for (const b of $("ed-mode").children) b.setAttribute("aria-pressed", (b.dataset.mode === "free") === isFree() ? "true" : "false");
  placeStage();
  renderHits();
  renderOptions();
}

function renderBar() {
  $("ed-undo").disabled = !ed.undo.length || ed.sharing;
  $("ed-redo").disabled = !ed.redo.length || ed.sharing;
  $("ed-to-share").disabled = empty() || ed.sharing;
  $("ed-code-open").disabled = ed.sharing;
}

function renderPieces() {
  const why = noNote();
  const box = $("ed-pieces");
  if (!box.children.length) {
    box.append(...PIECES.map((p) => {
      const b = el("button", { class: "piece", "data-piece": p.id }, icon(SVG[p.id]), el("span", { text: p.t }));
      b.addEventListener("pointerdown", (e) => startDrag(e, { piece: p }));
      b.addEventListener("click", (e) => { if (e.detail === 0) addPiece(p); });
      return b;
    }));
  }
  const b = box.querySelector("[data-piece=note]");
  b.disabled = !!why;
  b.title = why;
}

// El tamaño del widget en el centro: al doble como mucho, y que quepa entero.
function placeStage() {
  const stage = $("ed-stage"), { w, h } = ed.w.size;
  if (!stage.clientWidth) return;
  ed.zoom = Math.max(0.4, Math.min(1.75, (stage.clientWidth - 72) / w, (stage.clientHeight - 150) / Math.max(h, 60)));
  const s = $("ed-canvas").style;
  s.width = w * ed.zoom + "px";
  s.height = h * ed.zoom + "px";
  $("ed-canvas").classList.toggle("empty", empty());
  $("ed-img").hidden = empty();
  // Lo que se recorre se corta en los márgenes, y sus zonas con él.
  $("ed-hits").style.clipPath = scrolls() ? `inset(${MARGIN * ed.zoom}px 0)` : "";
  renderMejiro();
}

function renderHits() {
  const at = document.activeElement?.closest?.(".hit") ? pathOf(ed.sel) : null;
  // Si se pisan, la más pequeña queda encima para poder pulsarla.
  const area = ([, [, , w, h]]) => w * h;
  $("ed-hits").replaceChildren(...[...ed.boxes].filter(([n]) => isLeaf(n) && pathOf(n) != null).sort((a, b) => area(b) - area(a)).map(([n, box]) => {
    const [x, y, w, h] = pad(box);
    const b = el("button", { class: "hit" + (n === ed.sel ? " on" : ""), "aria-label": describe(n).t, "aria-pressed": n === ed.sel ? "true" : "false", "data-path": pathOf(n) });
    Object.assign(b.style, { left: x * ed.zoom + "px", top: y * ed.zoom + "px", width: w * ed.zoom + "px", height: h * ed.zoom + "px" });
    b.addEventListener("pointerdown", (e) => (e.target.matches(".corner") ? startResize(e, n, box) : startDrag(e, { node: n })));
    b.addEventListener("click", (e) => { if (e.detail === 0) select1(n); });
    if (n === ed.sel && (SIZES[n.type] || (isFree() && FULL.has(n.type)))) b.append(el("span", { class: "corner", title: tr("Drag to resize", "Arrastra para cambiar el tamaño") }));
    b.addEventListener("dblclick", () => $("ed-options").querySelector("input[type=text], input:not([type])")?.select());
    return b;
  }));
  if (at != null) $("ed-hits").querySelector(`[data-path="${at}"]`)?.focus();
  $("ed-hint").hidden = empty();
  $("ed-hint").textContent = ed.over ? tr("It doesn’t fit: use a wider widget or smaller pieces", "No cabe: ensancha el widget o haz algo más pequeño") : isFree()
    ? tr("Drag each piece anywhere. It sticks to the edges, the center and the other pieces.", "Arrastra cada pieza a donde quieras. Se pega a los bordes, al centro y a las demás.")
    : tr("Click a piece to change it. Drag it to move it.", "Haz clic en una pieza para cambiarla. Arrástrala para moverla.");
  $("ed-hint").classList.toggle("bad", ed.over);
}

// Una línea o un texto vacío también se tienen que poder pulsar.
function pad([x, y, w, h]) {
  const grow = (v, min) => Math.max(0, (min - v) / 2);
  const gx = grow(w, 14) + 2, gy = grow(h, 14);
  return [x - gx, y - gy, w + 2 * gx, h + 2 * gy];
}

function select1(n) {
  ed.sel = n;
  ed.lastKey = null;
  for (const b of $("ed-hits").children) {
    const on = !!n && b.dataset.path === pathOf(n);
    b.classList.toggle("on", on);
    b.setAttribute("aria-pressed", on ? "true" : "false");
  }
  renderHits();
  renderOptions();
  showInCode(n);
}

// --- Añadir y mover -------------------------------------------------------------------------

async function addPiece(p, target) {
  if (p.once && noNote()) return;
  const w = ed.w;
  const got = p.before ? await p.before() : null;
  if (!ed.w || ed.w !== w || ((p.id === "image" || p.id === "gif") && !got)) return;
  if (isFree()) return addFree(p, got, target);
  change(() => {
    const nodes = p.make(got);
    const at = target ?? (ed.sel ? { parent: ed.w.ui, index: ed.w.ui.children.indexOf(lineOf(ed.sel)) + 1 } : { parent: ed.w.ui, index: ed.w.ui.children.length });
    put(at, nodes);
    ed.sel = firstLeaf(nodes[0]);
    ed.reveal = true;
  });
}
// --- Colocación libre -------------------------------------------------------------------------
//
// `free` (docs/hwidget-v1.md): cada pieza lleva su sitio, `x` e `y`. Pegada a
// un margen o al centro se guarda así, no con un número: sigue centrada
// aunque cambien su texto o el ancho del widget.

const isFree = () => ed.w.ui.type === "free";
const MARGIN = 16;
const leavesOf = (n) => (isLeaf(n) ? [n] : n.children.flatMap(leavesOf));
const px = (v) => Math.max(0, Math.round(v));

// De líneas a libre: cada pieza se queda justo donde está.
function toFree() {
  change(() => {
    const { w } = ed.w.size;
    const kids = leavesOf(ed.w.ui).filter((n) => ed.boxes.has(n));
    for (const n of kids) {
      const [x, y, bw] = ed.boxes.get(n);
      const near = (a, b) => Math.abs(a - b) < 1;
      if (FULL.has(n.type)) n.w = px(bw);
      n.x = near(x, MARGIN) ? "start" : near(x + bw / 2, w / 2) ? "center" : near(x + bw, w - MARGIN) ? "end" : px(x);
      n.y = px(y + ed.scroll);
    }
    // Todo a la vista: en libre no se recorre.
    if (scrolls()) ed.w.size.h = Math.min(1600, Math.max(ed.w.size.h, ...kids.map((n) => n.y + Math.ceil(ed.boxes.get(n)[3]) + MARGIN)));
    ed.w.ui = { type: "free", children: kids };
    ed.auto = false;
  });
}

// Y al revés: por alturas, y las que están a la par, en la misma línea.
function toLines() {
  change(() => {
    const at = (n) => ed.boxes.get(n) ?? [0, 0, 0, 0];
    const mid = (n) => at(n)[1] + at(n)[3] / 2;
    const lines = [];
    for (const n of [...ed.w.ui.children].sort((a, b) => mid(a) - mid(b))) {
      const last = lines.at(-1);
      if (last && !isFull(n) && !isFull(last[0]) && mid(n) - mid(last[0]) < Math.min(at(n)[3], at(last[0])[3]) / 2) last.push(n);
      else lines.push([n]);
    }
    const children = lines.map((line) => {
      line.sort((a, b) => at(a)[0] - at(b)[0]);
      const one = line.length === 1 ? line[0] : { type: "row", children: line };
      return line.length === 1 && one.x === "center" && !isFull(one) ? { type: "grid", columns: 1, children: [one] } : one;
    });
    for (const n of ed.w.ui.children) {
      delete n.x;
      delete n.y;
      if (n.type !== "image") delete n.w;
    }
    ed.w.ui = { type: "column", children };
    ed.auto = true;
  });
}

// Una pieza nueva puede ser varias (la hora y su ciudad): se le pregunta al
// motor cómo quedan juntas, y se sueltan así donde toca.
async function addFree(p, got, point) {
  const real = ed.w;
  ed.w = structuredClone(real);
  // Antes que nada las piezas: crean los datos y ajustes que usan.
  const children = p.make(got);
  const probe = { ...ed.w, ui: { type: "column", children }, action: undefined };
  ed.w = real;
  const r = await call("ver", { widget: probe, opts: { scale: 1, fit: true } });
  if (ed.w !== real) return;
  if (!r.ok) return setStatus(r.error, true);
  const boxes = new Map(r.nodes.map((n) => [n.path, n.box]));
  change(() => {
    const block = { type: "column", children: p.make(got) };
    const parts = [...walk(block)].filter(([, n]) => isLeaf(n)).map(([path, n]) => [n, boxes.get(path)]);
    const left = Math.min(...parts.map(([, b]) => b[0])), top = Math.min(...parts.map(([, b]) => b[1]));
    const w = Math.max(...parts.map(([, b]) => b[0] + b[2])) - left, h = Math.max(...parts.map(([, b]) => b[1] + b[3])) - top;
    const { size } = ed.w;
    let x = MARGIN, y = MARGIN;
    if (point) {
      x = Math.max(0, Math.min(size.w - w, point.x - w / 2));
      y = Math.max(0, Math.min(size.h - h, point.y - h / 2));
    } else {
      // Debajo de todo; si no cabe, el widget crece.
      for (const n of ed.w.ui.children) { const b = ed.boxes.get(n); if (b) y = Math.max(y, b[1] + b[3] + 4); }
      if (y + h > size.h) size.h = Math.min(1600, Math.ceil(y + h + MARGIN));
    }
    for (const [n, b] of parts) {
      n.x = px(x + b[0] - left);
      n.y = px(y + b[1] - top);
      if (!point && n.x === MARGIN) n.x = "start";
      if (FULL.has(n.type)) n.w = px(b[2]);
      ed.w.ui.children.push(n);
    }
    ed.sel = parts[0][0];
  });
}

// El imán. En cada eje, lo más cercano entre los márgenes, el centro y las
// demás piezas. Se pega a pocos píxeles y cuesta algo más soltarse.
const STICK = 6, LET_GO = 11;
function magnet(v, own, all, others, held) {
  const spots = [
    { at: MARGIN, line: MARGIN, name: "start" },
    { at: (all - own) / 2, line: all / 2, name: "center" },
    { at: all - MARGIN - own, line: all - MARGIN, name: "end" },
    ...others.flatMap(([o, size]) => [{ at: o, line: o }, { at: o + (size - own) / 2, line: o + size / 2 }, { at: o + size - own, line: o + size }]),
  ];
  let best = null;
  for (const s of spots) {
    s.key = s.name ?? s.line + "/" + s.at;
    const far = Math.abs(s.at - v) * ed.zoom;
    if (far > (s.key === held ? LET_GO : STICK)) continue;
    // Gana la que ya la tiene; y los márgenes y el centro, a otra pieza que
    // esté casi igual de cerca.
    const score = far - (s.key === held ? LET_GO : 0) - (s.name ? 3 : 0);
    if (!best || score < best.score) best = { ...s, score };
  }
  return best;
}

function startMove(e, node) {
  const x0 = e.clientX, y0 = e.clientY, from = ed.boxes.get(node);
  if (!from) return;
  let moving = false, heldX = null, heldY = null;
  const guide = (id, prop, s) => { $(id).hidden = !s; if (s) $(id).style[prop] = s.line * ed.zoom + "px"; };
  const move = (e) => {
    if (!moving) {
      if (Math.hypot(e.clientX - x0, e.clientY - y0) < 4) return;
      moving = true;
      select1(node);
      document.body.classList.add("dragging-piece");
    }
    const { w: W, h: H } = ed.w.size, [, , w, h] = from;
    const keep = (v, own, all) => Math.max(0, Math.min(Math.max(0, all - own), v));
    const x = keep(from[0] + (e.clientX - x0) / ed.zoom, w, W), y = keep(from[1] + (e.clientY - y0) / ed.zoom, h, H);
    const rest = [...ed.boxes].filter(([n]) => n !== node && isLeaf(n) && pathOf(n) != null).map(([, b]) => b);
    const sx = magnet(x, w, W, rest.map((b) => [b[0], b[2]]), heldX), sy = magnet(y, h, H, rest.map((b) => [b[1], b[3]]), heldY);
    heldX = sx?.key;
    heldY = sy?.key;
    guide("ed-gx", "left", sx);
    guide("ed-gy", "top", sy);
    ed.moving = { node, box: [sx?.at ?? x, sy?.at ?? y, w, h] };
    ed.boxes.set(node, ed.moving.box);
    ed.lastAt = Date.now();
    change(() => { node.x = sx?.name ?? px(sx?.at ?? x); node.y = sy?.name ?? px(sy?.at ?? y); }, "move");
    renderHits();
  };
  const end = () => {
    window.removeEventListener("pointermove", move, true);
    for (const k of ["pointerup", "pointercancel"]) window.removeEventListener(k, end, true);
    document.body.classList.remove("dragging-piece");
    $("ed-gx").hidden = $("ed-gy").hidden = true;
    ed.moving = null;
    ed.lastKey = null;
    if (!moving) return select1(node);
    draw();
    renderOptions();
  };
  window.addEventListener("pointermove", move, true);
  for (const k of ["pointerup", "pointercancel"]) window.addEventListener(k, end, true);
}

// Con las flechas, de píxel en píxel (con Mayús, de diez en diez).
function nudge(node, dx, dy) {
  const b = ed.boxes.get(node);
  if (!b) return;
  const now = (v, i) => (typeof v === "number" ? v : b[i]);
  change(() => {
    if (dx) node.x = Math.min(px(now(node.x, 0) + dx), px(ed.w.size.w - 8));
    if (dy) node.y = Math.min(px(now(node.y, 1) + dy), px(ed.w.size.h - 8));
  }, "nudge");
}

const firstLeaf = (n) => (isLeaf(n) ? n : firstLeaf(n.children[0]));

// Un sitio: { parent, index } o, para hacer una fila, { beside, after }.
function put(at, nodes) {
  if (at.beside) {
    const p = parentOf(at.beside);
    swap(p, at.beside, { type: "row", children: at.after ? [at.beside, ...nodes] : [...nodes, at.beside] });
    return;
  }
  if (at.parent.type === "grid") at.parent.columns += nodes.length;
  at.parent.children.splice(at.index, 0, ...nodes);
}

function moveNode(node, at) {
  change(() => {
    const p = parentOf(node);
    const i = p.children.indexOf(node);
    // Primero se pone y luego se quita, para no perder el sitio; en medio,
    // un hueco que ocupa el lugar de la pieza.
    const gap = { type: "divider" };
    p.children[i] = gap;
    if (p.type === "grid" && p.children.length <= p.columns && p.columns > 1) p.columns -= 1;
    put(at, [node]);
    const q = parentOf(gap);
    q.children.splice(q.children.indexOf(gap), 1);
    ed.sel = node;
  });
}

// Dónde caería una pieza soltada en (x, y), en las medidas del widget, y la
// raya que lo enseña. `alone`: necesita una línea para ella.
function dropAt(x, y, dragged, alone) {
  const root = ed.w.ui;
  const all = [...ed.boxes].filter(([n]) => isLeaf(n) && n !== dragged && pathOf(n) != null);
  const wide = ed.w.size.w - 32;
  if (!all.length) return { parent: root, index: root.children.length, mark: [16, ed.w.size.h / 2, wide, 0] };
  const far = ([bx, by, bw, bh]) => Math.hypot(Math.max(bx - x, 0, x - bx - bw), 3 * Math.max(by - y, 0, y - by - bh));
  const [near, box] = all.reduce((a, b) => (far(b[1]) < far(a[1]) ? b : a));
  const [bx, by, bw, bh] = box;
  const v = (y - by) / Math.max(bh, 1);
  const p = parentOf(near);
  if (!alone && !isFull(near) && v > 0.22 && v < 0.78) {
    const after = x > bx + bw / 2;
    const mark = [after ? bx + bw + 2 : bx - 3, by, 0, bh];
    const i = p.children.indexOf(near) + (after ? 1 : 0);
    if (p.type === "row") return { parent: p, index: i, mark };
    if (p.type === "grid" && p.columns > 1 && p.children.length <= p.columns && p.columns < MAX_CHILD_COLUMNS) return { parent: p, index: i, mark };
    return { beside: near, after, mark };
  }
  // Encima o debajo: de la pieza, si está en una columna; si no, de su línea.
  let n = near;
  if (alone) n = lineOf(near);
  else while (parentOf(n).type !== "column") n = parentOf(n);
  const [lx, ly, lw, lh] = ed.boxes.get(n) ?? box;
  const col = parentOf(n);
  const below = y > ly + lh / 2;
  const w = col === root ? wide : Math.max(lw, 40);
  return { parent: col, index: col.children.indexOf(n) + (below ? 1 : 0), mark: [lx, below ? ly + lh : ly, w, 0] };
}

// Arrastrar una pieza nueva o una del widget. Sin mover el ratón, es un clic.
function startDrag(e, { piece, node }) {
  if (e.button !== 0 || (piece && e.currentTarget.disabled)) return;
  e.preventDefault();
  e.currentTarget.focus({ preventScroll: true });
  if (node && isFree()) return startMove(e, node);
  const x0 = e.clientX, y0 = e.clientY;
  let moving = false, at = null;
  const ghost = $("ed-ghost"), mark = $("ed-mark");
  const alone = piece ? !!piece.full || ["wx", "zone", "ring"].includes(piece.id) : isFull(node);
  const move = (e) => {
    if (!moving) {
      if (Math.hypot(e.clientX - x0, e.clientY - y0) < 5) return;
      moving = true;
      if (node) select1(node);
      const d = piece ? { t: piece.t, i: piece.id } : describe(node);
      ghost.replaceChildren(icon(SVG[d.i]), d.t);
      ghost.hidden = false;
      document.body.classList.add("dragging-piece");
    }
    ghost.style.left = e.clientX + 12 + "px";
    ghost.style.top = e.clientY + 10 + "px";
    const s = $("ed-stage").getBoundingClientRect(), c = $("ed-canvas").getBoundingClientRect();
    const inside = e.clientX > s.left && e.clientX < s.right && e.clientY > s.top && e.clientY < s.bottom;
    const x = (e.clientX - c.left) / ed.zoom, y = (e.clientY - c.top) / ed.zoom;
    at = !inside ? null : isFree() ? { x, y } : dropAt(x, y, node, alone);
    mark.hidden = !at?.mark;
    if (at?.mark) {
      const [x, y, w, h] = at.mark.map((v) => v * ed.zoom);
      Object.assign(mark.style, { left: x - 1 + "px", top: y - 1 + "px", width: Math.max(w, 3) + "px", height: Math.max(h, 3) + "px" });
    }
  };
  const end = (e) => {
    for (const [k, f] of Object.entries(on)) window.removeEventListener(k, f, true);
    ghost.hidden = mark.hidden = true;
    document.body.classList.remove("dragging-piece");
    if (e.type !== "pointerup") return;
    if (!moving) { if (piece) addPiece(piece); else select1(node); return; }
    if (!at) return;
    if (piece) addPiece(piece, at);
    else if (at.beside !== node) moveNode(node, at);
  };
  const esc = (e) => { if (e.key === "Escape") { e.stopPropagation(); end(e); } };
  const on = { pointermove: move, pointerup: end, pointercancel: end, keydown: esc };
  for (const [k, f] of Object.entries(on)) window.addEventListener(k, f, true);
}

// Agrandar o encoger desde la esquina, sin deformar.
function startResize(e, node, [, , w, h]) {
  if (e.button !== 0) return;
  e.preventDefault();
  e.stopPropagation();
  const x0 = e.clientX, y0 = e.clientY, size = sizeOf(node), first = { w: node.w, h: node.h };
  ed.lastKey = null;
  document.body.classList.add("resizing-piece");
  const move = (e) => {
    const k = 1 + ((e.clientX - x0) * w + (e.clientY - y0) * h) / ed.zoom / (w * w + h * h);
    // Todo el gesto es un solo cambio para deshacer, aunque sea lento.
    ed.lastAt = Date.now();
    if (FULL.has(node.type)) {
      const [min, max] = { sparkline: [16, 128], note: [40, 1200] }[node.type] ?? [];
      change(() => {
        node.w = Math.min(Math.max(16, px(w + (e.clientX - x0) / ed.zoom)), 1600);
        if (min) node.h = Math.min(max, Math.max(min, px(h + (e.clientY - y0) / ed.zoom)));
      }, "corner");
      return;
    }
    change(() => { if (first.w) Object.assign(node, first); setSize(node, size * k); }, "corner");
    const input = $("ed-size")?.querySelector("input");
    if (input && Number(input.value) !== sizeOf(node)) $("ed-size").replaceWith(sizeSlider(node));
  };
  const end = () => {
    window.removeEventListener("pointermove", move, true);
    for (const k of ["pointerup", "pointercancel"]) window.removeEventListener(k, end, true);
    document.body.classList.remove("resizing-piece");
    ed.lastKey = null;
    renderOptions();
  };
  window.addEventListener("pointermove", move, true);
  for (const k of ["pointerup", "pointercancel"]) window.addEventListener(k, end, true);
}

function moveLine(node, by) {
  const kids = ed.w.ui.children, i = kids.indexOf(lineOf(node)), j = i + by;
  if (j < 0 || j >= kids.length) return;
  change(() => { [kids[i], kids[j]] = [kids[j], kids[i]]; });
}

function removeNode(node) {
  change(() => {
    const p = parentOf(node);
    if (p.type === "grid" && p.children.length <= p.columns && p.columns > 1) p.columns -= 1;
    p.children.splice(p.children.indexOf(node), 1);
    ed.sel = null;
  });
}

function duplicate(node) {
  change(() => {
    const p = parentOf(node), copy = structuredClone(node);
    if (isFree()) {
      const [x, y] = ed.boxes.get(node) ?? [0, 0];
      Object.assign(copy, { x: px(x + 12), y: px(y + 12) });
    }
    if (p.type === "grid" && p.children.length <= p.columns && p.columns < MAX_CHILD_COLUMNS) p.columns += 1;
    p.children.splice(p.children.indexOf(node) + 1, 0, copy);
    ed.sel = copy;
  });
}

// --- Las opciones ------------------------------------------------------------------------------

const field = (label, ...body) => el("div", { class: "field" }, el("div", { class: "field-label", text: label }), ...body);

function segmented(label, options, value, onpick) {
  return field(label, el("div", { class: "segmented", role: "group", "aria-label": label },
    ...options.map(([id, text, title]) => el("button", { text, title, "aria-pressed": id === value ? "true" : "false", onclick: () => { if (id !== value) onpick(id); } }))));
}

function slider(label, value, min, max, step, onmove, unit = "") {
  const out = el("span", { class: "field-value", text: value + unit });
  const input = el("input", { class: "range", type: "range", min, max, step, value, "aria-label": label });
  const paint = () => input.style.setProperty("--fill", ((input.value - min) / (max - min)) * 100 + "%");
  input.addEventListener("input", () => { paint(); out.textContent = input.value + unit; onmove(Number(input.value)); });
  paint();
  return el("div", { class: "field" }, el("div", { class: "field-head" }, el("div", { class: "field-label", text: label }), out), input);
}

function toggle(label, on, onflip, help) {
  return el("div", { class: "field" }, el("label", { class: "sync toggle" },
    el("span", { class: "switch" }, el("input", { type: "checkbox", ...(on ? { checked: true } : {}), onchange: (e) => onflip(e.target.checked) }), el("span", { class: "sr", text: label }), el("span", { class: "track" })),
    el("span", { "aria-hidden": "true", text: label })),
  help ? el("div", { class: "field-help muted", text: help }) : null);
}

function textInput(label, value, oninput, max = 200) {
  const id = "ed-in-" + randomId(6);
  return el("div", { class: "field" }, el("label", { class: "field-label", for: id, text: label }),
    el("input", { class: "input", id, value, maxlength: max, autocomplete: "off", spellcheck: "false", oninput: (e) => oninput(e.target.value) }));
}

function fieldSelect(current, options, onpick, first = []) {
  const id = "ed-what";
  const groups = [...new Set(options.map((f) => f.g))];
  const option = (v, t) => el("option", { value: v, text: t, selected: v === current });
  return el("div", { class: "field" }, el("label", { class: "field-label", for: id, text: tr("What it shows", "Qué enseña") }),
    el("select", { class: "input", id, onchange: (e) => onpick(e.target.value) },
      ...first.map(([v, t]) => option(v, t)),
      ...groups.map((g) => el("optgroup", { label: G[g] }, ...options.filter((f) => f.g === g).map((f) => option(f.id, f.t))))));
}

const COLORS = [
  [null, tr("Normal", "Normal"), "#f3f3f5"], ["muted", tr("Soft", "Suave"), "#a6a6ad"], ["accent", tr("Harusaka color", "Color de Harusaka"), "var(--accent)"],
  ["good", tr("Green", "Verde"), "#4fc9a4"], ["warn", tr("Yellow", "Amarillo"), "#e9b44c"], ["bad", tr("Red", "Rojo"), "#f2665e"],
];

// `normal`: cómo es sin color; en barras, anillos y gráficas, el de Harusaka.
function colorField(n, { normal = "#f3f3f5", noAccent = false, title } = {}) {
  const now = typeof n.color === "object" ? undefined : n.color ?? null;
  const dots = COLORS.filter(([id]) => !(noAccent && id === "accent")).map(([id, name, c]) => {
    const b = el("button", { class: "swatch", title: id === null && title ? title : name, "aria-label": id === null && title ? title : name, "aria-pressed": id === now ? "true" : "false", onclick: () => change(() => setColor(n, id)) });
    b.style.setProperty("--c", id === null ? normal : c);
    return b;
  });
  return field("Color", el("div", { class: "swatches panels" }, ...dots));
}
function setColor(n, c) { if (c == null) delete n.color; else n.color = c; }

// Que el color avise solo: rojo y amarillo al acercarse al límite.
function alertField(n, f) {
  if (!f?.pct) return null;
  const on = typeof n.color === "object";
  const rules = f.low ? [{ below: 10, color: "bad" }, { below: 20, color: "warn" }] : [{ above: 90, color: "bad" }, { above: 70, color: "warn" }];
  return toggle(tr("Warn with the color", "Avisar con el color"), on, (yes) => change(() => {
    if (!yes) return setColor(n, null);
    n.color = { ...(n.type === "text" ? { from: emit(f.pct) } : {}), when: rules };
  }), f.low ? tr("Yellow below 20%, red below 10%.", "Amarillo por debajo del 20 %, rojo por debajo del 10 %.") : tr("Yellow above 70%, red above 90%.", "Amarillo por encima del 70 %, rojo por encima del 90 %."));
}

// Un ajuste del widget (ciudad, zona, unidades): aquí se cambia el que trae.
function settingField(key) {
  const s = { ...ed.w.settings[key], name: key };
  if (s.type === "choice") s.options = Object.entries(s.options).map(([id, o]) => ({ id, label: o.label }));
  const on = { id: "ed-set-" + key, set: (v) => change(() => { ed.w.settings[key].default = v; }) };
  return { place: placeField, zone: zoneField, choice: choiceField }[s.type]?.(null, s, s.default, on);
}

// La ciudad de una hora: la del equipo o la de una zona.
function cityField(n, r) {
  if (r.zone) return zoneField(null, { ...ed.w.settings[r.zone], name: r.zone, label: tr("City", "Ciudad") }, ed.w.settings[r.zone].default, { id: "ed-zone", set: (v) => change(() => {
    if (v !== "local") { ed.w.settings[r.zone].default = v; return; }
    // Otra vez la hora del equipo. Sin zona no hay nombre ni diferencia.
    if (!r.f.zoned) n.value = r.before + emit(r.f.v) + r.after;
    else ed.w.settings[r.zone].default = "local";
  }) });
  return zoneField(null, { name: "local", label: tr("City", "Ciudad") }, "local", { id: "ed-zone", set: (v) => {
    if (v !== "local") change(() => { n.value = r.before + emit(r.f.v, newZone(v)) + r.after; });
  } });
}

function renderOptions() {
  const box = $("ed-options"), n = ed.sel;
  const top = box.scrollTop;
  if (!n) { box.replaceChildren(...widgetOptions()); box.scrollTop = top; return; }
  const d = describe(n);
  box.replaceChildren(
    el("h2", { class: "ed-title" }, icon(SVG[d.i]), d.t),
    ...(OPTIONS[n.type]?.(n) ?? [el("div", { class: "note", text: tr("This piece can be moved or removed. To change it, open “Code & AI”.", "Esta pieza se puede mover o quitar. Para cambiarla, abre «Código e IA».") })]).filter(Boolean),
    placeOptions(n),
    el("div", { class: "ed-last" },
      n.type === "note" ? null : el("button", { class: "btn", onclick: () => duplicate(n) }, icon(SVG.copy), tr("Duplicate", "Duplicar")),
      el("button", { class: "btn danger", onclick: () => removeNode(n) }, icon(SVG.trash), tr("Remove", "Quitar"))));
  box.scrollTop = top;
}

const OPTIONS = {
  text(n) {
    const r = readText(n.value);
    const first = [["own", tr("Your own text", "Tu propio texto")]];
    if (r.raw) first.push(["raw", tr("Several things", "Varias cosas")]);
    const out = [fieldSelect(r.f?.id ?? (r.raw ? "raw" : "own"), FIELDS, (id) => {
      if (id === "raw") return;
      change(() => {
        if (id === "own") { n.value = tr("Your text", "Tu texto"); if (typeof n.color === "object") delete n.color; return; }
        const f = fieldOf(id);
        // El nombre de la ciudad y la diferencia necesitan una.
        const zone = f.g === "time" || f.g === "date" ? r.zone ?? (f.zoned ? newZone({ id: "Tokyo Standard Time", name: tr("Tokyo", "Tokio") }) : null) : null;
        n.value = (r.before ?? "") + emit(f.v, zone) + (r.after ?? "");
        if (typeof n.color === "object") delete n.color;
      });
    }, first)];
    if (r.f) {
      const write = (k) => (v) => { r[k] = v; change(() => { n.value = r.before + emit(r.f.v, r.zone) + r.after; }, "around"); };
      if (r.f.g === "time" || r.f.g === "date") out.push(cityField(n, r));
      if (r.f.g === "wx") out.push(settingField("city"), settingField("units"));
      out.push(el("div", { class: "pair" }, textInput(tr("Before", "Delante"), r.before, write("before")), textInput(tr("After", "Detrás"), r.after, write("after"))));
    } else {
      out.push(textInput(tr("Text", "Texto"), n.value, (v) => change(() => { n.value = v; }, "text"), 1000));
      if (r.raw) out.push(el("div", { class: "field-help muted", text: tr("What’s between {{ }} is replaced by its value.", "Lo que va entre {{ }} se cambia por su valor.") }));
    }
    out.push(segmented(tr("Style", "Estilo"), [["display", tr("Large", "Grande")], ["title", tr("Title", "Título")], ["body", tr("Text", "Texto")], ["caption", tr("Soft", "Suave")]], n.style ?? "body", (v) => change(() => { n.style = v; delete n.size; })));
    out.push(sizeSlider(n), fontField(n));
    out.push(colorField(n, { normal: n.style === "caption" ? "#a6a6ad" : "#f3f3f5" }), alertField(n, r.f));
    return out;
  },
  ring(n) {
    const f = pctField(n.value);
    return [...meter(n, f), toggle(tr("Show the number", "Enseñar el número"), !!n.label, (on) => change(() => { if (on) n.label = (f ? emit(f.pct) : n.value) + "%"; else delete n.label; })), shapeColor(n), alertField(n, f)];
  },
  bar(n) {
    const f = pctField(n.value);
    return [...meter(n, f), shapeColor(n), alertField(n, f)];
  },
  sparkline(n) {
    const f = pctField(n.value);
    return [fieldSelect(f?.id, FIELDS.filter((f) => f.graph), (id) => change(() => {
      n.value = emit(fieldOf(id).pct ?? fieldOf(id).num);
      if (typeof n.color === "object") delete n.color;
    })), slider(tr("Height", "Alto"), n.h ?? 32, 16, 128, 4, (v) => change(() => { n.h = v; }, "h")), shapeColor(n), alertField(n, f)];
  },
  image(n) {
    return [
      el("button", { class: "btn", text: tr("Change image…", "Cambiar imagen…"), onclick: async () => {
        const img = await pickImage();
        if (img && pathOf(n) != null) change(() => { const k = Math.max(n.w, n.h) / Math.max(img.w, img.h); if (n.crop) { n.src = img.src; delete n.crop.x; delete n.crop.y; delete n.crop.zoom; } else Object.assign(n, { src: img.src, w: clampSide(img.w * k), h: clampSide(img.h * k) }); });
      } }),
      movingImages.has(n.src) ? el("div", { class: "note", text: tr("It moves on your desktop, while nothing covers it. Here you see it still.", "Se mueve en tu escritorio, mientras nada lo tape. Aquí lo ves quieto.") + movingNote(movingImages.get(n.src)) }) : null,
      sizeSlider(n),
      ...cropFields(n),
      colorField(n, { title: tr("Its own colors", "Sus colores"), normal: "conic-gradient(#f26d6d, #f2c66d, #6ddb8f, #6dc8f2, #a98cf2, #f26d6d)" }),
    ];
  },
  button(n) {
    const icons = { "media.previous": "assets/anterior.png", "media.next": "assets/siguiente.png" };
    return [
      segmented(tr("What it does", "Qué hace"), [["media.previous", tr("Previous", "Anterior")], ["media.toggle", tr("Pause", "Pausa")], ["media.next", tr("Next", "Siguiente")]], n.do, async (v) => {
        await call("iconos");
        change(() => { n.do = v; n.icon = icons[v] ?? `assets/estado-{{${sourceOf("media")}.playing}}.png`; });
      }),
      sizeSlider(n),
      colorField(n),
    ];
  },
  calendar: (n) => [colorField(n, { normal: "var(--accent)", noAccent: true, title: tr("Harusaka color", "Color de Harusaka") }), el("div", { class: "note", text: tr("The color is for today’s circle.", "El color es el del círculo de hoy.") })],
  note: (n) => [
    slider(tr("Height", "Alto"), n.h, 40, 400, 10, (v) => change(() => { n.h = v; }, "h")),
    textInput(tr("When it’s empty", "Cuando está vacía"), n.placeholder ?? "", (v) => change(() => { n.placeholder = v; }, "ph"), 120),
    el("div", { class: "note", text: tr("You write in it on your desktop, by clicking it.", "Se escribe en ella en tu escritorio, con un clic.") }),
  ],
  divider: () => [],
};
// Las fuentes del formato (docs/hwidget-v1.md, `font`), cada una escrita con su
// letra. Son de Windows: la página también las tiene.
// --- Recortar una imagen ---

// Ancho entre alto de cada imagen, para volver a su forma de siempre.
const natural = new Map();
const setBox = (n, side, ratio) => Object.assign(n, { w: clampSide(ratio >= 1 ? side : side * ratio), h: clampSide(ratio >= 1 ? side / ratio : side) });
const SHAPES = [
  [null, tr("Whole", "Entera"), "M3 6h18v12H3z"],
  ["square", tr("Square", "Recta"), "M5 5h14v14H5z"],
  ["rounded", tr("Rounded", "Redondeada"), "M9 5h6a4 4 0 0 1 4 4v6a4 4 0 0 1-4 4H9a4 4 0 0 1-4-4V9a4 4 0 0 1 4-4z"],
  ["circle", tr("Circle", "Círculo"), "M12 4a8 8 0 1 0 0 16a8 8 0 1 0 0-16z"],
  ["flower", tr("Flower", "Flor"), "M12 6.2a4.300 4.300 0 1 1 5.800 5.800a4.300 4.300 0 1 1-5.800 5.800a4.300 4.300 0 1 1-5.800-5.800a4.300 4.300 0 1 1 5.800-5.800z"],
  ["hexagon", tr("Hexagon", "Hexágono"), "M12 3.500l7.500 4.250v8.500L12 20.500l-7.500-4.250v-8.500z"],
];
const RATIOS = [[1, "1:1"], [4 / 3, "4:3"], [16 / 9, "16:9"], [3 / 4, "3:4"]];

function cropFields(n) {
  const c = n.crop, side = Math.max(n.w, n.h);
  const pick = (shape) => change(() => {
    if (!shape) {
      delete n.crop;
      if (natural.has(n.src)) setBox(n, side, natural.get(n.src));
      return;
    }
    if (!c) natural.set(n.src, natural.get(n.src) ?? n.w / n.h);
    const straight = (s) => s === "square" || s === "rounded";
    // El círculo, la flor y el hexágono no se estiran.
    if (!c || !straight(shape)) setBox(n, side, 1);
    n.crop = { ...c, shape };
    if (shape !== "rounded") delete n.crop.radius;
  });
  const set = (k, normal) => (v) => change(() => { if (v === normal) delete n.crop[k]; else n.crop[k] = v; }, "crop." + k);
  const now = RATIOS.find(([r]) => Math.abs(n.w / n.h - r) < 0.03)?.[0];
  return [
    field(tr("Shape", "Forma"), el("div", { class: "fonts shapes", role: "group", "aria-label": tr("Shape", "Forma") },
      ...SHAPES.map(([id, t, d]) => el("button", { "aria-pressed": (c?.shape ?? null) === id ? "true" : "false", onclick: () => pick(id) }, icon([d]), el("span", { text: t }))))),
    c && (c.shape === "square" || c.shape === "rounded") ? segmented(tr("Proportions", "Proporción"), RATIOS, now, (r) => change(() => { setBox(n, side, r); })) : null,
    c?.shape === "rounded" ? slider(tr("Corners", "Esquinas"), c.radius ?? 12, 0, 64, 1, set("radius", 12)) : null,
    c ? slider(tr("Zoom", "Acercar"), Math.round((c.zoom ?? 1) * 100), 100, 400, 5, (v) => set("zoom", 1)(v / 100), " %") : null,
    c ? slider(tr("Left · right", "Izquierda · derecha"), c.x ?? 50, 0, 100, 1, set("x", 50)) : null,
    c ? slider(tr("Up · down", "Arriba · abajo"), c.y ?? 50, 0, 100, 1, set("y", 50)) : null,
  ];
}

const FONTS = [
  [null, "Normal", "Segoe UI Variable Text"], ["bahnschrift", "Bahnschrift", "Bahnschrift"], ["palatino", "Palatino", "Palatino Linotype"],
  ["consolas", "Consolas", "Consolas"], ["ink-free", "Ink Free", "Ink Free"], ["segoe-script", "Segoe Script", "Segoe Script"],
  ["impact", "Impact", "Impact"], ["comic-sans", "Comic Sans", "Comic Sans MS"],
];
function fontField(n) {
  const label = tr("Font", "Fuente");
  return field(label, el("div", { class: "fonts", role: "group", "aria-label": label }, ...FONTS.map(([id, name, family]) => {
    const b = el("button", { text: name, "aria-pressed": id === (n.font ?? null) ? "true" : "false", onclick: () => change(() => { if (id) n.font = id; else delete n.font; }) });
    b.style.fontFamily = `"${family}"`;
    return b;
  })));
}

// Lo que se puede agrandar, con su barra y desde la esquina en el dibujo:
// [mínimo, máximo] de su lado mayor o de su letra.
const FONT = { display: 48, title: 20, body: 14, caption: 14 };
const SIZES = { text: [8, 200], image: [8, 256], button: [24, 96] };
const sizeOf = (n) => (n.type === "image" ? Math.max(n.w, n.h) : n.size ?? (n.type === "text" ? FONT[n.style ?? "body"] : 36));
function setSize(n, v) {
  const [min, max] = SIZES[n.type];
  v = Math.min(max, Math.max(min, Math.round(v)));
  if (n.type === "image") {
    const k = v / Math.max(n.w, n.h);
    Object.assign(n, { w: clampSide(n.w * k), h: clampSide(n.h * k) });
  } else if (n.type === "text" && v === FONT[n.style ?? "body"]) delete n.size;
  else n.size = v;
}
function sizeSlider(n) {
  // Las proporciones salen siempre de la medida del principio: redondear una
  // y otra vez deformaría la imagen.
  const { w, h } = n;
  const f = slider(tr("Size", "Tamaño"), Math.round(sizeOf(n)), ...SIZES[n.type], 1, (v) => change(() => { if (w) Object.assign(n, { w, h }); setSize(n, v); }, "size"));
  f.id = "ed-size";
  return f;
}

const clampSide = (v) => Math.min(256, Math.max(8, Math.round(v)));
const shapeColor = (n) => colorField(n, { normal: "var(--accent)", noAccent: true, title: tr("Harusaka color", "Color de Harusaka") });

function meter(n, f) {
  return [fieldSelect(f?.id, FIELDS.filter((f) => f.pct), (id) => change(() => {
    const now = fieldOf(id);
    n.value = emit(now.pct);
    if (n.label) n.label = emit(now.v);
    if (typeof n.color === "object") delete n.color;
  }), f ? [] : [["", tr("Something else", "Otra cosa")]]),
  ...(f?.g === "wx" ? [settingField("city")] : [])];
}

// Izquierda o centro (toda su línea) y subir o bajar la línea.
function placeOptions(n) {
  if (isFree()) {
    const axis = (key, label, names) => el("div", { class: "segmented", role: "group", "aria-label": label },
      ...["start", "center", "end"].map((v, i) => el("button", { text: names[i], "aria-pressed": n[key] === v ? "true" : "false", onclick: () => change(() => { n[key] = v; }) })));
    return field(tr("Position", "Posición"), el("div", { class: "axes" },
      axis("x", tr("Horizontal position", "Posición horizontal"), [tr("Left", "Izquierda"), tr("Center", "Centro"), tr("Right", "Derecha")]),
      axis("y", tr("Vertical position", "Posición vertical"), [tr("Top", "Arriba"), tr("Middle", "Medio"), tr("Bottom", "Abajo")])));
  }
  const line = lineOf(n), kids = ed.w.ui.children, i = kids.indexOf(line);
  const centered = line.type === "grid" && line.columns === 1 && (line.align ?? "center") === "center";
  const can = centered || !isFull(line);
  const arrow = (by, name, d) => el("button", { class: "btn icon-btn", title: name, "aria-label": name, disabled: i + by < 0 || i + by >= kids.length, onclick: () => moveLine(n, by) }, icon(d));
  return field(tr("Position", "Posición"), el("div", { class: "place" },
    can ? el("div", { class: "segmented", role: "group", "aria-label": tr("Position", "Posición") },
      ...[[false, tr("Left", "Izquierda")], [true, tr("Center", "Centro")]].map(([v, t]) => el("button", { text: t, "aria-pressed": v === centered ? "true" : "false", onclick: () => {
        if (v === centered) return;
        change(() => { if (v) swap(ed.w.ui, line, { type: "grid", columns: 1, children: [line] }); else swap(ed.w.ui, line, ...line.children); });
      } }))) : null,
    arrow(-1, tr("Move up", "Subir"), SVG.up), arrow(1, tr("Move down", "Bajar"), SVG.down)));
}

function widgetOptions() {
  const w = ed.w, out = [];
  out.push(el("h2", { class: "ed-title", text: "Widget" }));
  if (!empty()) out.push(el("div", { class: "note", text: tr("Click a piece to see its options.", "Haz clic en una pieza para ver sus opciones.") }));
  out.push(slider(tr("Width", "Ancho"), Math.round(w.size.w), 80, 800, 10, (v) => change(() => { w.size.w = v; }, "w")));
  if (!isFree()) {
    if (!scrolls()) out.push(toggle(tr("Automatic height", "Alto automático"), ed.auto, (on) => change(() => { ed.auto = on; })));
    // Una nota ya se recorre sola, y no puede ir dentro.
    if (!hasNote()) out.push(toggle(tr("Scroll with the wheel", "Recorrer con la rueda"), scrolls(), (on) => change(() => { if (on) ed.w.ui.scroll = true; else delete ed.w.ui.scroll; })));
    if (scrolls()) out.push(el("div", { class: "note", text: tr("Choose the height: whatever doesn’t fit shows when you turn the mouse wheel over the widget.", "Elige el alto: lo que no quepa se ve al girar la rueda del ratón sobre el widget.") }));
  }
  if (!ed.auto || scrolls()) out.push(slider(tr("Height", "Alto"), Math.round(w.size.h), 40, 800, 10, (v) => change(() => { w.size.h = v; }, "wh")));
  for (const k of Object.keys(w.settings ?? {})) out.push(settingField(k));
  if (w.settings) out.push(el("div", { class: "note", text: tr("Each copy can change this later, in Desktop.", "Cada copia lo puede cambiar después, en Escritorio.") }));
  return out.filter(Boolean);
}

// --- Compartir -------------------------------------------------------------------------------------

async function openShare() {
  ed.sharing = true;
  ed.sel = null;
  renderEditor();
  renderShare();
}

function renderShare(note) {
  const w = ed.w;
  const write = (k, max) => (v) => change(() => { const t = v.trim().slice(0, max); if (t) w[k] = t; else delete w[k]; }, k);
  const pic = el("img", { src: $("ed-img").src, alt: "" });
  pic.style.width = Math.min(300, w.size.w) + "px";
  const option = (d, title, sub, button) => el("div", { class: "share-way" }, icon(d), el("div", {}, el("strong", { text: title }), el("div", { class: "card-sub", text: sub })), button);
  const save = el("button", { class: "btn primary", text: tr("Save file…", "Guardar archivo…"), onclick: async () => {
    save.disabled = true;
    const r = await call("compartir", { widget: w });
    if (ed.w !== w) return;
    if (r.ok && r.file) {
      // El siguiente archivo será una versión más nueva, y quien lo abra podrá
      // actualizar.
      const v = ver(w.version);
      change(() => { w.version = `${v[0]}.${v[1]}.${v[2] + 1}`; }, "version");
    }
    renderShare(r.ok ? r.file && tr("Saved in ", "Guardado en ") + r.file : r.error);
  } });
  $("ed-share").replaceChildren(el("div", { class: "share-card" },
    el("div", { class: "share-art" }, pic),
    el("div", { class: "share-text" },
      el("h2", { text: tr(`Share “${w.name}”`, `Compartir «${w.name}»`) }),
      textInput(tr("Description", "Descripción"), w.description ?? "", write("description", 280), 280),
      el("div", { class: "field" }, ...textInput(tr("Author", "Autor"), w.author ?? "", (v) => {
        store("autor", v.trim());
        write("author", 64)(v);
      }, 64).childNodes, el("div", { class: "field-help muted", text: tr("Your name or a nickname. Whoever installs it will see it.", "Tu nombre o un apodo. Lo verá quien lo instale.") })),
      option(SVG.file, tr("A file", "Un archivo"), tr("Send it to anyone. It installs with a double click.", "Mándalo a quien quieras. Se instala con doble clic."), save),
      note ? el("div", { class: "note", role: "status", text: note }) : null,
      option(SVG.share, tr("The Harusaka catalog", "El catálogo de Harusaka"), tr("For everyone. You need a GitHub account, and a person reviews it.", "Para todo el mundo. Hace falta una cuenta de GitHub, y una persona lo revisa."),
        el("button", { class: "btn", text: tr("See how", "Ver cómo"), onclick: () => send({ cmd: "open", url: CATALOG_HOWTO }) })),
      el("div", {}, el("button", { class: "link", text: tr("Keep editing", "Seguir editando"), onclick: () => { ed.sharing = false; renderEditor(); } })))));
}

// --- Arranque ---------------------------------------------------------------------------------------

window.addEventListener("DOMContentLoaded", () => {
  $("create").addEventListener("click", () => go("crear"));
  $("crear-back").addEventListener("click", () => go("widgets"));
  $("ed-back").addEventListener("click", () => { if (ed.sharing) { ed.sharing = false; renderEditor(); } else leave(false); });
  $("ed-done").addEventListener("click", () => leave(true));
  $("ed-undo").addEventListener("click", undo);
  $("ed-redo").addEventListener("click", redo);
  $("ed-to-share").addEventListener("click", openShare);
  $("ed-code-open").addEventListener("click", () => showCode(cv.on ? null : cv.tab));
  $("ed-allow").addEventListener("click", async (e) => {
    e.target.disabled = true;
    await saveNow(true);
    e.target.disabled = false;
  });
  // Con el dibujo al día: de él salen los sitios.
  for (const b of $("ed-mode").children) b.addEventListener("click", async () => {
    const free = b.dataset.mode === "free", { w } = ed;
    while (ed.drawing) await new Promise((r) => setTimeout(r, 20));
    if (ed.w !== w || free === isFree() || ed.error) return;
    if (free) toFree(); else toLines();
  });
  $("ed-name").addEventListener("input", (e) => {
    const name = e.target.value.trim();
    if (name) change(() => { ed.w.name = name; }, "name");
  });
  $("ed-name").addEventListener("blur", (e) => { if (ed.w) e.target.value = ed.w.name; });
  $("ed-name").addEventListener("keydown", (e) => { if (e.key === "Enter") e.target.blur(); });
  // Un clic fuera de las piezas: las opciones del widget entero.
  $("ed-stage").addEventListener("pointerdown", (e) => { if (!e.target.closest(".hit, #ed-mode, .mejiro-box")) select1(null); });
  $("ed-stage").addEventListener("wheel", (e) => {
    if (!ed.w || !scrolls()) return;
    ed.scroll = Math.max(0, ed.scroll + e.deltaY * 0.6);
    draw();
  }, { passive: true });
  window.addEventListener("resize", () => { if (ed.w && page() === "editor" && !ed.sharing) draw(); });
  document.addEventListener("keydown", (e) => {
    if (!ed.w || page() !== "editor" || !$("modal").hidden) return;
    const typing = e.target.matches("input:not([type=range]):not([type=checkbox]), select, textarea");
    const k = e.key.toLowerCase();
    if (e.ctrlKey && !typing && (k === "z" || k === "y")) {
      e.preventDefault();
      if (k === "y" || e.shiftKey) redo(); else undo();
    } else if (typing || ed.sharing || !ed.sel || e.target.matches("input")) return;
    else if (e.key === "Delete" || e.key === "Backspace") { e.preventDefault(); removeNode(ed.sel); }
    else if (isFree() && e.key.startsWith("Arrow")) {
      e.preventDefault();
      const step = e.shiftKey ? 10 : 1;
      nudge(ed.sel, { ArrowLeft: -step, ArrowRight: step }[e.key] ?? 0, { ArrowUp: -step, ArrowDown: step }[e.key] ?? 0);
    } else if (e.key === "ArrowUp" || e.key === "ArrowDown") { e.preventDefault(); moveLine(ed.sel, e.key === "ArrowUp" ? -1 : 1); }
    else if (e.key === "Escape") select1(null);
  });
});
