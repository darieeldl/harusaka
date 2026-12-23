// Harusaka Studio: la página. El estado llega de Harusaka (hk.state) y las
// órdenes salen con window.ipc.postMessage; Harusaka las valida todas.
"use strict";

const GEO = "https://geocoding-api.open-meteo.com/v1/search";

let state = null;      // último estado de Harusaka
let memory = null;     // su memoria (conjunto de trabajo privado, bytes)
let official = new Set();  // carpetas de los widgets oficiales, comprobados por Studio
let offline = false;
let selected = null;   // { copy, widget } elegido en «Mis widgets»
let pending = null;    // copia que se espera tras «Añadir»: { widget, copy, ask }
let ask = null;        // copia a la que se pregunta la ciudad: { copy, widget }
let filter = "all";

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

const previewUrl = (w) => "preview/" + encodeURIComponent(w.folder);
const widgetOf = (folder) => state?.widgets.find((w) => w.folder === folder);
// Solo aparece con su atajo (el buscador). Las notas tienen atajo, pero están
// en el escritorio.
const isQuick = (w) => !!w.hotkey && !w.desktop;
const copiesOf = (folder) => state ? state.copies.filter((c) => c.widget === folder) : [];
const mb = (bytes) => (bytes / 1048576).toFixed(1).replace(".", ",") + " MB";

function preview(w, cls) {
  const img = el("img", { src: previewUrl(w), alt: "", class: cls });
  img.addEventListener("error", () => img.replaceWith(el("span", { class: "noart", text: w.name })));
  return img;
}

// El mejiro con un mensaje, para las pantallas vacías. `pose`: un dibujo de
// assets/mascota (los sirve Studio, ver src/main.rs).
const bird = (pose) => el("img", { class: "bird", src: `mascota/${pose}.svg`, alt: "" });

function birdNote(pose, title, text, ...more) {
  return el("div", { class: "bird-note" }, bird(pose), el("h2", { text: title }), text ? el("p", { text }) : null, ...more);
}

// Una búsqueda o un filtro sin resultados, con la salida a mano.
function noResults(clear) {
  return birdNote("busca", "No encuentro ningún widget así", "Prueba con otra palabra u otro filtro.",
    el("button", { class: "btn", text: "Ver todos", onclick: clear }));
}

// Quita la búsqueda y el filtro de una página.
function clearFilters(search, filters) {
  $(search).value = "";
  document.querySelector(`#${filters} [data-filter="all"]`).click();
}

// --- Etiquetas: clase y sello ------------------------------------------------

// La clase dice cuánto acceso pide un widget. Hoy la decide solo la red, que
// el motor limita a los sitios declarados: no la escribe el autor.
const KINDS = {
  basic: { name: "Básico", title: "Solo usa lo que le da Harusaka. No se conecta a internet." },
  net: { name: "Conectado", title: "Se conecta a internet, solo a los sitios que declara." },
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
  const detail = w.network.join(", ") || "sin internet";
  // A todo el ancho de la tarjeta: los sitios se leen enteros, sin recortar.
  return el("div", { class: "tagline kind" },
    el("span", { class: "tag-pill " + k, title: KINDS[k].title }, icon(ICONS[k]), KINDS[k].name),
    el("span", { class: "tag-text", text: detail }));
}

// El autor y la licencia; en los de Harusaka, el sello en vez del autor.
function authorLine(w, isOfficial) {
  if (isOfficial) {
    return el("div", { class: "tagline" },
      el("span", { class: "tag-pill official", title: "Hecho por Harusaka" },
        el("img", { src: "harusaka.svg", alt: "" }), "Oficial"),
      w.license ? el("span", { class: "tag-text", text: w.license }) : null);
  }
  return w.author ? el("div", { class: "card-sub", text: `De ${w.author}` + (w.license ? ` · ${w.license}` : "") }) : null;
}

// Los filtros que comparten «Explorar» e «Instalados».
function passes(f, w, isOfficial, isAction) {
  if (f === "official") return isOfficial;
  if (f === "basic" || f === "net") return kindOf(w) === f;
  if (f === "desk") return !isAction;
  if (f === "action") return isAction;
  return true;
}

// --- Lo que llama Studio (Rust) ---------------------------------------------

window.hk = {
  state(s, mem, off) {
    noteUpdated(state, s);
    state = s;
    official = new Set(off);
    memory = mem;
    offline = false;
    if (state.color) applyColor(state.color);
    if (pending) {
      const c = state.copies.find((c) => c.widget === pending.widget && c.copy === pending.copy);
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
  // Desde el menú de un widget: enseñar esa copia en «Mis widgets».
  focus(f) {
    // Una página (p. ej. «Actualizar widgets…» de la bandeja).
    if (f.page) {
      if (location.hash !== "#" + f.page) location.hash = "#" + f.page;
      else render();
      return;
    }
    selected = { copy: f.copy, widget: f.widget };
    ask = null;
    if (location.hash !== "#mis") location.hash = "#mis";
    else render();
  },
  // Las zonas horarias de Windows, para el buscador de zonas.
  zones(list) {
    zones = list;
    const a = document.activeElement;
    if (a?.classList.contains("city") && $("panel").contains(a)) a.dispatchEvent(new Event("zones"));
    else if (page() === "mis") renderPanel();
  },
};

let zones = null;  // [{ id, display }] de Windows, al pedirlas la primera vez

// --- Páginas ----------------------------------------------------------------

const PAGES = ["explorar", "instalados", "mis", "ajustes"];

function page() {
  const p = location.hash.slice(1);
  if (p === "galeria") return "instalados";  // el nombre de antes
  return PAGES.includes(p) ? p : "mis";
}

function render() {
  const current = page();
  for (const a of document.querySelectorAll(".nav-item")) {
    if (a.dataset.page === current && !offline) a.setAttribute("aria-current", "page");
    else a.removeAttribute("aria-current");
  }
  $("page-offline").hidden = !offline;
  for (const p of PAGES) $("page-" + p).hidden = offline || !state || p !== current;
  renderStatus();
  if (offline || !state) return;
  const actions = state.widgets.filter(isQuick).length;
  $("nav-count").textContent = String(state.copies.length + actions);
  const updates = withUpdates().length;
  $("nav-updates").hidden = updates === 0;
  $("nav-updates").textContent = String(updates);
  $("nav-updates").title = updates === 1 ? "Un widget tiene versión nueva" : `${updates} widgets tienen versión nueva`;
  if (current === "explorar") renderExplore();
  if (current === "instalados") renderGallery();
  if (current === "mis") renderMine();
  if (current === "ajustes") renderSettings();
}

function renderStatus() {
  const s = $("status");
  s.replaceChildren();
  if (offline) {
    s.append("Harusaka no está en marcha.");
    return;
  }
  if (!state) {
    s.append("Conectando con Harusaka…");
    return;
  }
  s.append("Harusaka en marcha");
  if (memory != null) s.append(" · ", el("strong", { text: mb(memory) }));
  s.append(el("br"), "Studio no gasta nada cerrado.");
}

// --- Explorar -----------------------------------------------------------------

// El catálogo de la comunidad. Lo descarga Studio (Rust) al abrir la página
// por primera vez; las vistas previas llegan por «explore/<id>.png».
const CATALOG_REPO = "https://github.com/darieeldl/harusaka-widgets";
let catalog = null;         // { widgets }
let catalogError = null;    // texto, si no se pudo cargar
let catalogLoading = false;
let exploreFilter = "all";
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
    catalog = c;
    catalogLoading = false;
    if (page() === "explorar") render();
  },
  catalogError(msg) {
    catalogError = msg;
    catalogLoading = false;
    if (page() === "explorar") render();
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

function exploreEmpty(...content) {
  const box = $("explore-empty");
  box.replaceChildren(...content);
  box.hidden = content.length === 0;
}

function renderExplore() {
  if (!catalog && !catalogError) loadCatalog();
  const grid = $("explore");
  grid.replaceChildren();
  if (!catalog) {
    $("explore-art").replaceChildren();
    if (catalogError) {
      exploreEmpty(birdNote("duerme", "No se pudo cargar el catálogo", `${catalogError[0].toLocaleUpperCase("es")}${catalogError.slice(1)}.`,
        el("button", { class: "btn", text: "Reintentar", onclick: () => { loadCatalog(); render(); } })));
    } else {
      exploreEmpty(el("p", { text: "Cargando el catálogo…" }));
    }
    return;
  }
  const list = catalog.widgets;
  // En la portada, el primero que aún no tienes (o el primero).
  const featured = list.find((w) => w.preview && !installedOf(w.id)) || list.find((w) => w.preview);
  $("explore-art").replaceChildren(...(featured ? [explorePreview(featured)] : []));

  const q = fold($("explore-search").value.trim());
  let shown = 0;
  // «Más votados»: todos, de más a menos votos (a igualdad, el orden del índice).
  const order = exploreFilter === "top" ? [...list].sort((a, b) => b.votes - a.votes) : list;
  order.forEach((w) => {
    const i = list.indexOf(w);
    const have = installedOf(w.id);
    if (q && ![w.name, w.description, w.author].some((t) => t && fold(t).includes(q))) return;
    if (!passes(exploreFilter, w, officialId(w.id), w.action)) return;
    if (exploreFilter === "new" && have) return;
    shown++;
    grid.append(exploreCard(w, have, i));
  });
  if (!list.length) exploreEmpty(el("p", { text: "El catálogo todavía está vacío." }));
  else if (!shown) exploreEmpty(noResults(() => clearFilters("explore-search", "explore-filters")));
  else exploreEmpty();
}

function explorePreview(w) {
  if (!w.preview) return el("span", { class: "noart", text: w.name });
  const img = el("img", { src: "explore/" + encodeURIComponent(w.id) + ".png", alt: "", loading: "lazy" });
  img.addEventListener("error", () => img.replaceWith(el("span", { class: "noart", text: w.name })));
  return img;
}

function exploreCard(w, have, i) {
  const busy = getting.has(w.id);
  const update = have && newer(w.version, have.version);
  let button;
  if (busy) {
    button = el("button", { class: "btn small", text: "Instalando…", disabled: true });
  } else if (have && !update) {
    button = el("span", { class: "installed", text: "Instalado", title: `Versión ${have.version}` });
  } else {
    button = el("button", {
      class: "btn small primary",
      text: update ? "Actualizar" : "Instalar",
      title: update ? `De la ${have.version} a la ${w.version}` : `Versión ${w.version}`,
      onclick: () => {
        getting.add(w.id);
        delete getErrors[w.id];
        send({ cmd: "get", id: w.id });
        render();
      },
    });
  }

  const links = [];
  if (w.homepage) links.push(el("button", { class: "link", text: "Página del widget", title: w.homepage, onclick: () => send({ cmd: "open", url: w.homepage }) }));
  if (w.source) links.push(el("button", { class: "link", text: "Ver en el catálogo", title: w.source, onclick: () => send({ cmd: "open", url: w.source }) }));
  // Comentarios y votos: un hilo de GitHub Discussions, en el navegador.
  if (w.discussion) links.push(el("button", { class: "link", text: "Opiniones", title: "Comentarios y valoraciones en GitHub", onclick: () => send({ cmd: "open", url: w.discussion }) }));

  return el("article", { class: "card" },
    el("div", { class: "card-art alt" + (i % 4) }, explorePreview(w)),
    el("div", { class: "card-body" },
      el("div", { class: "card-info" },
        // Los votos (⬆) de su hilo en GitHub; sin votos, nada (ni «0»).
        w.votes > 0
          ? el("div", { class: "card-title" },
              el("h3", { text: w.name }),
              el("span", { class: "votes", text: String(w.votes), title: `${w.votes} ${w.votes === 1 ? "voto" : "votos"} en GitHub` }))
          : el("h3", { text: w.name }),
        w.description ? el("p", { class: "card-desc", text: w.description, title: w.description }) : null,
        authorLine(w, officialId(w.id)),
        el("div", { class: "card-sub", text: w.action ? "Acceso rápido, con su atajo de teclado" : "Para el escritorio" })),
      button),
    kindLine(w),
    getErrors[w.id] ? el("div", { class: "card-error", text: "No se pudo instalar: " + getErrors[w.id] }) : null,
    links.length ? el("div", { class: "card-foot" }, ...links) : null);
}

// --- Instalados ----------------------------------------------------------------

// Widgets instalados con una versión más nueva en el catálogo (lo sabe
// Harusaka, que lo comprueba una vez al día: ver src/update.rs).
const withUpdates = () => state ? state.widgets.filter((w) => w.newer) : [];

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

function renderUpdates() {
  const box = $("updates");
  const list = withUpdates();
  const done = !list.length && allUpdated;
  box.hidden = !list.length && !done;
  box.classList.toggle("done", done);
  box.replaceChildren();
  if (done) {
    box.append(bird("celebra"), el("div", {},
      el("h2", { text: "Todo al día" }),
      el("p", { text: "Tus widgets ya tienen la última versión." })));
  }
  if (!list.length) return;
  const busy = list.every((w) => getting.has(w.id));
  box.append(
    el("div", { class: "updates-head" },
      el("div", {},
        el("div", { class: "eyebrow", text: "Versiones nuevas" }),
        el("h2", { text: list.length === 1 ? "Hay una versión nueva de un widget" : `Hay versiones nuevas de ${list.length} widgets` }),
        el("p", { text: "Tus copias en el escritorio y sus ajustes se quedan como están. Si una versión nueva quiere conectarse a otro sitio de internet, Harusaka te preguntará antes." })),
      el("button", {
        class: "btn primary",
        text: busy ? "Actualizando…" : (list.length === 1 ? "Actualizar" : "Actualizar todos"),
        disabled: busy,
        onclick: () => { list.forEach(updateWidget); render(); },
      })),
    ...list.map((w) => el("div", { class: "update-row" },
      el("span", { class: "update-name", text: w.name }),
      el("span", { class: "update-ver", text: `${w.version} → ${w.newer}` }),
      getErrors[w.id]
        ? el("span", { class: "update-error", text: "No se pudo actualizar: " + getErrors[w.id] })
        : el("span", { class: "update-state", text: getting.has(w.id) ? "Actualizando…" : "" }))));
}

function renderGallery() {
  renderUpdates();
  const q = fold($("gallery-search").value.trim());
  const grid = $("gallery");
  grid.replaceChildren();
  const featured = state.widgets.find((w) => w.network.length) || state.widgets[0];
  $("featured-art").replaceChildren(...(featured ? [preview(featured)] : []));
  let shown = 0;
  state.widgets.forEach((w, i) => {
    if (q && ![w.name, w.description, w.author].some((t) => t && fold(t).includes(q))) return;
    if (!passes(filter, w, official.has(w.folder), isQuick(w))) return;
    shown++;
    let where = w.copies === 1 ? "En el escritorio" : `${w.copies} copias en el escritorio`;
    if (isQuick(w)) where = "Atajo: " + w.hotkey;
    else if (w.hotkey) where += " · Atajo: " + w.hotkey;
    const add = isQuick(w) ? null : el("button", {
      class: "btn small",
      text: "Añadir",
      title: "Añadir otra copia al escritorio",
      onclick: () => addCopy(w.folder, null),
    });
    const remove = w.removable ? el("button", {
      class: "link",
      text: "Quitar…",
      onclick: () => confirmUninstall(w),
    }) : null;
    const update = w.newer ? el("button", {
      class: "btn small primary",
      text: getting.has(w.id) ? "Actualizando…" : `Actualizar a ${w.newer}`,
      disabled: getting.has(w.id),
      onclick: () => { updateWidget(w); render(); },
    }) : null;
    grid.append(el("article", { class: "card" + (w.newer ? " has-update" : "") },
      el("div", { class: "card-art alt" + (i % 4) },
        w.newer ? el("span", { class: "new-badge", text: "Versión nueva" }) : null,
        preview(w)),
      el("div", { class: "card-body" },
        el("div", { class: "card-info" },
          el("h3", { text: w.name }),
          w.description ? el("p", { class: "card-desc", text: w.description, title: w.description }) : null,
          // El crédito del autor, siempre visible (con la licencia, si la declara).
          authorLine(w, official.has(w.folder)),
          el("div", { class: "card-sub", text: where })),
        add),
      kindLine(w),
      update ? el("div", { class: "card-update" }, update) : null,
      remove || w.homepage ? el("div", { class: "card-foot" },
        w.homepage ? el("button", {
          class: "link",
          text: "Página del widget",
          title: w.homepage,
          onclick: () => send({ cmd: "open", url: w.homepage }),
        }) : null,
        remove) : null));
  });
  const empty = $("gallery-empty");
  empty.hidden = shown > 0;
  if (!state.widgets.length) empty.replaceChildren(noWidgets());
  else if (!shown) empty.replaceChildren(noResults(() => clearFilters("gallery-search", "filters")));
}

function addCopy(folder, anchor) {
  const w = widgetOf(folder);
  const copies = copiesOf(folder);
  // La copia nueva queda justo detrás de la de referencia (o de la última).
  const after = anchor ?? (copies.length ? copies[copies.length - 1].copy : null);
  if (after == null) return;
  const hasPlace = w.settings.some((s) => s.type === "place");
  pending = { widget: folder, copy: after + 1, ask: hasPlace };
  send({ cmd: "add", widget: folder, copy: after });
  location.hash = "#mis";
}

function confirmUninstall(w) {
  const copies = w.copies > 1 ? ` Desaparecerán sus ${w.copies} copias del escritorio.` : "";
  confirmDialog(
    `¿Quitar «${w.name}»?`,
    `Se borrará su carpeta.${copies}\nPuedes volver a instalarlo ${official.has(w.folder) ? "desde Explorar" : "desde Explorar, si está allí, o desde su archivo .hwidget"}.` +
      (w.note ? "\nLo que has escrito en tus notas se guarda: vuelve si lo instalas otra vez." : ""),
    "Quitar widget",
    () => {
      if (selected?.widget === w.folder) selected = null;
      send({ cmd: "uninstall", widget: w.folder });
    });
}

// --- Mis widgets -----------------------------------------------------------

// Sin ningún widget instalado.
const noWidgets = () => birdNote("rama", "Todavía no tienes widgets", "Elige el primero en Explorar: se instala con un clic.",
  el("a", { class: "btn primary", href: "#explorar", text: "Ir a Explorar" }));

// La bienvenida sale una vez, hasta pulsar «Entendido». Lo recuerda la propia
// página (en la carpeta de Studio); si no puede, no la enseña.
function greeted() {
  try { return localStorage.getItem("saludo") !== null; } catch { return true; }
}

function renderMine() {
  const none = !state.widgets.length;
  $("hello").hidden = none || greeted();
  $("mis-body").hidden = none;
  $("mis-empty").hidden = !none;
  if (none) {
    $("mis-empty").replaceChildren(noWidgets());
    return;
  }
  $("lock").checked = state.locked;
  $("desk-hint").textContent = state.locked
    ? "Las posiciones están bloqueadas: desbloquéalas para mover los widgets."
    : "Haz clic en un widget para ajustarlo. Arrástralo para moverlo.";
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
  for (const c of state.copies) {
    const w = widgetOf(c.widget);
    if (!w) continue;
    const cx = c.x + c.w / 2, cy = c.y + c.h / 2;
    if (cx < screen.x || cy < screen.y || cx > screen.x + screen.w || cy > screen.y + screen.h) continue;
    const isSel = selected && selected.copy === c.copy && selected.widget === c.widget;
    const mini = el("div", {
      class: "mini" + (c.tone === "claro" ? " light" : "") + (c.panel ? " solid" : "") + (isSel ? " selected" : ""),
      role: "button",
      tabindex: "0",
      "aria-label": w.name,
      "aria-pressed": isSel ? "true" : "false",
    }, preview(w));
    if (c.panel) mini.style.backgroundColor = c.panel;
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
    el("div", { class: "panel-sub", text: "Acceso rápido" }),
    el("h2", { text: w.name })));
  const f = hotkeyField(w);
  panel.append(el("div", { class: "field" },
    el("div", { class: "field-label", text: "Atajo de teclado" }),
    f.buttons,
    f.help));
  panel.append(el("div", { class: "note", text: GAME_NOTE }));
  if (w.removable) {
    panel.append(el("div", {}, el("button", { class: "link", text: "Quitar widget…", onclick: () => confirmUninstall(w) })));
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
    panel.append(el("div", { class: "note", text: "No hay widgets en el escritorio. Añade uno desde Instalados o Explorar." }));
    return;
  }
  const copies = copiesOf(w.folder);
  const n = copies.indexOf(c) + 1;
  panel.append(el("div", {},
    el("div", { class: "panel-sub", text: copies.length > 1 ? `Copia ${n} de ${copies.length}` : "En el escritorio" }),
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
      el("div", { class: "field-label", text: "Atajo de teclado" }), f.buttons, f.help));
  }

  panel.append(opacityField(c));

  let note = w.note
    ? "Lo que escribes se guarda solo en este equipo, en un archivo de texto. No se conecta a internet."
    : "No se conecta a internet.";
  if (w.network.length) {
    note = "Se conecta solo a " + w.network.join(", ");
    if (w.every_min) note += `, cada ${w.every_min} minutos`;
    note += ".";
  }
  panel.append(el("div", { class: "note", text: note }));

  panel.append(el("div", { class: "actions" },
    el("button", { class: "btn", text: "Añadir otra copia", onclick: () => addCopy(w.folder, c.copy) }),
    el("button", {
      class: "btn danger",
      text: "Quitar esta copia",
      disabled: copies.length < 2,
      title: copies.length < 2 ? "Es la única copia: para quitarlo, usa «Quitar widget»" : null,
      onclick: () => send({ cmd: "remove", copy: c.copy, widget: c.widget }),
    })));
  if (w.removable) {
    panel.append(el("div", {}, el("button", { class: "link", text: "Quitar widget…", onclick: () => confirmUninstall(w) })));
  }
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
  ["#1B1D22", "Carbón"], ["#1F2A44", "Noche"], ["#3B2340", "Ciruela"], ["#4A1F2E", "Vino"],
  ["#1F3A32", "Bosque"], ["#F3EBDD", "Crema"], ["#F6D3DF", "Cerezo"], ["#CFE3F5", "Cielo"],
];
// El último color liso de cada copia, para volver a él desde el cristal.
const lastPanel = new Map();

function panelSwatches(c) {
  const choose = (hex) => {
    if (hex.toUpperCase() !== c.panel) send({ cmd: "panel", copy: c.copy, widget: c.widget, value: hex.toUpperCase() });
  };
  const custom = !PANELS.some(([hex]) => hex === c.panel);
  const picker = el("input", {
    type: "color", class: "sr", value: c.panel.toLowerCase(), tabindex: "-1", "aria-label": "Color del panel",
    // Sin el foco: con él, el panel de Studio no se vuelve a pintar.
    onchange: (e) => { const v = e.target.value; e.target.blur(); choose(v); },
  });
  return el("div", { class: "swatches panels", role: "group", "aria-label": "Color del panel" },
    ...PANELS.map(([hex, name], i) => {
      const b = el("button", {
        id: `panel-${i}`, class: "swatch", title: name, "aria-label": name,
        "aria-pressed": hex === c.panel ? "true" : "false", onclick: () => choose(hex),
      });
      b.style.setProperty("--c", hex);
      return b;
    }),
    el("button", {
      id: "panel-custom", class: "swatch any", title: custom ? `Personalizado: ${c.panel}` : "Personalizado…",
      "aria-label": "Color personalizado", "aria-pressed": custom ? "true" : "false", onclick: () => picker.click(),
    }),
    picker);
}

function opacityField(c) {
  const copies = state.copies.length;
  const value = c.opacity ?? 100;
  const shown = el("span", { class: "field-value", text: `${value} %` });
  const sendNow = (v) => {
    opacityLast = Date.now();
    send({ cmd: "opacity", copy: c.copy, widget: c.widget, value: v });
  };
  const range = el("input", {
    type: "range", id: "opacity", class: "range", min: "0", max: "100", step: "5", value: String(value),
    "aria-label": "Fondo del widget",
    oninput: (e) => {
      const v = Number(e.target.value);
      shown.textContent = `${v} %`;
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
    ? "Igual en todos los widgets: al cambiarlo aquí, cambia en todos."
    : c.panel
      ? "Color liso, sin cristal. La barra es la transparencia: al bajarla, se ve el escritorio detrás."
      : "El claro va mejor con fondos de escritorio claros. La barra es la transparencia: el contenido se ve siempre nítido.";
  if (c.panel) lastPanel.set(`${c.copy}/${c.widget}`, c.panel);
  const look = c.panel ? "color" : c.tone ?? "oscuro";
  // La orden que pone el aspecto `id` (cristal oscuro, cristal claro o color).
  const lookCommand = (id) => id === "color"
    ? { cmd: "panel", copy: c.copy, widget: c.widget, value: c.panel ?? lastPanel.get(`${c.copy}/${c.widget}`) ?? PANELS[0][0] }
    : { cmd: "tone", copy: c.copy, widget: c.widget, value: id };
  const looks = el("div", { class: "segmented", role: "group", "aria-label": "Fondo del widget" },
    ...[["oscuro", "Oscuro", "Cristal oscuro"], ["claro", "Claro", "Cristal claro"], ["color", "Color", "Color liso"]]
      .map(([id, text, title]) => el("button", {
        id: `look-${id}`, text, title, "aria-pressed": id === look ? "true" : "false",
        onclick: () => { if (id !== look) send(lookCommand(id)); },
      })));
  return el("div", { class: "field" },
    el("div", { class: "field-head" }, el("label", { class: "field-label", for: "opacity", text: "Fondo" }), shown),
    looks,
    c.panel ? panelSwatches(c) : null,
    range,
    el("div", { class: "field-help muted", text: help }),
    el("div", { class: "opacity-actions" },
      el("button", {
        class: "btn small",
        text: "Aplicar a todos",
        disabled: copies < 2 || state.same_opacity,
        title: state.same_opacity ? "Ya están sincronizados" : copies < 2 ? "Solo hay un widget en el escritorio" : "Pone este fondo a todos los widgets del escritorio",
        onclick: () => {
          send({ ...lookCommand(look), all: true });
          send({ cmd: "opacity", copy: c.copy, widget: c.widget, value: Number(range.value), all: true });
        },
      }),
      el("label", { class: "sync" },
        el("span", { class: "switch" }, sync, el("span", { class: "sr", text: "Sincronizar" }), el("span", { class: "track" })),
        el("span", { text: "Sincronizar" }))));
}

function choiceField(c, s, value) {
  const set = (id) => send({ cmd: "set", copy: c.copy, widget: c.widget, setting: s.name, value: id });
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
  const id = `set-${s.name}`;
  const select = el("select", { class: "input", id, onchange: (e) => set(e.target.value) },
    ...s.options.map((o) => el("option", { value: o.id, text: o.label, selected: o.id === value })));
  return el("div", { class: "field" }, el("label", { class: "field-label", for: id, text: s.label }), select);
}

// Buscar un lugar por su nombre en el buscador de ciudades de Open-Meteo.
function placeField(c, s, value) {
  const id = `set-${s.name}`;
  const asking = ask && ask.copy === c.copy && ask.widget === c.widget;
  const input = el("input", {
    class: "input city",
    id,
    value: value?.name ?? "",
    autocomplete: "off",
    spellcheck: "false",
    placeholder: "Escribe el nombre de una ciudad",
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
    send({ cmd: "set", copy: c.copy, widget: c.widget, setting: s.name, value: { name: f.name, lat: f.lat, lon: f.lon } });
  };
  const search = async (q) => {
    const mine = ++seq;
    show("Buscando…");
    try {
      const url = `${GEO}?name=${encodeURIComponent(q)}&count=6&language=es&format=json`;
      const res = await fetch(url);
      if (!res.ok) throw new Error(res.status);
      const data = await res.json();
      if (mine !== seq) return;
      found = parsePlaces(data);
      active = 0;
      show(found.length ? null : "No se encontró ningún lugar con ese nombre.");
    } catch {
      if (mine === seq) show("No se pudo buscar. ¿Hay conexión a internet?");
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
    asking ? el("div", { class: "field-help", text: "¿Qué lugar quieres para esta copia? Escríbelo y elígelo en la lista." }) : null,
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

function zoneField(c, s, value) {
  if (!zones) send({ cmd: "zones" });
  const id = `set-${s.name}`;
  const current = value && value !== "local" ? value.name : "";
  const input = el("input", {
    class: "input city",
    id,
    value: current,
    autocomplete: "off",
    spellcheck: "false",
    placeholder: "Hora local · escribe una ciudad para cambiarla",
  });
  const results = el("div", { class: "results", hidden: true });
  let found = [], active = 0;

  const choose = (f) => {
    results.hidden = true;
    input.value = f ? f.name : "";
    input.blur();
    send({ cmd: "set", copy: c.copy, widget: c.widget, setting: s.name, value: f ? { id: f.id, name: f.name } : "local" });
  };
  const show = () => {
    results.replaceChildren();
    results.hidden = false;
    if (!zones) { results.append(el("div", { class: "msg", text: "Cargando zonas…" })); return; }
    if (!found.length) { results.append(el("div", { class: "msg", text: "Ninguna zona coincide. Prueba con una ciudad grande cercana." })); return; }
    found.forEach((f, i) => results.append(el("button", {
      class: i === active ? "active" : "",
      onmousedown: (e) => e.preventDefault(),
      onclick: () => choose(f.local ? null : f),
    }, f.name, el("span", { class: "detail", text: " — " + f.detail }))));
  };
  // Al enfocar (texto aún seleccionado), toda la lista; al escribir, filtrada.
  const search = (all) => {
    const q = all === true ? "" : fold(input.value.trim());
    found = [{ local: true, name: "Hora local", detail: "la del equipo" }];
    for (const z of zones || []) {
      if (found.length > 8) break;
      const cities = zoneCities(z.display);
      const city = q ? cities.find((t) => fold(t).includes(q)) : null;
      if (q && !city && !fold(z.display).includes(q)) continue;
      found.push({ id: z.id, name: city || cities[0] || z.id, detail: z.display });
    }
    if (q) found = found.filter((f, i) => i > 0 || fold("hora local").includes(q));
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
  ["#E0709A", "Sakura"], ["#F2836B", "Coral"], ["#E9B44C", "Ámbar"], ["#4FC9A4", "Menta"],
  ["#4DB2EC", "Cielo"], ["#9B8CF2", "Lavanda"], ["#C97FE0", "Glicina"], ["#D8D8DE", "Perla"],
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
        class: "swatch", title: hex === state.default_color ? `${name} (predeterminado)` : name,
        "aria-label": name, "aria-pressed": hex === current ? "true" : "false",
        onclick: () => choose(hex),
      });
      b.style.setProperty("--c", hex);
      return b;
    }),
    (() => {
      const b = el("button", {
        class: "btn small custom", "aria-pressed": custom ? "true" : "false",
        text: custom ? `Personalizado ${current}` : "Personalizado…",
        onclick: () => picker.click(),
      });
      if (custom) b.style.setProperty("--c", current);
      return b;
    })(),
    picker);
  const low = contrast(current, WIDGET_BG) < 3;
  $("color-sub").textContent = low
    ? "Este color casi no se ve sobre el fondo de los widgets: las barras y los anillos se leerán mal."
    : "Barras, anillos, el buscador y Studio. El logo no cambia.";
  $("color-sub").classList.toggle("warn", low);
}

function renderSettings() {
  renderColor();
  $("lock2").checked = state.locked;
  $("autostart").checked = !!state.autostart;
  $("dir").textContent = state.dir ?? "—";
  $("open-dir").disabled = !state.dir;
  const parts = [`Versión ${state.version}`, "en marcha"];
  if (memory != null) parts.push(`${mb(memory)} de memoria`);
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
  const time = d.toLocaleTimeString("es", { hour: "numeric", minute: "2-digit" });
  if (days === 0) return `hoy a las ${time}`;
  if (days === 1) return `ayer a las ${time}`;
  return d.toLocaleDateString("es", { day: "numeric", month: "long" });
}

function renderUpdate() {
  const u = state.update || {};
  $("auto-update").checked = !!u.auto;
  const status = $("update-status");
  const btn = $("update-btn");
  status.classList.toggle("new", !!u.newer && !u.checking);
  btn.classList.toggle("primary", !!u.newer && !u.checking);
  btn.disabled = !!u.checking;
  btn.textContent = u.newer && !u.checking ? `Descargar ${u.newer}` : "Buscar ahora";
  if (u.checking) status.textContent = "Buscando versiones nuevas…";
  else if (u.newer) status.textContent = `Hay una versión nueva: ${u.newer}.`;
  else if (u.failed) status.textContent = "No se pudo comprobar. ¿Hay conexión a internet?";
  else if (u.checked) status.textContent = `Tienes la última versión (comprobado ${when(u.checked)}).`;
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
  if (page() === "mis") renderPanel();
}

// El botón del atajo de `w`, con «Restablecer» y la línea de ayuda.
function hotkeyField(w) {
  const rec = capturing?.folder === w.folder;
  let help = `Abre «${w.name}» desde cualquier sitio.`;
  let warn = false;
  if (rec) {
    help = capturing.error || "Pulsa la combinación nueva: Ctrl, Alt o Win y una tecla. Esc para cancelar.";
    warn = !!capturing.error;
  } else if (w.hotkey_ok === false) {
    help = "Otra aplicación ya usa este atajo: elige otro.";
    warn = true;
  } else if (w.hotkey_custom) {
    help += ` Por defecto: ${w.hotkey_default}.`;
  }
  const key = el("button", {
    class: "btn keys" + (rec ? " recording" : ""),
    text: rec ? (capturing.held ? capturing.held + " + …" : "Pulsa las teclas…") : w.hotkey,
    title: rec ? "Esc para cancelar" : "Cambiar el atajo",
    "aria-live": "polite",
    onclick: () => (rec ? stopCapture() : startCapture(w.folder)),
  });
  const reset = w.hotkey_custom && !rec ? el("button", {
    class: "link",
    text: "Restablecer",
    onclick: () => send({ cmd: "hotkey", widget: w.folder, keys: null }),
  }) : null;
  return {
    help: el("div", { class: "row-sub" + (warn ? " warn" : ""), text: help }),
    buttons: el("div", { class: "row-actions" }, reset, key),
  };
}

const GAME_NOTE = "Con un juego, un vídeo o una presentación a pantalla completa, los atajos no hacen nada: las teclas llegan a esa aplicación.";

// Los estilos del buscador (src/search.rs, «Look»).
const LOOKS = [
  ["lista", "Lista", "Las aplicaciones, una debajo de otra."],
  ["cuadricula", "Cuadrícula", "Siempre con iconos grandes."],
  ["mixto", "Mixto", "Tus recientes con iconos grandes y, al escribir, una lista."],
];

function renderHotkeys() {
  const box = $("hotkeys");
  box.replaceChildren();
  for (const w of state.widgets.filter((w) => w.hotkey)) {
    const f = hotkeyField(w);
    box.append(el("div", { class: "row" },
      el("div", {}, el("div", { class: "row-title", text: `Atajo de «${w.name}»` }), f.help),
      f.buttons));
  }
  const quick = state.widgets.some(isQuick);
  if (quick) {
    const current = LOOKS.find(([id]) => id === state.search_look) || LOOKS[0];
    box.append(el("div", { class: "row" },
      el("div", {},
        el("div", { class: "row-title", text: "Estilo del buscador" }),
        el("div", { class: "row-sub", text: current[2] })),
      el("div", { class: "segmented looks", role: "group", "aria-label": "Estilo del buscador" },
        ...LOOKS.map((l) => el("button", {
          text: l[1], "aria-pressed": l === current ? "true" : "false",
          onclick: () => { if (l !== current) send({ cmd: "search-look", value: l[0] }); },
        })))));
  }
  if (box.childElementCount) {
    box.append(el("div", { class: "row" },
      el("div", {},
        el("div", { class: "row-title", text: "Juegos y pantalla completa" }),
        el("div", {
          class: "row-sub",
          text: GAME_NOTE + (state.game ? " Ahora mismo hay una aplicación a pantalla completa." : ""),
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
    capturing.error = "Esa tecla no se puede usar: elige Espacio, una letra (A–Z), un número o F1–F24.";
    return refreshHotkeys();
  }
  if (!(e.ctrlKey || e.altKey || e.metaKey)) {
    capturing.error = "Añade Ctrl, Alt o Win: una tecla sola se quitaría a todas las aplicaciones.";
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
  $("start").addEventListener("click", () => send({ cmd: "start" }));
  $("install").addEventListener("click", () => send({ cmd: "install" }));
  $("hello-ok").addEventListener("click", () => {
    try { localStorage.setItem("saludo", "1"); } catch { /* volverá a salir */ }
    $("hello").hidden = true;
  });
  $("open-dir").addEventListener("click", () => send({ cmd: "folder" }));
  $("open-repo").addEventListener("click", () => send({ cmd: "open", url: "https://github.com/darieeldl/harusaka" }));
  $("autostart").addEventListener("change", (e) => send({ cmd: "autostart", on: e.target.checked }));
  $("auto-update").addEventListener("change", (e) => send({ cmd: "auto-update", on: e.target.checked }));
  $("update-btn").addEventListener("click", () => {
    const u = state?.update;
    if (u?.newer) send({ cmd: "open", url: RELEASES_URL });
    else send({ cmd: "check-update" });
  });
  for (const id of ["lock", "lock2"]) {
    $(id).addEventListener("change", (e) => send({ cmd: "lock", on: e.target.checked }));
  }
  $("gallery-search").addEventListener("input", renderGallery);
  $("explore-search").addEventListener("input", renderExplore);
  $("propose").addEventListener("click", () => send({ cmd: "open", url: CATALOG_REPO + "#proponer-un-widget" }));
  for (const b of document.querySelectorAll("#explore-filters .chip")) {
    b.addEventListener("click", () => {
      exploreFilter = b.dataset.filter;
      for (const o of document.querySelectorAll("#explore-filters .chip")) {
        o.setAttribute("aria-pressed", o === b ? "true" : "false");
      }
      renderExplore();
    });
  }
  for (const b of document.querySelectorAll("#filters .chip")) {
    b.addEventListener("click", () => {
      filter = b.dataset.filter;
      for (const o of document.querySelectorAll("#filters .chip")) {
        o.setAttribute("aria-pressed", o === b ? "true" : "false");
      }
      renderGallery();
    });
  }
  // Sin el menú del navegador, salvo en los campos de texto.
  document.addEventListener("contextmenu", (e) => {
    if (!e.target.closest("input")) e.preventDefault();
  });
  render();
  send({ cmd: "ready" });
});
