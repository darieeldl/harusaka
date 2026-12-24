// Harusaka Studio: la página. El estado llega de Harusaka (hk.state) y las
// órdenes salen con window.ipc.postMessage; Harusaka las valida todas.
"use strict";

// El idioma de la página, el que puso Studio al servirla (ver src/main.rs).
// Si se cambia en Ajustes, la página se vuelve a cargar.
const LANG = document.documentElement.lang === "es" ? "es" : "en";
const tr = (en, es) => (LANG === "es" ? es : en);

// index.html está en inglés; en español, cada texto lleva el suyo en
// «data-es», y los de los atributos, en «data-es-title», etc.
function translatePage() {
  if (LANG !== "es") return;
  for (const e of document.querySelectorAll("[data-es]")) e.textContent = e.dataset.es;
  for (const a of ["title", "placeholder", "aria-label"]) {
    for (const e of document.querySelectorAll(`[data-es-${a}]`)) e.setAttribute(a, e.getAttribute(`data-es-${a}`));
  }
}

const GEO = "https://geocoding-api.open-meteo.com/v1/search";

let state = null;      // último estado de Harusaka
let memory = null;     // su memoria (conjunto de trabajo privado, bytes)
let official = new Set();  // carpetas de los widgets oficiales, comprobados por Studio
let offline = false;
let selected = null;   // { copy, widget } elegido en «Escritorio»
let pending = null;    // copia que se espera tras «Añadir»: { widget, copy, ask }
let ask = null;        // copia a la que se pregunta la ciudad: { copy, widget }

const $ = (id) => document.getElementById(id);
const send = (msg) => window.ipc.postMessage(JSON.stringify(msg));

function el(tag, props = {}, ...children) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(props)) {
    if (k === "class") e.className = v;
    else if (k === "text") e.textContent = v;
    else if (k.startsWith("on")) e.addEventListener(k.slice(2), v);
    else if (v === true) e.setAttribute(k, "");
    else if (v !== false && v != null) e.setAttribute(k, v);
  }
  for (const c of children) if (c != null) e.append(c);
  return e;
}

// La vista previa de un widget editado aquí cambia sin cambiar de dirección:
// crear.js apunta cuándo, para no ver la anterior.
const previewVersion = new Map();
const previewUrl = (w) => "preview/" + encodeURIComponent(w.folder) + (previewVersion.has(w.folder) ? "?" + previewVersion.get(w.folder) : "");
const widgetOf = (folder) => state?.widgets.find((w) => w.folder === folder);
// Solo aparece con su atajo (el buscador). Las notas tienen atajo, pero están
// en el escritorio.
const isQuick = (w) => !!w.hotkey && !w.desktop;
const copiesOf = (folder) => state ? state.copies.filter((c) => c.widget === folder) : [];
const mb = (bytes) => (bytes / 1048576).toLocaleString(LANG, { minimumFractionDigits: 1, maximumFractionDigits: 1 }) + " MB";

// `panel`: "light" o un color sin #, para verlo con ese panel.
function preview(w, cls, panel) {
  const url = previewUrl(w);
  const img = el("img", { src: panel ? url + (url.includes("?") ? "&" : "?") + "panel=" + panel : url, alt: "", class: cls });
  img.addEventListener("error", () => img.replaceWith(el("span", { class: "noart", text: w.name })));
  return img;
}

// Lo que recuerda la propia página, en la carpeta de Studio. `undefined`: no se
// puede leer; `null`: no hay nada guardado.
function stored(key) {
  try { return localStorage.getItem(key); } catch { return undefined; }
}
function store(key, value) {
  try { localStorage.setItem(key, value); } catch { /* no se recuerda */ }
}

// El mejiro con un mensaje, para las pantallas vacías. `pose`: un dibujo de
// assets/mascota (los sirve Studio, ver src/main.rs).
const bird = (pose) => el("img", { class: "bird", src: `mascota/${pose}.svg`, alt: "" });

function birdNote(pose, title, text, ...more) {
  return el("div", { class: "bird-note" }, bird(pose), el("h2", { text: title }), text ? el("p", { text }) : null, ...more);
}

// Una búsqueda o un filtro sin resultados, con la salida a mano.
function noResults(clear) {
  return birdNote("busca", tr("I can’t find any widget like that", "No encuentro ningún widget así"), tr("Try another word or another filter.", "Prueba con otra palabra u otro filtro."),
    el("button", { class: "btn", text: tr("Show all", "Ver todos"), onclick: clear }));
}

// Quita la búsqueda y los filtros, y enseña todos los widgets.
function clearFilters() {
  $("widget-search").value = "";
  filters.clear();
  view = "all";
  render();
}

// --- Etiquetas: clase y sello ------------------------------------------------

// La clase dice cuánto acceso pide un widget. Hoy la decide solo la red, que
// el motor limita a los sitios declarados: no la escribe el autor.
const KINDS = {
  basic: { name: tr("Basic", "Básico"), title: tr("It only uses what Harusaka gives it. It doesn’t connect to the internet.", "Solo usa lo que le da Harusaka. No se conecta a internet.") },
  net: { name: tr("Connected", "Conectado"), title: tr("It connects to the internet, only to the sites it declares.", "Se conecta a internet, solo a los sitios que declara.") },
};
const kindOf = (w) => (w.network.length ? "net" : "basic");

const ICONS = {
  basic: ["M12 3l8 3v6c0 5-3.5 8-8 9-4.5-1-8-4-8-9V6z", "M9 12l2 2 4-4"],
  net: ["M12 3a9 9 0 1 0 0 18a9 9 0 1 0 0-18z", "M3 12h18", "M12 3c3.5 3 3.5 15 0 18", "M12 3c-3.5 3-3.5 15 0 18"],
};

function icon(paths) {
  const NS = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(NS, "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  for (const d of paths) {
    const p = document.createElementNS(NS, "path");
    p.setAttribute("d", d);
    svg.append(p);
  }
  return svg;
}

// «[escudo] Básico  sin internet» o «[globo] Conectado  api.ejemplo.com».
function kindLine(w) {
  const k = kindOf(w);
  const detail = w.network.join(", ") || tr("no internet", "sin internet");
  // A todo el ancho de la tarjeta: los sitios se leen enteros, sin recortar.
  return el("div", { class: "tagline kind" },
    el("span", { class: "tag-pill " + k, title: KINDS[k].title }, icon(ICONS[k]), KINDS[k].name),
    el("span", { class: "tag-text", text: detail }));
}

// El autor y la licencia; en los de Harusaka, el sello en vez del autor.
function authorLine(w, isOfficial) {
  if (isOfficial) {
    return el("div", { class: "tagline" },
      el("span", { class: "tag-pill official", title: tr("Made by Harusaka", "Hecho por Harusaka") },
        el("img", { src: "harusaka.svg", alt: "" }), tr("Official", "Oficial")),
      w.license ? el("span", { class: "tag-text", text: w.license }) : null);
  }
  return w.author ? el("div", { class: "card-sub", text: tr(`By ${w.author}`, `De ${w.author}`) + (w.license ? ` · ${w.license}` : "") }) : null;
}

// --- Lo que llama Studio (Rust) ---------------------------------------------

window.hk = {
  state(s, mem, off) {
    // Cambió el idioma: Studio sirve la página en el nuevo.
    if (s.lang && s.lang !== LANG) {
      location.reload();
      return;
    }
    noteUpdated(state, s);
    state = s;
    official = new Set(off);
    memory = mem;
    offline = false;
    if (state.color) applyColor(state.color);
    if (pending) {
      const c = state.copies.find((c) => c.widget === pending.widget && (pending.copy == null || c.copy === pending.copy));
      if (c) {
        selected = { copy: c.copy, widget: c.widget };
        if (pending.ask) ask = { ...selected };
        pending = null;
      }
    }
    render();
  },
  offline() {
    offline = true;
    state = null;
    render();
  },
  error(msg) {
    $("status").textContent = msg;
  },
  // Desde el menú de un widget: enseñar esa copia en «Escritorio».
  focus(f) {
    // Una página (p. ej. «Actualizar widgets…» de la bandeja).
    if (f.page) {
      go(f.page);
      return;
    }
    selected = { copy: f.copy, widget: f.widget };
    ask = null;
    go("escritorio");
  },
  // Las zonas horarias de Windows, para el buscador de zonas.
  zones(list) {
    zones = list;
    const a = document.activeElement;
    if (a?.classList.contains("city")) a.dispatchEvent(new Event("zones"));
    else if (page() === "escritorio") renderPanel();
  },
};

let zones = null;  // [{ id, display }] de Windows, al pedirlas la primera vez

// --- Páginas ----------------------------------------------------------------

const PAGES = ["escritorio", "widgets", "ajustes", "crear", "editor"];
// Los nombres de antes. «instalados» es lo que pide Harusaka desde el aviso
// de versiones nuevas de la bandeja.
const OLD_PAGES = { mis: "escritorio", explorar: "widgets", instalados: "widgets", galeria: "widgets" };

function page() {
  const p = location.hash.slice(1);
  return PAGES.includes(p) ? p : "escritorio";
}

// Va a una página, también por su nombre de antes. En «Widgets», `v` es la
// vista (ver VIEWS).
function go(p, v) {
  if (p === "instalados") v = withUpdates().length ? "new" : "mine";
  if (v) view = v;
  const hash = "#" + (OLD_PAGES[p] ?? p);
  if (location.hash !== hash) location.hash = hash;
  else render();
}

function render() {
  const current = page();
  // Las dos páginas de crear.js cuelgan de «Widgets».
  const nav = current === "crear" || current === "editor" ? "widgets" : current;
  for (const a of document.querySelectorAll(".nav-item")) {
    if (a.dataset.page === nav && !offline) a.setAttribute("aria-current", "page");
    else a.removeAttribute("aria-current");
  }
  $("page-offline").hidden = !offline;
  for (const p of PAGES) $("page-" + p).hidden = offline || !state || p !== current;
  renderStatus();
  if (offline || !state) return renderMejiro();
  const actions = state.widgets.filter(isQuick).length;
  $("nav-count").textContent = String(state.copies.length + actions);
  const updates = withUpdates().length;
  $("nav-updates").hidden = updates === 0;
  $("nav-updates").textContent = String(updates);
  $("nav-updates").title = updates === 1 ? tr("A widget has a new version", "Un widget tiene versión nueva") : tr(`${updates} widgets have a new version`, `${updates} widgets tienen versión nueva`);
  if (current === "widgets") renderWidgets();
  if (current === "escritorio") renderDesktop();
  if (current === "ajustes") renderSettings();
  if (current === "crear") renderStart();
  if (current === "editor" && !ed.w) go("crear");
  renderMejiro();
}

function renderStatus() {
  const s = $("status");
  s.replaceChildren();
  if (offline) {
    s.append(tr("Harusaka isn’t running.", "Harusaka no está en marcha."));
    return;
  }
  if (!state) {
    s.append(tr("Connecting to Harusaka…", "Conectando con Harusaka…"));
    return;
  }
  s.append(tr("Harusaka running", "Harusaka en marcha"));
  if (memory != null) s.append(" · ", el("strong", { text: mb(memory) }));
  s.append(el("br"), tr("Studio uses nothing when closed.", "Studio no gasta nada cerrado."));
}

// --- Widgets --------------------------------------------------------------------

// El catálogo de la comunidad. Lo descarga Studio (Rust) la primera vez que se
// ven todos los widgets; las vistas previas llegan por «explore/<id>.png».
const CATALOG_REPO = "https://github.com/darieeldl/harusaka-widgets";
// Cómo proponer un widget, en el idioma de la página.
const CATALOG_HOWTO = CATALOG_REPO + tr("#propose-a-widget", "/blob/main/README.es.md#proponer-un-widget");
let catalog = null;         // { widgets }
let catalogError = null;    // texto, si no se pudo cargar
let catalogLoading = false;
// Qué se ve: todos, los instalados o los que tienen versión nueva.
const VIEWS = [["all", tr("All", "Todos")], ["mine", tr("Installed", "Instalados")], ["new", tr("Updates", "Con versión nueva")]];
let view = "all";
const filters = new Set();  // «Más votados», «Oficiales» y «Sin internet», a la vez
const getting = new Set();  // id que se están descargando o instalando
const getErrors = {};       // id → error de la última instalación

function loadCatalog() {
  if (catalogLoading) return;
  catalogLoading = true;
  catalogError = null;
  send({ cmd: "catalog" });
}

Object.assign(window.hk, {
  catalog(c) {
    // Cada widget, con su nombre y su descripción en el idioma de la página.
    catalog = { widgets: c.widgets.map((w) => ({ ...w, ...w.translations?.[LANG] })) };
    catalogLoading = false;
    if (page() === "widgets") render();
  },
  catalogError(msg) {
    catalogError = msg;
    catalogLoading = false;
    if (page() === "widgets") render();
  },
  // Terminó una instalación (instalada, cancelada en la confirmación o con
  // un error). Si se instaló, Harusaka recarga y llega un estado nuevo.
  got(id, error) {
    getting.delete(id);
    if (error) getErrors[id] = error;
    else delete getErrors[id];
    render();
  },
});

// «1.2.10» → [1, 2, 10]; compara como el catálogo (x.y.z).
const ver = (v) => String(v ?? "").split(".").map((n) => parseInt(n, 10) || 0);
function newer(a, b) {
  const x = ver(a), y = ver(b);
  for (let i = 0; i < 3; i++) if ((x[i] ?? 0) !== (y[i] ?? 0)) return (x[i] ?? 0) > (y[i] ?? 0);
  return false;
}

// En el catálogo, «dev.harusaka.» solo lo pueden usar los oficiales.
const officialId = (id) => id.startsWith("dev.harusaka.");
const installedOf = (id) => state?.widgets.find((w) => w.id === id);

// Una lista con los del catálogo y los instalados, sin repetir: `cat` es su
// entrada del catálogo y `have`, el instalado (una de las dos puede faltar).
// Primero los que tienen versión nueva; luego, el orden del catálogo, y al
// final los instalados que no están en él.
function allWidgets() {
  const list = (catalog?.widgets ?? []).map((cat) => ({ cat, have: installedOf(cat.id) }));
  const known = new Set(list.map((x) => x.have?.folder));
  for (const have of state.widgets) if (!known.has(have.folder)) list.push({ cat: null, have });
  // La portada de cada tarjeta es siempre la misma, aunque se filtre.
  list.forEach((x, i) => {
    x.art = i % 4;
    x.newer = x.have?.newer || (x.have && x.cat && newer(x.cat.version, x.have.version) ? x.cat.version : null);
  });
  return list.sort((a, b) => !!b.newer - !!a.newer);
}

function renderViews(list) {
  const counts = { all: 0, mine: state.widgets.length, new: list.filter((x) => x.newer).length };
  $("views").replaceChildren(...VIEWS.filter(([id]) => id !== "new" || counts.new || view === "new").map(([id, name]) => {
    const b = el("button", { id: "view-" + id, "aria-pressed": id === view ? "true" : "false", onclick: () => { view = id; allUpdated = false; render(); $("view-" + id)?.focus(); } }, name);
    if (counts[id]) b.append(" ", el("span", { class: "n", text: String(counts[id]) }));
    return b;
  }));
  for (const b of document.querySelectorAll("#filters .chip")) {
    b.setAttribute("aria-pressed", filters.has(b.dataset.filter) ? "true" : "false");
  }
}

// El estado del catálogo, sin tapar los widgets instalados.
function renderCatalogNote() {
  const box = $("catalog-note");
  box.replaceChildren();
  box.hidden = view !== "all" || !!catalog;
  if (box.hidden) return;
  if (!catalogError) {
    box.append(tr("Loading the catalog…", "Cargando el catálogo…"));
    return;
  }
  box.append(
    el("span", { text: tr(`The catalog couldn’t be loaded: ${catalogError}. Only installed widgets are shown.`, `No se pudo cargar el catálogo: ${catalogError}. Aquí solo están los instalados.`) }),
    el("button", { class: "btn small", text: tr("Try again", "Reintentar"), onclick: () => { loadCatalog(); render(); } }));
}

function renderWidgets() {
  if (view === "all" && !catalog && !catalogError) loadCatalog();
  const list = allWidgets();
  renderViews(list);
  renderUpdates();
  renderCatalogNote();
  $("publish").hidden = view !== "all" || !catalog;

  const q = fold($("widget-search").value.trim());
  const shown = list.filter(({ cat, have, newer }) => {
    const w = have ?? cat;
    if (view === "mine" && !have) return false;
    if (view === "new" && !newer) return false;
    if (filters.has("official") && !isOfficial(cat, have)) return false;
    if (filters.has("basic") && kindOf(w) !== "basic") return false;
    return !q || [w.name, w.description, w.author].some((t) => t && fold(t).includes(q));
  });
  if (filters.has("top")) shown.sort((a, b) => (b.cat?.votes ?? 0) - (a.cat?.votes ?? 0));
  $("widgets").replaceChildren(...shown.map(widgetCard));

  const empty = $("widgets-empty");
  empty.replaceChildren();
  empty.hidden = shown.length > 0;
  if (shown.length) return;
  const filtered = q || filters.size;
  if (view === "new" && !filtered) {
    if (!allUpdated) empty.append(birdNote("celebra", tr("All up to date", "Todo al día"), tr("Your widgets already have the latest version.", "Tus widgets ya tienen la última versión.")));
  } else if (view === "mine" && !state.widgets.length) empty.append(noWidgets());
  else if (view === "all" && !catalog && !filtered) {
    // Sin nada instalado y sin catálogo: el aviso de arriba ya dice por qué.
    if (catalogError) empty.append(bird("duerme"));
  } else empty.append(noResults(clearFilters));
}

// El sello. De uno instalado lo comprueba Studio; de uno del catálogo basta
// su `id`, que está reservado.
const isOfficial = (cat, have) => (have ? official.has(have.folder) : officialId(cat.id));

function widgetArt(cat, have) {
  if (have) return preview(have);
  if (!cat.preview) return el("span", { class: "noart", text: cat.name });
  const img = el("img", { src: "explore/" + encodeURIComponent(cat.id) + ".png", alt: "", loading: "lazy" });
  img.addEventListener("error", () => img.replaceWith(el("span", { class: "noart", text: cat.name })));
  return img;
}

// Dónde está: en el escritorio, con su atajo o sin instalar.
function whereText(have) {
  if (!have) return tr("Not installed", "Sin instalar");
  if (isQuick(have)) return tr("Shortcut: ", "Atajo: ") + have.hotkey;
  const n = copiesOf(have.folder).length;
  return n === 0 ? tr("Not on this desktop", "No está en este escritorio") : n === 1 ? tr("On the desktop", "En el escritorio") : tr(`${n} on the desktop`, `${n} en el escritorio`);
}

function widgetCard({ cat, have, newer, art }) {
  const w = have ?? cat;
  const busy = getting.has(w.id);
  const buttons = [];
  if (!have) {
    buttons.push(el("button", {
      class: "btn small primary", text: busy ? tr("Installing…", "Instalando…") : tr("Install", "Instalar"), disabled: busy, title: tr(`Version ${cat.version}`, `Versión ${cat.version}`),
      onclick: () => {
        getting.add(cat.id);
        delete getErrors[cat.id];
        send({ cmd: "get", id: cat.id });
        render();
      },
    }));
  } else {
    if (!isQuick(have)) {
      buttons.push(el("button", {
        class: "btn small", text: tr("Add", "Añadir"), title: tr("Add another copy to the desktop", "Añadir otra copia al escritorio"), onclick: () => addCopy(have.folder, null),
      }));
    }
    if (newer) {
      buttons.push(el("button", {
        class: "btn small primary", text: busy ? tr("Updating…", "Actualizando…") : tr("Update", "Actualizar"), disabled: busy, title: tr(`From ${have.version} to ${newer}`, `De la ${have.version} a la ${newer}`),
        onclick: () => { updateWidget(have); render(); },
      }));
    }
  }

  const link = (text, title, onclick) => el("button", { class: "link", text, title, onclick });
  const open = (url) => () => send({ cmd: "open", url });
  const links = [];
  const homepage = have?.homepage || cat?.homepage;
  if (homepage) links.push(link(tr("Widget page", "Página del widget"), homepage, open(homepage)));
  if (cat?.source) links.push(link(tr("Code", "Código"), cat.source, open(cat.source)));
  // Comentarios y votos: un hilo de GitHub Discussions, en el navegador.
  if (cat?.discussion) links.push(link(tr("Reviews", "Opiniones"), tr("Comments and votes on GitHub", "Comentarios y valoraciones en GitHub"), open(cat.discussion)));
  if (have && !isQuick(have)) links.push(editLink(have));
  if (have?.removable) links.push(link(tr("Remove…", "Quitar…"), null, () => confirmUninstall(have)));

  const votes = cat?.votes ?? 0;
  return el("article", { class: "card" + (newer ? " has-update" : "") },
    el("div", { class: "card-art alt" + art },
      newer ? el("span", { class: "new-badge", text: tr("New version", "Versión nueva") }) : null,
      widgetArt(cat, have)),
    el("div", { class: "card-body" },
      el("div", { class: "card-title" },
        el("h3", { text: w.name, title: w.name }),
        // Los votos (⬆) de su hilo en GitHub; sin votos, nada (ni «0»).
        votes > 0 ? el("span", { class: "votes", text: String(votes), title: tr(`${votes} ${votes === 1 ? "vote" : "votes"} on GitHub`, `${votes} ${votes === 1 ? "voto" : "votos"} en GitHub`) }) : null),
      w.description ? el("p", { class: "card-desc", text: w.description, title: w.description }) : null,
      authorLine(w, isOfficial(cat, have)),
      kindLine(w)),
    getErrors[w.id] ? el("div", { class: "card-error", text: tr(`Couldn’t ${have ? "update" : "install"}: ${getErrors[w.id]}`, `No se pudo ${have ? "actualizar" : "instalar"}: ${getErrors[w.id]}`) }) : null,
    el("div", { class: "card-actions" },
      el("span", { class: "card-where", text: whereText(have) }),
      ...buttons),
    links.length ? el("div", { class: "card-foot" }, ...links) : null);
}

// Widgets instalados con una versión más nueva en el catálogo (lo sabe
// Harusaka, que lo comprueba una vez al día: ver src/update.rs).
function withUpdates() {
  return state ? state.widgets.filter((w) => w.newer) : [];
}

// Widgets que se están actualizando desde esta página, y si ya han acabado
// todos: entonces el mejiro lo celebra, hasta cambiar de página.
const updating = new Set();
let allUpdated = false;

// Compara el estado nuevo con el anterior: una actualización cancelada o con
// un error deja la versión como estaba.
function noteUpdated(before, now) {
  for (const id of updating) {
    const old = before?.widgets.find((w) => w.id === id);
    const w = now.widgets.find((w) => w.id === id);
    if (!w) updating.delete(id);
    else if (old && w.version !== old.version && !w.newer) {
      updating.delete(id);
      allUpdated = !now.widgets.some((w) => w.newer);
    }
  }
}

// Actualizar desde el catálogo: lo descarga Studio y lo instala Harusaka,
// sin preguntar si no pide sitios de internet nuevos.
function updateWidget(w) {
  if (getting.has(w.id)) return;
  updating.add(w.id);
  getting.add(w.id);
  delete getErrors[w.id];
  send({ cmd: "get", id: w.id });
}

// Al acabar de actualizar, el mejiro lo celebra. Con versiones nuevas y en su
// vista, qué pasa con las copias y el botón para actualizarlas todas.
function renderUpdates() {
  const box = $("updates");
  const list = allWidgets().filter((x) => x.newer).map((x) => x.have);
  const done = !list.length && allUpdated;
  box.hidden = !done && (!list.length || view !== "new");
  box.classList.toggle("done", done);
  box.replaceChildren();
  if (box.hidden) return;
  if (done) {
    box.append(bird("celebra"), el("div", {},
      el("h2", { text: tr("All up to date", "Todo al día") }),
      el("p", { text: tr("Your widgets already have the latest version.", "Tus widgets ya tienen la última versión.") })));
    return;
  }
  const busy = list.every((w) => getting.has(w.id));
  box.append(el("div", { class: "updates-head" },
    el("p", { text: tr("Your copies on the desktop and their settings stay as they are. If a new version wants to connect to another website, Harusaka will ask you first.", "Tus copias en el escritorio y sus ajustes se quedan como están. Si una versión nueva quiere conectarse a otro sitio de internet, Harusaka te preguntará antes.") }),
    list.length > 1 ? el("button", {
      class: "btn primary",
      text: busy ? tr("Updating…", "Actualizando…") : tr("Update all", "Actualizar todos"),
      disabled: busy,
      onclick: () => { list.forEach(updateWidget); render(); },
    }) : null));
}

// Uno hecho aquí se sigue editando; de los demás se hace una versión propia.
function editLink(w) {
  if (isQuick(w)) return null;
  const own = isOwn(w);
  return el("button", {
    class: "link", text: own ? tr("Edit", "Editar") : tr("Make my version", "Hacer mi versión"),
    title: own ? null : tr("A new widget that starts from this one. The original doesn’t change.", "Un widget nuevo que parte de este. El original no cambia."),
    onclick: () => openEditor("widget:" + w.folder, { own }),
  });
}

function addCopy(folder, anchor) {
  const w = widgetOf(folder);
  const copies = copiesOf(folder);
  if (!copies.length) {
    // Instalado, pero no en este escritorio: su primera copia va al final.
    pending = { widget: folder, copy: state.copies.length, ask: w.settings.some((s) => s.type === "place") };
    send({ cmd: "add", widget: folder });
    return go("escritorio");
  }
  // La copia nueva queda justo detrás de la de referencia (o de la última).
  const after = anchor ?? (copies.length ? copies[copies.length - 1].copy : null);
  if (after == null) return;
  const hasPlace = w.settings.some((s) => s.type === "place");
  pending = { widget: folder, copy: after + 1, ask: hasPlace };
  send({ cmd: "add", widget: folder, copy: after });
  go("escritorio");
}

function confirmUninstall(w) {
  const copies = w.copies > 1 ? tr(` Its ${w.copies} copies will disappear from the desktop.`, ` Desaparecerán sus ${w.copies} copias del escritorio.`) : "";
  confirmDialog(
    tr(`Remove “${w.name}”?`, `¿Quitar «${w.name}»?`),
    tr(`Its folder will be deleted.${copies}\nYou can install it again ${official.has(w.folder) ? "from Widgets" : "from Widgets, if it’s in the catalog, or from its .hwidget file"}.`, `Se borrará su carpeta.${copies}\nPuedes volver a instalarlo ${official.has(w.folder) ? "desde Widgets" : "desde Widgets, si está en el catálogo, o desde su archivo .hwidget"}.`) +
      (w.note ? tr("\nWhat you’ve written in your notes is kept: it comes back if you install it again.", "\nLo que has escrito en tus notas se guarda: vuelve si lo instalas otra vez.") : ""),
    tr("Remove widget", "Quitar widget"),
    () => {
      if (selected?.widget === w.folder) selected = null;
      send({ cmd: "uninstall", widget: w.folder });
    });
}

// --- Escritorio -----------------------------------------------------------

// Sin ningún widget instalado.
const noWidgets = () => birdNote("rama", tr("You don’t have any widgets yet", "Todavía no tienes widgets"), tr("Choose your first one: it installs with one click.", "Elige el primero: se instala con un clic."),
  el("button", { class: "btn primary", text: tr("See widgets", "Ver widgets"), onclick: () => go("widgets", "all") }));

// La bienvenida sale una vez, hasta pulsar «Entendido». Lo recuerda la propia
// página (en la carpeta de Studio); si no puede, no la enseña.
function greeted() {
  return stored("saludo") !== null;
}

function renderDesktop() {
  const none = !state.widgets.length;
  $("hello").hidden = none || greeted();
  $("mis-body").hidden = none;
  $("mis-empty").hidden = !none;
  renderDesks(none);
  if (none) {
    $("mis-empty").replaceChildren(noWidgets());
    return;
  }
  $("lock").checked = state.locked;
  $("desk-hint").textContent = state.locked
    ? tr("Positions are locked: unlock them to move the widgets.", "Las posiciones están bloqueadas: desbloquéalas para mover los widgets.")
    : tr("Click a widget to adjust it. Drag it to move it.", "Haz clic en un widget para ajustarlo. Arrástralo para moverlo.");
  const valid = selected && (selected.action
    ? widgetOf(selected.action)?.hotkey
    : state.copies.some((c) => c.copy === selected.copy && c.widget === selected.widget));
  if (!valid) {
    const first = state.copies[0];
    selected = first ? { copy: first.copy, widget: first.widget } : null;
  }
  renderDesk();
  renderChips();
  // Sin rehacer el panel mientras se escribe en él o se arrastra el fondo.
  const a = document.activeElement;
  const typing = $("panel").contains(a) && a.tagName === "INPUT" && a.type !== "range" && a.type !== "checkbox";
  if (!typing && !sliding) {
    const focused = $("panel").contains(a) ? a.id : null;
    renderPanel();
    if (focused) $(focused)?.focus();
  }
}

function renderDesk() {
  // Un aviso de Harusaka no rehace la miniatura que se está arrastrando.
  if (document.querySelector(".mini.dragging")) return;
  const desk = $("desk");
  const { screen, work } = state;
  desk.style.aspectRatio = `${screen.w} / ${screen.h}`;
  const bar = $("taskbar");
  bar.style.height = Math.max(0, (screen.h - work.h) / screen.h * 100) + "%";
  desk.replaceChildren(bar);
  showWallpaper(desk);
  for (const c of state.copies) {
    const w = widgetOf(c.widget);
    if (!w) continue;
    const cx = c.x + c.w / 2, cy = c.y + c.h / 2;
    if (cx < screen.x || cy < screen.y || cx > screen.x + screen.w || cy > screen.y + screen.h) continue;
    const isSel = selected && selected.copy === c.copy && selected.widget === c.widget;
    const mini = el("div", {
      class: "mini" + (c.tone === "claro" ? " light" : "") + (isSel ? " selected" : ""),
      role: "button",
      tabindex: "0",
      "aria-label": w.name,
      "aria-pressed": isSel ? "true" : "false",
    }, preview(w, null, c.fade ? [c.panel.slice(1), c.fade.hasta.slice(1), c.fade.hacia].join("-") : c.panel ? c.panel.slice(1) : c.tone === "claro" ? "light" : null));
    // Asoma por los bordes, si el dibujo no llena la miniatura del todo.
    if (c.fade) mini.style.background = cssFade(WAYS.find(([id]) => id === c.fade.hacia)[1], ...c.ends);
    else if (c.panel) mini.style.backgroundColor = c.panel;
    mini.style.left = (c.x - screen.x) / screen.w * 100 + "%";
    mini.style.top = (c.y - screen.y) / screen.h * 100 + "%";
    mini.style.width = c.w / screen.w * 100 + "%";
    mini.style.height = c.h / screen.h * 100 + "%";
    mini.addEventListener("keydown", (e) => {
      if (e.key === "Enter" || e.key === " ") { e.preventDefault(); select(c); }
    });
    dragMini(mini, c);
    desk.append(mini);
  }
}

function select(c) {
  selected = { copy: c.copy, widget: c.widget };
  ask = null;
  renderDesk();
  renderChips();
  renderPanel();
}

// Arrastrar una copia en la miniatura la mueve en el escritorio al soltarla.
function dragMini(mini, c) {
  mini.addEventListener("pointerdown", (e) => {
    if (e.button !== 0) return;
    const desk = $("desk").getBoundingClientRect();
    const start = { x: e.clientX, y: e.clientY, left: mini.offsetLeft, top: mini.offsetTop };
    let moved = false;
    mini.setPointerCapture(e.pointerId);
    const move = (ev) => {
      if (state.locked) return;
      const dx = ev.clientX - start.x, dy = ev.clientY - start.y;
      if (!moved && Math.hypot(dx, dy) < 4) return;
      moved = true;
      mini.classList.add("dragging");
      const left = Math.min(Math.max(start.left + dx, 0), desk.width - mini.offsetWidth);
      const top = Math.min(Math.max(start.top + dy, 0), desk.height - mini.offsetHeight);
      mini.style.left = left + "px";
      mini.style.top = top + "px";
    };
    const up = () => {
      mini.removeEventListener("pointermove", move);
      mini.removeEventListener("pointerup", up);
      mini.removeEventListener("pointercancel", up);
      mini.classList.remove("dragging");
      if (!moved) return select(c);
      const { screen } = state;
      const x = Math.round(screen.x + mini.offsetLeft / desk.width * screen.w);
      const y = Math.round(screen.y + mini.offsetTop / desk.height * screen.h);
      selected = { copy: c.copy, widget: c.widget };
      send({ cmd: "move", copy: c.copy, widget: c.widget, x, y });
    };
    mini.addEventListener("pointermove", move);
    mini.addEventListener("pointerup", up);
    mini.addEventListener("pointercancel", up);
  });
}

function renderChips() {
  const chips = $("desk-chips");
  chips.replaceChildren();
  for (const w of state.widgets) {
    if (isQuick(w)) {
      // Los de acción no están en el escritorio: el chip abre su panel.
      chips.append(el("button", {
        class: "chip tag" + (selected?.action === w.folder ? " on" : ""),
        text: `${w.name} (${w.hotkey})`,
        onclick: () => selectAction(w.folder),
      }));
      continue;
    }
    const copies = copiesOf(w.folder);
    if (!copies.length) continue;
    const on = selected?.widget === w.folder;
    chips.append(el("button", {
      class: "chip tag" + (on ? " on" : ""),
      text: copies.length > 1 ? `${w.name} × ${copies.length}` : w.name,
      onclick: () => select(copies[0]),
    }));
  }
}

function selectAction(folder) {
  selected = { action: folder };
  ask = null;
  renderDesk();
  renderChips();
  renderPanel();
}

// Panel de un widget de acción (buscador): su atajo.
function actionPanel(panel, w) {
  panel.append(el("div", {},
    el("div", { class: "panel-sub", text: tr("Quick access", "Acceso rápido") }),
    el("h2", { text: w.name })));
  const f = hotkeyField(w);
  panel.append(el("div", { class: "field" },
    el("div", { class: "field-label", text: tr("Keyboard shortcut", "Atajo de teclado") }),
    f.buttons,
    f.help));
  panel.append(el("div", { class: "note", text: GAME_NOTE }));
  if (w.removable) {
    panel.append(el("div", {}, el("button", { class: "link", text: tr("Remove widget…", "Quitar widget…"), onclick: () => confirmUninstall(w) })));
  }
}

function renderPanel() {
  const panel = $("panel");
  panel.replaceChildren();
  if (selected?.action) {
    const w = widgetOf(selected.action);
    if (w) return actionPanel(panel, w);
  }
  const c = selected && state.copies.find((x) => x.copy === selected.copy && x.widget === selected.widget);
  const w = c && widgetOf(c.widget);
  if (!w) {
    panel.append(el("div", { class: "note", text: tr("There are no widgets on the desktop. Add one from Widgets.", "No hay widgets en el escritorio. Añade uno desde Widgets.") }));
    return;
  }
  const copies = copiesOf(w.folder);
  const n = copies.indexOf(c) + 1;
  panel.append(el("div", {},
    el("div", { class: "panel-sub", text: copies.length > 1 ? tr(`Copy ${n} of ${copies.length}`, `Copia ${n} de ${copies.length}`) : tr("On the desktop", "En el escritorio") }),
    el("h2", { text: w.name })));

  for (const s of w.settings) {
    const value = c.values[s.name];
    if (s.type === "place") panel.append(placeField(c, s, value));
    else if (s.type === "choice") panel.append(choiceField(c, s, value));
    else if (s.type === "zone") panel.append(zoneField(c, s, value));
  }

  if (w.hotkey) {
    const f = hotkeyField(w);
    panel.append(el("div", { class: "field" },
      el("div", { class: "field-label", text: tr("Keyboard shortcut", "Atajo de teclado") }), f.buttons, f.help));
  }

  panel.append(opacityField(c));

  let note = w.note
    ? tr("What you write is saved only on this computer, in a text file. It doesn’t connect to the internet.", "Lo que escribes se guarda solo en este equipo, en un archivo de texto. No se conecta a internet.")
    : tr("It doesn’t connect to the internet.", "No se conecta a internet.");
  if (w.network.length) {
    note = tr("It only connects to ", "Se conecta solo a ") + w.network.join(", ");
    if (w.every_min) note += tr(`, every ${w.every_min} minutes`, `, cada ${w.every_min} minutos`);
    note += ".";
  }
  panel.append(el("div", { class: "note", text: note }));

  panel.append(el("div", { class: "actions" },
    el("button", { class: "btn", text: tr("Add another copy", "Añadir otra copia"), onclick: () => addCopy(w.folder, c.copy) }),
    el("button", {
      class: "btn danger",
      text: copies.length < 2 ? tr("Take off this desktop", "Quitar de aquí") : tr("Remove this copy", "Quitar esta copia"),
      title: copies.length < 2 ? tr("It stays installed: add it again from Widgets", "Sigue instalado: puedes volver a añadirlo desde Widgets") : null,
      onclick: () => send({ cmd: "remove", copy: c.copy, widget: c.widget }),
    })));
  panel.append(el("div", { class: "links" }, editLink(w),
    w.removable ? el("button", { class: "link", text: tr("Remove widget…", "Quitar widget…"), onclick: () => confirmUninstall(w) }) : null));
  if (ask && ask.copy === c.copy && ask.widget === c.widget) {
    panel.querySelector(".city")?.focus();
  }
}

// Cuánto se ve el panel de la copia (0–100). Mientras se arrastra, Harusaka
// repinta el widget a la vez (como mucho una orden cada OPACITY_MS).
const OPACITY_MS = 80;
let sliding = false;
// El ratón se puede soltar fuera de la barra: entonces tampoco se arrastra.
window.addEventListener("pointerup", () => { sliding = false; }, true);
let opacityTimer = null;
let opacityLast = 0;

// Gama del color liso del panel. El texto claro u oscuro lo decide Harusaka.
const PANELS = [
  ["#1B1D22", tr("Charcoal", "Carbón")], ["#1F2A44", tr("Night", "Noche")], ["#3B2340", tr("Plum", "Ciruela")], ["#4A1F2E", tr("Wine", "Vino")],
  ["#1F3A32", tr("Forest", "Bosque")], ["#F3EBDD", tr("Cream", "Crema")], ["#F6D3DF", tr("Cherry", "Cerezo")], ["#CFE3F5", tr("Sky", "Cielo")],
];
// El último color liso de cada copia, para volver a él desde el cristal.
const lastPanel = new Map();

// Degradados ya combinados: de qué color a cuál. En todos se lee el texto.
const FADES = [
  ["#1F2A44", "#4A2B57", tr("Dusk", "Anochecer")], ["#14284B", "#1F6A85", tr("Ocean", "Océano")], ["#123038", "#2B6857", "Aurora"],
  ["#2A1B3D", "#6B2A5F", tr("Grape", "Uva")], ["#3A1420", "#8A3B2A", tr("Ember", "Brasa")], ["#17191E", "#3D4350", tr("Graphite", "Grafito")],
  ["#FBE9EF", "#F0A9C2", "Sakura"], ["#FCE7CB", "#F3B0B8", tr("Dawn", "Amanecer")], ["#FFE6D6", "#F7AF92", tr("Peach", "Melocotón")],
  ["#F1E9FC", "#C8B1EC", tr("Lavender", "Lavanda")], ["#E2EEFB", "#A9C4F0", tr("Breeze", "Brisa")], ["#E9F5E6", "#A3D9C6", tr("Mint", "Menta")],
];
// Hacia dónde va, por su nombre en Harusaka, con el degradado de CSS que lo
// enseña y su flecha.
const WAYS = [
  ["abajo", "to bottom", "↓", tr("From top to bottom", "De arriba abajo")], ["arriba", "to top", "↑", tr("From bottom to top", "De abajo arriba")],
  ["derecha", "to right", "→", tr("From left to right", "De izquierda a derecha")], ["izquierda", "to left", "←", tr("From right to left", "De derecha a izquierda")],
  ["afuera", "out", "", tr("From the inside out", "De dentro afuera")],
  ["abajo-derecha", "to bottom right", "↘", tr("Diagonal, down to the right", "En diagonal, abajo a la derecha")], ["abajo-izquierda", "to bottom left", "↙", tr("Diagonal, down to the left", "En diagonal, abajo a la izquierda")],
  ["arriba-derecha", "to top right", "↗", tr("Diagonal, up to the right", "En diagonal, arriba a la derecha")], ["arriba-izquierda", "to top left", "↖", tr("Diagonal, up to the left", "En diagonal, arriba a la izquierda")],
  ["adentro", "in", "", tr("From the outside in", "De fuera adentro")],
];
const cssFade = (way, a, b) => way === "out" ? `radial-gradient(${a}, ${b})` : way === "in" ? `radial-gradient(${b}, ${a})` : `linear-gradient(${way}, ${a}, ${b})`;
// El último degradado de cada copia, para volver a él.
const lastFade = new Map();

const fadeCommand = (c, from, to, way) => ({ cmd: "panel", copy: c.copy, widget: c.widget, value: from.toUpperCase(), fade: { hasta: to.toUpperCase(), hacia: way } });

function fadeField(c) {
  const [from, to, way] = [c.panel, c.fade.hasta, c.fade.hacia];
  const set = (a, b, w) => { if (a.toUpperCase() !== from || b.toUpperCase() !== to || w !== way) send(fadeCommand(c, a, b, w)); };
  const css = WAYS.find(([id]) => id === way)[1];
  const presets = el("div", { class: "swatches panels", role: "group", "aria-label": tr("Ready-made gradients", "Degradados ya hechos") },
    ...FADES.map(([a, b, name], i) => {
      const on = a === from && b === to;
      const s = el("button", { id: `fade-${i}`, class: "swatch", title: name, "aria-label": name, "aria-pressed": on ? "true" : "false", onclick: () => set(a, b, way) });
      s.style.background = cssFade(css, a, b);
      return s;
    }));
  const pick = (id, label, value, change) => {
    const input = el("input", { type: "color", id, value: value.toLowerCase(), "aria-label": label,
      // Sin el foco: con él, el panel de Studio no se vuelve a pintar.
      onchange: (e) => { const v = e.target.value; e.target.blur(); change(v); } });
    return el("label", { class: "fade-end" }, input, el("span", { text: label }));
  };
  const ways = el("div", { class: "ways", role: "group", "aria-label": tr("Direction", "Dirección") },
    ...WAYS.map(([id, w, arrow, name]) => {
      const b = el("button", { id: `way-${id}`, text: arrow, title: name, "aria-label": name, "aria-pressed": id === way ? "true" : "false", onclick: () => set(from, to, id) });
      b.style.background = cssFade(w, c.ends[0], c.ends[1]);
      b.style.color = c.tone === "claro" ? INK_DARK : INK_LIGHT;
      return b;
    }));
  const softer = c.ends[0] !== from || c.ends[1] !== to;
  return el("div", { class: "fade" }, presets,
    el("div", { class: "fade-ends" },
      pick("fade-from", tr("From", "Desde"), from, (v) => set(v, to, way)),
      pick("fade-to", tr("To", "Hasta"), to, (v) => set(from, v, way)),
      el("button", { id: "fade-swap", class: "btn small", text: tr("Swap", "Invertir"), title: tr("Swaps the two colors", "Cambia un color por el otro"), onclick: () => set(to, from, way) })),
    ways,
    softer ? el("div", { class: "field-help", id: "fade-softer", text: tr("These two colors are very different: one is shown closer to the other, so the text can be read everywhere.", "Son dos colores muy distintos: uno se ve más parecido al otro, para que el texto se lea en todo el widget.") }) : null);
}

function panelSwatches(c) {
  const choose = (hex) => {
    if (hex.toUpperCase() !== c.panel) send({ cmd: "panel", copy: c.copy, widget: c.widget, value: hex.toUpperCase() });
  };
  const custom = !PANELS.some(([hex]) => hex === c.panel);
  const picker = el("input", {
    type: "color", class: "sr", value: c.panel.toLowerCase(), tabindex: "-1", "aria-label": tr("Panel color", "Color del panel"),
    // Sin el foco: con él, el panel de Studio no se vuelve a pintar.
    onchange: (e) => { const v = e.target.value; e.target.blur(); choose(v); },
  });
  return el("div", { class: "swatches panels", role: "group", "aria-label": tr("Panel color", "Color del panel") },
    ...PANELS.map(([hex, name], i) => {
      const b = el("button", {
        id: `panel-${i}`, class: "swatch", title: name, "aria-label": name,
        "aria-pressed": hex === c.panel ? "true" : "false", onclick: () => choose(hex),
      });
      b.style.setProperty("--c", hex);
      return b;
    }),
    el("button", {
      id: "panel-custom", class: "swatch any", title: custom ? tr(`Custom: ${c.panel}`, `Personalizado: ${c.panel}`) : tr("Custom…", "Personalizado…"),
      "aria-label": tr("Custom color", "Color personalizado"), "aria-pressed": custom ? "true" : "false", onclick: () => picker.click(),
    }),
    picker);
}

function opacityField(c) {
  const copies = state.copies.length;
  const value = c.opacity ?? 100;
  const shown = el("span", { class: "field-value", text: tr(`${value}%`, `${value} %`) });
  const sendNow = (v) => {
    opacityLast = Date.now();
    send({ cmd: "opacity", copy: c.copy, widget: c.widget, value: v });
  };
  const range = el("input", {
    type: "range", id: "opacity", class: "range", min: "0", max: "100", step: "5", value: String(value),
    "aria-label": tr("Widget background", "Fondo del widget"),
    oninput: (e) => {
      const v = Number(e.target.value);
      shown.textContent = tr(`${v}%`, `${v} %`);
      range.style.setProperty("--fill", `${v}%`);
      clearTimeout(opacityTimer);
      const wait = OPACITY_MS - (Date.now() - opacityLast);
      if (wait <= 0) sendNow(v);
      else opacityTimer = setTimeout(() => sendNow(v), wait);
    },
    onpointerdown: () => { sliding = true; },
    onpointerup: () => { sliding = false; },
    onblur: () => { sliding = false; },
    onchange: (e) => { sliding = false; clearTimeout(opacityTimer); sendNow(Number(e.target.value)); },
  });
  range.style.setProperty("--fill", `${value}%`);
  const sync = el("input", {
    type: "checkbox", id: "same-opacity", checked: !!state.same_opacity,
    onchange: (e) => send({ cmd: "same-opacity", on: e.target.checked, copy: c.copy, widget: c.widget }),
  });
  const help = state.same_opacity
    ? tr("The same on all widgets: changing it here changes them all.", "Igual en todos los widgets: al cambiarlo aquí, cambia en todos.")
    : c.fade
      ? tr("A gradient that stays still. The slider sets the transparency.", "Un degradado fijo. La barra es la transparencia.")
    : c.panel
      ? tr("Solid color, no glass. The slider sets the transparency: lower it to see the desktop behind.", "Color liso, sin cristal. La barra es la transparencia: al bajarla, se ve el escritorio detrás.")
      : tr("Light works best with light wallpapers. The slider sets the transparency: the content always stays sharp.", "El claro va mejor con fondos de escritorio claros. La barra es la transparencia: el contenido se ve siempre nítido.");
  const key = `${c.copy}/${c.widget}`;
  if (c.fade) lastFade.set(key, [c.panel, c.fade.hasta, c.fade.hacia]);
  else if (c.panel) lastPanel.set(key, c.panel);
  const look = c.fade ? "degradado" : c.panel ? "color" : c.tone ?? "oscuro";
  // La orden que pone el aspecto `id` (cristal oscuro o claro, color o
  // degradado).
  const lookCommand = (id) => id === "degradado"
    ? fadeCommand(c, ...(lastFade.get(key) ?? [FADES[0][0], FADES[0][1], "abajo"]))
    : id === "color"
    ? { cmd: "panel", copy: c.copy, widget: c.widget, value: (c.fade ? null : c.panel) ?? lastPanel.get(key) ?? PANELS[0][0] }
    : { cmd: "tone", copy: c.copy, widget: c.widget, value: id };
  const looks = el("div", { class: "segmented backs", role: "group", "aria-label": tr("Widget background", "Fondo del widget") },
    ...[["oscuro", tr("Dark", "Oscuro"), tr("Dark glass", "Cristal oscuro")], ["claro", tr("Light", "Claro"), tr("Light glass", "Cristal claro")], ["color", "Color", tr("Solid color", "Color liso")], ["degradado", tr("Gradient", "Degradado"), tr("Two colors", "Dos colores")]]
      .map(([id, text, title]) => el("button", {
        id: `look-${id}`, text, title, "aria-pressed": id === look ? "true" : "false",
        onclick: () => { if (id !== look) send(lookCommand(id)); },
      })));
  return el("div", { class: "field" },
    el("div", { class: "field-head" }, el("label", { class: "field-label", for: "opacity", text: tr("Background", "Fondo") }), shown),
    looks,
    c.fade ? fadeField(c) : c.panel ? panelSwatches(c) : null,
    range,
    el("div", { class: "field-help muted", text: help }),
    el("div", { class: "opacity-actions" },
      el("button", {
        class: "btn small",
        text: tr("Apply to all", "Aplicar a todos"),
        disabled: copies < 2 || state.same_opacity,
        title: state.same_opacity ? tr("They’re already in sync", "Ya están sincronizados") : copies < 2 ? tr("There’s only one widget on the desktop", "Solo hay un widget en el escritorio") : tr("Sets this background on all desktop widgets", "Pone este fondo a todos los widgets del escritorio"),
        onclick: () => {
          send({ ...lookCommand(look), all: true });
          send({ cmd: "opacity", copy: c.copy, widget: c.widget, value: Number(range.value), all: true });
        },
      }),
      el("label", { class: "sync" },
        el("span", { class: "switch" }, sync, el("span", { class: "sr", text: tr("Sync", "Sincronizar") }), el("span", { class: "track" })),
        el("span", { text: tr("Sync", "Sincronizar") }))));
}

// Los tres campos de los ajustes. Sin `on`, cambian los de la copia `c`; el
// editor de widgets (crear.js) pone el suyo: { id, set }.
function choiceField(c, s, value, on) {
  const set = on?.set ?? ((id) => send({ cmd: "set", copy: c.copy, widget: c.widget, setting: s.name, value: id }));
  if (s.options.length <= 3) {
    return el("div", { class: "field" },
      el("div", { class: "field-label", text: s.label }),
      el("div", { class: "segmented", role: "group", "aria-label": s.label },
        ...s.options.map((o) => el("button", {
          text: o.label,
          "aria-pressed": o.id === value ? "true" : "false",
          onclick: () => { if (o.id !== value) set(o.id); },
        }))));
  }
  const id = on?.id ?? `set-${s.name}`;
  const select = el("select", { class: "input", id, onchange: (e) => set(e.target.value) },
    ...s.options.map((o) => el("option", { value: o.id, text: o.label, selected: o.id === value })));
  return el("div", { class: "field" }, el("label", { class: "field-label", for: id, text: s.label }), select);
}

// Buscar un lugar por su nombre en el buscador de ciudades de Open-Meteo.
function placeField(c, s, value, on) {
  const id = on?.id ?? `set-${s.name}`;
  const set = on?.set ?? ((v) => send({ cmd: "set", copy: c.copy, widget: c.widget, setting: s.name, value: v }));
  const asking = c && ask && ask.copy === c.copy && ask.widget === c.widget;
  const input = el("input", {
    class: "input city",
    id,
    value: value?.name ?? "",
    autocomplete: "off",
    spellcheck: "false",
    placeholder: tr("Type the name of a city", "Escribe el nombre de una ciudad"),
  });
  const results = el("div", { class: "results", hidden: true });
  let timer = 0, seq = 0, found = [], active = 0;

  const show = (msg) => {
    results.replaceChildren();
    results.hidden = false;
    if (msg) { results.append(el("div", { class: "msg", text: msg })); return; }
    found.forEach((f, i) => results.append(el("button", {
      class: i === active ? "active" : "",
      onmousedown: (e) => e.preventDefault(),
      onclick: () => choose(f),
    }, f.name, f.detail ? el("span", { class: "detail", text: " — " + f.detail }) : null)));
  };
  const choose = (f) => {
    ask = null;
    results.hidden = true;
    input.value = f.name;
    input.blur();
    set({ name: f.name, lat: f.lat, lon: f.lon });
  };
  const search = async (q) => {
    const mine = ++seq;
    show(tr("Searching…", "Buscando…"));
    try {
      const url = `${GEO}?name=${encodeURIComponent(q)}&count=6&language=${LANG}&format=json`;
      const res = await fetch(url);
      if (!res.ok) throw new Error(res.status);
      const data = await res.json();
      if (mine !== seq) return;
      found = parsePlaces(data);
      active = 0;
      show(found.length ? null : tr("No place with that name was found.", "No se encontró ningún lugar con ese nombre."));
    } catch {
      if (mine === seq) show(tr("The search failed. Are you connected to the internet?", "No se pudo buscar. ¿Hay conexión a internet?"));
    }
  };
  input.addEventListener("input", () => {
    clearTimeout(timer);
    const q = input.value.trim();
    if (q.length < 2) { seq++; results.hidden = true; return; }
    timer = setTimeout(() => search(q), 350);
  });
  input.addEventListener("keydown", (e) => {
    if (results.hidden || !found.length) {
      if (e.key === "Escape") input.blur();
      return;
    }
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      active = (active + (e.key === "ArrowDown" ? 1 : found.length - 1)) % found.length;
      show();
    } else if (e.key === "Enter") {
      e.preventDefault();
      choose(found[active]);
    } else if (e.key === "Escape") {
      results.hidden = true;
    }
  });
  input.addEventListener("focus", () => input.select());
  input.addEventListener("blur", () => {
    setTimeout(() => {
      results.hidden = true;
      // Sin elegir nada, vuelve el lugar guardado.
      if (document.activeElement !== input) input.value = value?.name ?? "";
    }, 150);
  });

  return el("div", { class: "field" },
    el("label", { class: "field-label", for: id, text: s.label }),
    asking ? el("div", { class: "field-help", text: tr("Which place do you want for this copy? Type it and choose it from the list.", "¿Qué lugar quieres para esta copia? Escríbelo y elígelo en la lista.") }) : null,
    input,
    results);
}

// Zona horaria: buscar entre las de Windows por ciudad o desfase. Se guarda
// con el nombre de la ciudad que coincide con la búsqueda («Lima» de
// «(UTC-05:00) Bogotá, Lima, Quito…»), que es lo que enseña el reloj.
const fold = (t) => t.normalize("NFD").replace(/[\u0300-\u036f]/g, "").toLocaleLowerCase("es");

function zoneCities(display) {
  const i = display.indexOf(") ");
  return (i >= 0 ? display.slice(i + 2) : display).split(",").map((t) => t.trim()).filter(Boolean);
}

function zoneField(c, s, value, on) {
  if (!zones) send({ cmd: "zones" });
  const id = on?.id ?? `set-${s.name}`;
  const set = on?.set ?? ((v) => send({ cmd: "set", copy: c.copy, widget: c.widget, setting: s.name, value: v }));
  const current = value && value !== "local" ? value.name : "";
  const input = el("input", {
    class: "input city",
    id,
    value: current,
    autocomplete: "off",
    spellcheck: "false",
    placeholder: tr("Local time · type a city", "Hora local · escribe una ciudad"),
  });
  const results = el("div", { class: "results", hidden: true });
  let found = [], active = 0;

  const choose = (f) => {
    results.hidden = true;
    input.value = f ? f.name : "";
    input.blur();
    set(f ? { id: f.id, name: f.name } : "local");
  };
  const show = () => {
    results.replaceChildren();
    results.hidden = false;
    if (!zones) { results.append(el("div", { class: "msg", text: tr("Loading time zones…", "Cargando zonas…") })); return; }
    if (!found.length) { results.append(el("div", { class: "msg", text: tr("No time zone matches. Try a large city nearby.", "Ninguna zona coincide. Prueba con una ciudad grande cercana.") })); return; }
    found.forEach((f, i) => results.append(el("button", {
      class: i === active ? "active" : "",
      onmousedown: (e) => e.preventDefault(),
      onclick: () => choose(f.local ? null : f),
    }, f.name, el("span", { class: "detail", text: " — " + f.detail }))));
  };
  // Al enfocar (texto aún seleccionado), toda la lista; al escribir, filtrada.
  const search = (all) => {
    const q = all === true ? "" : fold(input.value.trim());
    found = [{ local: true, name: tr("Local time", "Hora local"), detail: tr("your computer’s", "la del equipo") }];
    for (const z of zones || []) {
      if (found.length > 8) break;
      const cities = zoneCities(z.display);
      const city = q ? cities.find((t) => fold(t).includes(q)) : null;
      if (q && !city && !fold(z.display).includes(q)) continue;
      found.push({ id: z.id, name: city || cities[0] || z.id, detail: z.display });
    }
    if (q) found = found.filter((f, i) => i > 0 || fold(tr("local time", "hora local")).includes(q));
    active = 0;
    show();
  };
  input.addEventListener("input", search);
  input.addEventListener("focus", () => { input.select(); search(true); });
  // Llegó la lista de zonas: si aún no se ha escrito (todo seleccionado), toda.
  input.addEventListener("zones", () => search(input.selectionEnd - input.selectionStart === input.value.length));
  input.addEventListener("keydown", (e) => {
    if (results.hidden || !found.length) {
      if (e.key === "Escape") input.blur();
      return;
    }
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      active = (active + (e.key === "ArrowDown" ? 1 : found.length - 1)) % found.length;
      show();
    } else if (e.key === "Enter") {
      e.preventDefault();
      const f = found[active];
      choose(f.local ? null : f);
    } else if (e.key === "Escape") {
      results.hidden = true;
    }
  });
  input.addEventListener("blur", () => {
    setTimeout(() => {
      results.hidden = true;
      if (document.activeElement !== input) input.value = current;
    }, 150);
  });

  return el("div", { class: "field" },
    el("label", { class: "field-label", for: id, text: s.label }),
    input,
    results);
}

// Igual que el buscador de «Ciudad…» del motor (src/place.rs).
function parsePlaces(data) {
  const list = Array.isArray(data?.results) ? data.results : [];
  const out = [];
  for (const r of list) {
    const name = String(r.name ?? "").trim().slice(0, 64);
    const lat = Number(r.latitude), lon = Number(r.longitude);
    if (!name || !(lat >= -90 && lat <= 90) || !(lon >= -180 && lon <= 180)) continue;
    const detail = [];
    for (const k of ["admin1", "country"]) {
      const t = String(r[k] ?? "").trim();
      if (t && t !== name && !detail.includes(t)) detail.push(t);
    }
    out.push({ name, lat, lon, detail: detail.join(", ") });
  }
  return out;
}

// --- Ajustes ----------------------------------------------------------------

// --- Color de Harusaka ---------------------------------------------------------

const PALETTE = [
  ["#E0709A", "Sakura"], ["#F2836B", "Coral"], ["#E9B44C", tr("Amber", "Ámbar")], ["#4FC9A4", tr("Mint", "Menta")],
  ["#4DB2EC", tr("Sky", "Cielo")], ["#9B8CF2", tr("Lavender", "Lavanda")], ["#C97FE0", tr("Wisteria", "Glicina")], ["#D8D8DE", tr("Pearl", "Perla")],
];
// Fondo de los widgets (el tinte oscuro del panel), para avisar si el color
// casi no se ve sobre él.
const WIDGET_BG = "#14171C";
const INK_DARK = "#1A1A1E";
const INK_LIGHT = "#FFFFFF";

function luminance(hex) {
  const n = parseInt(hex.slice(1), 16);
  const lin = (c) => { c /= 255; return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4; };
  return 0.2126 * lin(n >> 16 & 255) + 0.7152 * lin(n >> 8 & 255) + 0.0722 * lin(n & 255);
}

function contrast(a, b) {
  const [x, y] = [luminance(a), luminance(b)].sort((p, q) => q - p);
  return (x + 0.05) / (y + 0.05);
}

// El texto sobre el color: oscuro o blanco, el que más se lea.
const inkFor = (hex) => contrast(hex, INK_DARK) >= contrast(hex, INK_LIGHT) ? INK_DARK : INK_LIGHT;

function applyColor(hex) {
  const root = document.documentElement.style;
  root.setProperty("--accent", hex);
  root.setProperty("--accent-ink", inkFor(hex));
}

function renderColor() {
  const current = state.color.toUpperCase();
  const custom = !PALETTE.some(([hex]) => hex === current);
  const choose = (hex) => { if (hex.toUpperCase() !== current) send({ cmd: "color", value: hex.toUpperCase() }); };
  const picker = el("input", {
    type: "color", id: "color-picker", class: "sr", value: current.toLowerCase(), tabindex: "-1",
    onchange: (e) => choose(e.target.value),
  });
  $("swatches").replaceChildren(
    ...PALETTE.map(([hex, name]) => {
      const b = el("button", {
        class: "swatch", title: hex === state.default_color ? tr(`${name} (default)`, `${name} (predeterminado)`) : name,
        "aria-label": name, "aria-pressed": hex === current ? "true" : "false",
        onclick: () => choose(hex),
      });
      b.style.setProperty("--c", hex);
      return b;
    }),
    (() => {
      const b = el("button", {
        class: "btn small custom", "aria-pressed": custom ? "true" : "false",
        text: custom ? tr(`Custom ${current}`, `Personalizado ${current}`) : tr("Custom…", "Personalizado…"),
        onclick: () => picker.click(),
      });
      if (custom) b.style.setProperty("--c", current);
      return b;
    })(),
    picker);
  const low = contrast(current, WIDGET_BG) < 3;
  $("color-sub").textContent = low
    ? tr("This color is hard to see on the widgets’ background: bars and rings will be hard to read.", "Este color casi no se ve sobre el fondo de los widgets: las barras y los anillos se leerán mal.")
    : tr("Bars, rings, search and Studio. The logo doesn’t change.", "Barras, anillos, el buscador y Studio. El logo no cambia.");
  $("color-sub").classList.toggle("warn", low);
}

function renderSettings() {
  renderColor();
  $("language").value = LANG;
  $("autostart").checked = !!state.autostart;
  $("animations").checked = state.animations !== false;
  $("dir").textContent = state.dir ?? "—";
  $("open-dir").disabled = !state.dir;
  const parts = [tr(`Version ${state.version}`, `Versión ${state.version}`), tr("running", "en marcha")];
  if (memory != null) parts.push(tr(`${mb(memory)} of memory`, `${mb(memory)} de memoria`));
  $("about-mem").textContent = parts.join(" · ");
  renderUpdate();
  renderHotkeys();
}

// --- Versiones nuevas ----------------------------------------------------------

const RELEASES_URL = "https://github.com/darieeldl/harusaka/releases/latest";

// «hoy a las 14:52», «ayer a las 9:05» o «3 de diciembre».
function when(seconds) {
  const d = new Date(seconds * 1000);
  const day = (x) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
  const days = Math.round((day(new Date()) - day(d)) / 86400000);
  const time = d.toLocaleTimeString(LANG, { hour: "numeric", minute: "2-digit" });
  if (days === 0) return tr(`today at ${time}`, `hoy a las ${time}`);
  if (days === 1) return tr(`yesterday at ${time}`, `ayer a las ${time}`);
  return d.toLocaleDateString(LANG, { day: "numeric", month: "long" });
}

function renderUpdate() {
  const u = state.update || {};
  $("auto-update").checked = !!u.auto;
  const status = $("update-status");
  const btn = $("update-btn");
  status.classList.toggle("new", !!u.newer && !u.checking);
  btn.classList.toggle("primary", !!u.newer && !u.checking);
  btn.disabled = !!u.checking;
  btn.textContent = u.newer && !u.checking ? tr(`Download ${u.newer}`, `Descargar ${u.newer}`) : tr("Check now", "Buscar ahora");
  if (u.checking) status.textContent = tr("Checking for new versions…", "Buscando versiones nuevas…");
  else if (u.newer) status.textContent = tr(`There’s a new version: ${u.newer}.`, `Hay una versión nueva: ${u.newer}.`);
  else if (u.failed) status.textContent = tr("The check failed. Are you connected to the internet?", "No se pudo comprobar. ¿Hay conexión a internet?");
  else if (u.checked) status.textContent = tr(`You have the latest version (checked ${when(u.checked)}).`, `Tienes la última versión (comprobado ${when(u.checked)}).`);
  else status.textContent = "";
}

// --- Atajos de teclado -------------------------------------------------------

// Grabación de un atajo: { folder, held, error }. Mientras dura, el teclado
// de toda la ventana va a la grabación (no depende del foco: soltar Alt
// activa el menú de la ventana y se lo llevaría).
let capturing = null;

function startCapture(folder) {
  capturing = { folder, held: "", error: "" };
  refreshHotkeys();
}

function stopCapture() {
  capturing = null;
  refreshHotkeys();
}

// Rehace lo que enseña atajos en la página abierta.
function refreshHotkeys() {
  if (!state) return;
  if (page() === "ajustes") renderHotkeys();
  if (page() === "escritorio") renderPanel();
}

// El botón del atajo de `w`, con «Restablecer» y la línea de ayuda.
function hotkeyField(w) {
  const rec = capturing?.folder === w.folder;
  let help = tr(`Opens “${w.name}” from anywhere.`, `Abre «${w.name}» desde cualquier sitio.`);
  let warn = false;
  if (rec) {
    help = capturing.error || tr("Press the new combination: Ctrl, Alt or Win and a key. Esc to cancel.", "Pulsa la combinación nueva: Ctrl, Alt o Win y una tecla. Esc para cancelar.");
    warn = !!capturing.error;
  } else if (w.hotkey_ok === false) {
    help = tr("Another app already uses this shortcut: choose a different one.", "Otra aplicación ya usa este atajo: elige otro.");
    warn = true;
  } else if (w.hotkey_custom) {
    help += tr(` Default: ${w.hotkey_default}.`, ` Por defecto: ${w.hotkey_default}.`);
  }
  const key = el("button", {
    class: "btn keys" + (rec ? " recording" : ""),
    text: rec ? (capturing.held ? capturing.held + " + …" : tr("Press the keys…", "Pulsa las teclas…")) : w.hotkey,
    title: rec ? tr("Esc to cancel", "Esc para cancelar") : tr("Change the shortcut", "Cambiar el atajo"),
    "aria-live": "polite",
    onclick: () => (rec ? stopCapture() : startCapture(w.folder)),
  });
  const reset = w.hotkey_custom && !rec ? el("button", {
    class: "link",
    text: tr("Reset", "Restablecer"),
    onclick: () => send({ cmd: "hotkey", widget: w.folder, keys: null }),
  }) : null;
  return {
    help: el("div", { class: "row-sub" + (warn ? " warn" : ""), text: help }),
    buttons: el("div", { class: "row-actions" }, reset, key),
  };
}

const GAME_NOTE = tr("With a full-screen game, video or presentation, shortcuts do nothing: the keys go to that app.", "Con un juego, un vídeo o una presentación a pantalla completa, los atajos no hacen nada: las teclas llegan a esa aplicación.");

// Los estilos del buscador (src/search.rs, «Look»).
const LOOKS = [
  ["lista", tr("List", "Lista"), tr("Apps, one below another.", "Las aplicaciones, una debajo de otra.")],
  ["cuadricula", tr("Grid", "Cuadrícula"), tr("Always with large icons.", "Siempre con iconos grandes.")],
  ["mixto", tr("Mixed", "Mixto"), tr("Your recent apps with large icons and, as you type, a list.", "Tus recientes con iconos grandes y, al escribir, una lista.")],
];

function renderHotkeys() {
  const box = $("hotkeys");
  box.replaceChildren();
  for (const w of state.widgets.filter((w) => w.hotkey)) {
    const f = hotkeyField(w);
    box.append(el("div", { class: "row" },
      el("div", {}, el("div", { class: "row-title", text: tr(`Shortcut for “${w.name}”`, `Atajo de «${w.name}»`) }), f.help),
      f.buttons));
  }
  const quick = state.widgets.some(isQuick);
  if (quick) {
    const current = LOOKS.find(([id]) => id === state.search_look) || LOOKS[0];
    box.append(el("div", { class: "row" },
      el("div", {},
        el("div", { class: "row-title", text: tr("Search style", "Estilo del buscador") }),
        el("div", { class: "row-sub", text: current[2] })),
      el("div", { class: "segmented looks", role: "group", "aria-label": tr("Search style", "Estilo del buscador") },
        ...LOOKS.map((l) => el("button", {
          text: l[1], "aria-pressed": l === current ? "true" : "false",
          onclick: () => { if (l !== current) send({ cmd: "search-look", value: l[0] }); },
        })))));
  }
  if (box.childElementCount) {
    box.append(el("div", { class: "row" },
      el("div", {},
        el("div", { class: "row-title", text: tr("Games and full screen", "Juegos y pantalla completa") }),
        el("div", {
          class: "row-sub",
          text: GAME_NOTE + (state.game ? tr(" There’s a full-screen app right now.", " Ahora mismo hay una aplicación a pantalla completa.") : ""),
        }))));
  }
}

// Mismos nombres que «action.hotkey» del formato (src/widget.rs).
function keyName(code) {
  if (code === "Space") return "Space";
  let m = /^Key([A-Z])$/.exec(code) || /^Digit([0-9])$/.exec(code);
  if (m) return m[1];
  m = /^F([1-9]|1[0-9]|2[0-4])$/.exec(code);
  return m ? code : null;
}

// Para enseñar, como los atajos que llegan de Harusaka («Alt + Espacio»).
const MOD_NAMES = [["ctrlKey", "Ctrl"], ["altKey", "Alt"], ["shiftKey", "Shift"], ["metaKey", "Win"]];
const heldText = (e) => MOD_NAMES.filter(([k]) => e[k]).map(([, n]) => n).join(" + ");

function onCaptureKey(e) {
  if (!capturing) return;
  e.preventDefault();
  e.stopPropagation();
  if (e.type === "keyup") {
    capturing.held = heldText(e);
    refreshHotkeys();
    return;
  }
  if (e.key === "Escape") return stopCapture();
  capturing.held = heldText(e);
  if (["Control", "Alt", "Shift", "Meta", "OS", "AltGraph"].includes(e.key)) {
    capturing.error = "";
    return refreshHotkeys();
  }
  const key = keyName(e.code);
  if (!key) {
    capturing.error = tr("That key can’t be used: choose Space, a letter (A–Z), a number or F1–F24.", "Esa tecla no se puede usar: elige Espacio, una letra (A–Z), un número o F1–F24.");
    return refreshHotkeys();
  }
  if (!(e.ctrlKey || e.altKey || e.metaKey)) {
    capturing.error = tr("Add Ctrl, Alt or Win: a single key would be taken from every app.", "Añade Ctrl, Alt o Win: una tecla sola se quitaría a todas las aplicaciones.");
    return refreshHotkeys();
  }
  const parts = MOD_NAMES.filter(([k]) => e[k]).map(([, n]) => n);
  parts.push(key);
  const folder = capturing.folder;
  capturing = null;
  send({ cmd: "hotkey", widget: folder, keys: parts.join("+") });
  refreshHotkeys();
}

document.addEventListener("keydown", onCaptureKey, true);
document.addEventListener("keyup", onCaptureKey, true);
// Un clic fuera del botón cancela la grabación.
document.addEventListener("pointerdown", (e) => {
  if (capturing && !e.target.closest(".keys")) stopCapture();
}, true);

// --- Confirmación -----------------------------------------------------------

function confirmDialog(title, text, ok, onOk) {
  const modal = $("modal");
  $("modal-title").textContent = title;
  $("modal-text").textContent = text;
  $("modal-ok").textContent = ok;
  modal.hidden = false;
  $("modal-cancel").focus();
  const close = () => {
    modal.hidden = true;
    $("modal-ok").onclick = null;
    document.removeEventListener("keydown", esc);
  };
  const esc = (e) => { if (e.key === "Escape") close(); };
  document.addEventListener("keydown", esc);
  $("modal-cancel").onclick = close;
  $("modal-ok").onclick = () => { close(); onOk(); };
}

// --- Arranque ----------------------------------------------------------------

window.addEventListener("hashchange", () => {
  allUpdated = false;
  render();
  document.querySelector(".main").scrollTop = 0;
});
window.addEventListener("DOMContentLoaded", () => {
  translatePage();
  $("start").addEventListener("click", () => send({ cmd: "start" }));
  $("install").addEventListener("click", () => send({ cmd: "install" }));
  $("hello-ok").addEventListener("click", () => {
    store("saludo", "1");
    $("hello").hidden = true;
    renderMejiro();
  });
  $("open-dir").addEventListener("click", () => send({ cmd: "folder" }));
  $("open-repo").addEventListener("click", () => send({ cmd: "open", url: "https://github.com/darieeldl/harusaka" }));
  $("autostart").addEventListener("change", (e) => send({ cmd: "autostart", on: e.target.checked }));
  $("animations").addEventListener("change", (e) => send({ cmd: "animations", on: e.target.checked }));
  $("auto-update").addEventListener("change", (e) => send({ cmd: "auto-update", on: e.target.checked }));
  $("update-btn").addEventListener("click", () => {
    const u = state?.update;
    if (u?.newer) send({ cmd: "open", url: RELEASES_URL });
    else send({ cmd: "check-update" });
  });
  $("lock").addEventListener("change", (e) => send({ cmd: "lock", on: e.target.checked }));
  $("add-widget").addEventListener("click", (e) => { e.preventDefault(); go("widgets", "mine"); });
  $("widget-search").addEventListener("input", renderWidgets);
  $("propose").addEventListener("click", () => send({ cmd: "open", url: CATALOG_HOWTO }));
  for (const b of document.querySelectorAll("#filters .chip")) {
    b.addEventListener("click", () => {
      if (!filters.delete(b.dataset.filter)) filters.add(b.dataset.filter);
      renderWidgets();
    });
  }
  // Sin el menú del navegador, salvo en los campos de texto.
  document.addEventListener("contextmenu", (e) => {
    if (!e.target.closest("input")) e.preventDefault();
  });
  $("language").addEventListener("change", (e) => send({ cmd: "language", value: e.target.value }));
  render();
  send({ cmd: "ready" });
});
