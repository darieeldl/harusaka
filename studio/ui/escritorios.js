// Harusaka Studio: varios escritorios. Guardar el de ahora, cambiar de uno a
// otro, compartirlo en un archivo y ver el de otra persona antes de usarlo.
//
// Cambiar, guardar y borrar lo hace Harusaka (órdenes «desk-…»). Hacer el
// archivo y abrir el que llega, un proceso hijo del motor, por
// `escritorios/…` (ver studio/src/desks.rs).
"use strict";

const dk = {
  wall: null, wallKey: null,   // el fondo de pantalla, ya cargado
  used: null,                  // { id, name, before, known }: el que se acaba de poner
  got: null,                   // lo recibido, mientras se mira
  busy: false,
};
const MAX_DESKS = 12;

async function deskAsk(what, body) {
  try {
    const res = await fetch("escritorios/" + what, { method: "POST", body: JSON.stringify(body ?? {}) });
    return await res.json();
  } catch {
    return { ok: false, error: tr("Harusaka didn’t answer", "Harusaka no respondió") };
  }
}
const deskArea = () => ({ work: state.work, scale: state.scale });

// --- Dibujar un escritorio en pequeño ---------------------------------------------------

// El aspecto del panel, como lo pide el dibujo de un widget.
const lookOf = (f) => f.fade ? [f.panel.slice(1), f.fade.hasta.slice(1), f.fade.hacia].join("-") : f.panel ? f.panel.slice(1) : f.tone === "claro" ? "light" : "dark";

// `items`: { x, y, w, h, src } en píxeles de la pantalla. `wall`: dirección
// del fondo; si no carga, se queda el de siempre.
function deskView(items, wall) {
  const { screen, work } = state;
  const bar = el("div", { class: "taskbar" });
  bar.style.height = Math.max(0, (screen.h - work.h) / screen.h * 100) + "%";
  const view = el("div", { class: "desk still", "aria-hidden": "true" }, bar);
  view.style.aspectRatio = `${screen.w} / ${screen.h}`;
  if (wall) {
    const img = new Image();
    img.onload = () => { view.style.backgroundImage = `url("${wall}")`; };
    img.src = wall;
  }
  for (const c of items) {
    const box = el("div", { class: "mini" }, el("img", { src: c.src, alt: "", loading: "lazy" }));
    box.style.left = (c.x - screen.x) / screen.w * 100 + "%";
    box.style.top = (c.y - screen.y) / screen.h * 100 + "%";
    box.style.width = c.w / screen.w * 100 + "%";
    box.style.height = c.h / screen.h * 100 + "%";
    view.append(box);
  }
  return view;
}

const deskSrc = (w, face, color) => `${previewUrl(w)}${previewUrl(w).includes("?") ? "&" : "?"}panel=${lookOf(face)}&accent=${color.slice(1)}`;

const nowItems = () => state.copies.filter((c) => widgetOf(c.widget)).map((c) => ({ ...c, src: deskSrc(widgetOf(c.widget), c, state.color) }));

// Las copias de uno guardado: las que nunca se movieron no tienen sitio.
function savedItems(d) {
  const k = state.scale / d.scale;
  return d.copies.filter((c) => c.x != null && widgetOf(c.widget)).map((c) => {
    const w = widgetOf(c.widget);
    const face = { panel: c.panel, fade: c.degradado, tone: c.tono };
    return { x: c.x * k, y: c.y * k, w: w.w * state.scale, h: w.h * state.scale, src: deskSrc(w, face, d.color ?? state.color) };
  });
}

// --- El fondo de pantalla del escritorio grande ----------------------------------------------

const wallUrl = () => "escritorios/fondo.jpg?" + dk.wallKey;

// Se vuelve a pedir al abrir Studio, al cambiar de escritorio y al volver a la
// ventana: Windows no avisa a la página si cambia.
function showWallpaper(desk) {
  const key = (state.desks?.find((d) => d.active)?.id ?? "0") + "-" + (dk.wallTurn ?? 0);
  if (dk.wallKey !== key) {
    dk.wallKey = key;
    const url = wallUrl(), img = new Image();
    // El fondo se pone un momento después que los widgets.
    const load = () => { img.src = url; };
    img.onload = () => {
      if (dk.wallKey !== key) return;
      dk.wall = url;
      $("desk").style.backgroundImage = `url("${url}")`;
    };
    if (dk.wall) setTimeout(load, 900);
    else load();
  }
  if (dk.wall) desk.style.backgroundImage = `url("${dk.wall}")`;
}

// --- «Tus escritorios» -----------------------------------------------------------------------

function renderDesks(none) {
  $("desk-share").disabled = none || !state.copies.length;
  const box = $("desks");
  // Un Harusaka anterior no los conoce.
  box.hidden = none || !state.desks;
  renderDeskNews();
  if (box.hidden) return;
  // Sin rehacer las miniaturas si nada cambió.
  const key = JSON.stringify([state.desks, state.copies, state.color, state.screen, state.scale, dk.wall, state.widgets.map((w) => [w.folder, w.name, w.version])]);
  if (box.dataset.key === key) return;
  box.dataset.key = key;
  const focused = box.contains(document.activeElement) ? document.activeElement.id : null;
  const list = state.desks.some((d) => d.active) ? state.desks : [{ id: "", name: tr("My desktop", "Mi escritorio"), active: true }, ...state.desks];
  box.replaceChildren(el("h2", { class: "section-title", text: tr("Your desktops", "Tus escritorios") }), el("div", { class: "desk-list" },
    ...list.map(deskTile),
    list.length < MAX_DESKS ? el("button", { class: "desk-new", id: "desk-new", onclick: nameNewDesk }, el("span", { text: tr("+ Save as new", "+ Guardar como nuevo") }), el("small", { text: tr("Starts from how it is now", "Parte de como está ahora") })) : null));
  if (focused) $(focused)?.focus();
}

function deskTile(d) {
  const view = d.active ? deskView(nowItems(), dk.wall) : deskView(savedItems(d), `escritorios/fondo-${d.id}.jpg`);
  const use = el("button", { class: "desk-use", id: "desk-" + d.id, "aria-label": d.active ? tr(`${d.name}, in use`, `${d.name}, en uso`) : tr(`Use ${d.name}`, `Usar ${d.name}`), disabled: d.active, onclick: () => useDesk(d) },
    view, el("span", { class: "desk-foot" }, el("b", { text: d.name, title: d.name }), el("small", { text: d.active ? tr("In use", "En uso") : tr("Use", "Usar") })));
  return el("article", { class: "desk-tile" + (d.active ? " on" : "") }, use,
    d.id ? el("div", { class: "desk-links" },
      el("button", { class: "link", text: tr("Rename", "Cambiar nombre"), onclick: () => askName(tr("Rename desktop", "Cambiar nombre"), d.name, tr("Save", "Guardar"), (name) => send({ cmd: "desk-rename", id: d.id, name })) }),
      d.active ? null : el("button", { class: "link", text: tr("Delete…", "Borrar…"), onclick: () => confirmDialog(
        tr(`Delete “${d.name}”?`, `¿Borrar «${d.name}»?`),
        tr("Only this arrangement is deleted. Its widgets stay installed.", "Solo se borra esta composición. Sus widgets siguen instalados."),
        tr("Delete desktop", "Borrar escritorio"),
        () => { if (dk.used?.id === d.id) dk.used = null; send({ cmd: "desk-remove", id: d.id }); }) })) : null);
}

const nameNewDesk = () => askName(tr("Save as new", "Guardar como nuevo"), "", tr("Save", "Guardar"), (name) => { dk.used = null; send({ cmd: "desk-save", name }); });

function useDesk(d) {
  dk.used = null;
  selected = null;
  send({ cmd: "desk-use", id: d.id });
}

// Tras usar el de otra persona: dónde quedó el propio, y cómo volver.
function renderDeskNews() {
  const box = $("desk-news"), u = dk.used;
  const on = u && state.desks?.some((d) => d.id === u.id && d.active);
  if (u && on) u.seen = true;
  if (u?.seen && !on) dk.used = null;
  box.hidden = !on;
  // Un solo mejiro a la vez: el saludo espera.
  if (on) $("hello").hidden = true;
  if (!on || box.dataset.id === u.id) return;
  box.dataset.id = u.id;
  const back = state.desks.find((d) => u.before ? d.id === u.before : !u.known.includes(d.id) && d.id !== u.id);
  box.replaceChildren(
    el("img", { src: "mascota/celebra.svg", alt: "" }),
    el("div", {}, el("b", { text: tr(`“${u.name}” is on your desktop`, `Ya tienes puesto «${u.name}»`) }), el("span", { text: tr("Yours is saved below, just as it was.", "El tuyo está guardado aquí abajo, tal como estaba.") })),
    back ? el("button", { class: "btn", text: tr("Go back to mine", "Volver al mío"), onclick: () => useDesk(back) }) : "");
  // El clima viene sin ciudad: se pregunta ya.
  const c = state.copies.find((x) => widgetOf(x.widget)?.settings.some((s) => s.type === "place"));
  if (c && u.fresh.includes(widgetOf(c.widget).id)) {
    selected = { copy: c.copy, widget: c.widget };
    ask = { copy: c.copy, widget: c.widget };
  }
}

// --- Ventanas ---------------------------------------------------------------------------------

let closeSheet = null;

function openSheet(cls, label, ...children) {
  closeSheet?.();
  const back = $("sheet"), before = document.activeElement;
  back.replaceChildren(el("div", { class: "modal " + cls, role: "dialog", "aria-modal": "true", "aria-label": label }, ...children));
  back.hidden = false;
  const key = (e) => {
    if (e.key === "Escape") { e.preventDefault(); closeSheet?.(); }
    // El tabulador no sale de la ventana.
    if (e.key !== "Tab") return;
    const all = [...back.querySelectorAll("button, input")].filter((x) => !x.disabled);
    const edge = e.shiftKey ? all[0] : all.at(-1);
    if (document.activeElement === edge || !back.contains(document.activeElement)) {
      e.preventDefault();
      (e.shiftKey ? all.at(-1) : all[0])?.focus();
    }
  };
  document.addEventListener("keydown", key);
  closeSheet = () => {
    closeSheet = null;
    document.removeEventListener("keydown", key);
    back.hidden = true;
    back.replaceChildren();
    if (before?.isConnected) before.focus();
  };
}

function askName(title, value, ok, then) {
  const input = el("input", { class: "input", id: "desk-name", maxlength: "40", value, "aria-label": tr("Name", "Nombre"), placeholder: tr("Work, evening, gaming…", "Trabajo, noche, juegos…"), autocomplete: "off" });
  const go = () => {
    const name = input.value.trim();
    if (!name) return input.focus();
    closeSheet();
    then(name);
  };
  input.addEventListener("keydown", (e) => { if (e.key === "Enter") { e.preventDefault(); go(); } });
  openSheet("", title, el("h2", { text: title }), input,
    el("div", { class: "modal-buttons" }, el("button", { class: "btn", text: tr("Cancel", "Cancelar"), onclick: () => closeSheet() }), el("button", { class: "btn primary", id: "desk-name-ok", text: ok, onclick: go })));
  input.focus();
  input.select();
}

const listOf = (title, cls, ...items) => el("div", {}, el("div", { class: "sheet-label", text: title }), el("ul", { class: "ticks " + cls }, ...items.map((t) => el("li", { text: t }))));

function switchBox(id, label, on, change, disabled) {
  const input = el("input", { type: "checkbox", id, checked: on, disabled });
  input.addEventListener("change", () => change(input.checked));
  return el("label", { class: "switch" }, input, el("span", { class: "sr", text: label }), el("span", { class: "track" }));
}

// --- Compartir --------------------------------------------------------------------------------

async function shareDesk() {
  const current = state.desks?.find((d) => d.active);
  let wall = false;
  const view = el("div", { class: "sheet-view" });
  const paint = () => view.replaceChildren(deskView(nowItems(), wall ? dk.wall : null));
  const name = el("input", { class: "input", id: "share-name", maxlength: "40", value: current?.name ?? "", placeholder: tr("Name of the desktop", "Nombre del escritorio"), "aria-label": tr("Name of the desktop", "Nombre del escritorio"), autocomplete: "off" });
  const author = el("input", { class: "input", id: "share-author", maxlength: "40", value: stored("autor") ?? "", placeholder: tr("Your name (optional)", "Tu nombre (opcional)"), "aria-label": tr("Your name (optional)", "Tu nombre (opcional)"), autocomplete: "off" });
  const wallRow = el("div", { class: "sheet-row" });
  const setWall = (can) => {
    const text = can ? tr("Only if it’s yours or can be shared", "Solo si es tuyo o se puede compartir") : tr("An animated or changing one can’t be included", "Uno animado o que cambia solo no se puede incluir");
    wallRow.replaceChildren(el("span", {}, tr("Your wallpaper", "Tu fondo de pantalla"), el("small", { text })),
      switchBox("share-wall", tr("Include the wallpaper", "Incluir el fondo de pantalla"), wall, (on) => { wall = on; paint(); }, !can));
  };
  setWall(false);
  const error = el("div", { class: "card-error", role: "alert", hidden: true });
  const ok = el("button", { class: "btn primary", id: "share-ok", text: tr("Save file…", "Guardar archivo…") });
  ok.addEventListener("click", async () => {
    if (!name.value.trim()) return name.focus();
    store("autor", author.value.trim());
    ok.disabled = true;
    error.hidden = true;
    // Dónde está cada copia de verdad, por su número.
    const copies = [];
    for (const c of state.copies) copies[c.copy] = { x: c.x, y: c.y };
    const out = await deskAsk("compartir", { ...deskArea(), name: name.value, author: author.value, wallpaper: wall, copies });
    ok.disabled = false;
    if (!out.ok) {
      error.textContent = tr("Couldn’t share it: ", "No se pudo compartir: ") + out.error;
      error.hidden = false;
    } else if (out.file && ok.isConnected) closeSheet?.();
  });
  const n = state.copies.length;
  paint();
  openSheet("wide", tr("Share your desktop", "Compartir tu escritorio"), view, el("div", { class: "sheet-side" },
    el("h2", { text: tr("Share your desktop", "Compartir tu escritorio") }), name, author,
    listOf(tr("Included", "Se lleva"), "", n === 1 ? tr("Your widget, in its place", "Tu widget, en su sitio") : tr(`Your ${n} widgets, in their place`, `Tus ${n} widgets, en su sitio`), tr("Their backgrounds and colors", "Sus fondos y colores")),
    wallRow,
    listOf(tr("Never included", "Nunca se lleva"), "no", tr("What you wrote in your notes", "Lo que escribiste en tus notas"), tr("The city or time zone you chose", "La ciudad o la zona horaria que elegiste"), tr("Your apps and files", "Tus apps y archivos")),
    el("div", { class: "sheet-help", text: tr("It’s saved to a file, with the widgets inside. Nothing is published.", "Se guarda en un archivo, con los widgets dentro. No se publica en ningún sitio.") }),
    error,
    el("div", { class: "modal-buttons" }, el("button", { class: "btn", text: tr("Cancel", "Cancelar"), onclick: () => closeSheet() }), ok)));
  name.focus();
  const f = await deskAsk("fondo");
  if (wallRow.isConnected) setWall(!!f.still);
}

// --- Recibir ----------------------------------------------------------------------------------

async function openDesk(file) {
  if (dk.busy) return;
  dk.busy = true;
  $("desk-open").disabled = true;
  const r = await deskAsk("abrir", { ...deskArea(), file });
  dk.busy = false;
  $("desk-open").disabled = false;
  if (!r.ok) {
    openSheet("", tr("This desktop can’t be opened", "Este escritorio no se puede abrir"), el("h2", { text: tr("This desktop can’t be opened", "Este escritorio no se puede abrir") }), el("p", { text: r.error }),
      el("div", { class: "modal-buttons" }, el("button", { class: "btn", id: "desk-bad-ok", text: tr("Close", "Cerrar"), onclick: () => closeSheet() })));
    $("desk-bad-ok").focus();
    return;
  }
  if (r.name) showReceived(r);
}

function showReceived(r) {
  const wallOk = r.wallpaper && r.can_wallpaper;
  const turn = Date.now();
  const v = { theirs: true, now: false, skip: new Set(), busy: false, error: null };
  const net = r.widgets.filter((w) => w.network.length);
  const view = el("div", { class: "sheet-view" }), side = el("div", { class: "sheet-side" });
  const pick = (id, label, on, set) => el("button", { id, text: label, "aria-pressed": on ? "true" : "false", onclick: () => { set(); paint(); $(id)?.focus(); } });
  const items = () => r.copies.filter((c) => !v.skip.has(c.widget)).map((c) => {
    const w = r.widgets.find((x) => x.id === c.widget);
    const color = v.theirs ? r.color : r.mine_color;
    return { ...c, src: `escritorios/w/${w.dir}.png?panel=${lookOf(v.theirs ? c.theirs : c.mine)}&accent=${color.slice(1)}&t=${turn}` };
  });
  const take = async () => {
    v.busy = true;
    v.error = null;
    paint();
    const before = state.desks.find((d) => d.active)?.id ?? null, known = state.desks.map((d) => d.id);
    const hosts = net.filter((w) => !v.skip.has(w.id)).flatMap((w) => w.network);
    const out = await deskAsk("usar", { ...deskArea(), skip: [...v.skip], hosts, wallpaper: v.theirs && wallOk, adapt: !v.theirs });
    if (!out.ok) {
      v.busy = false;
      v.error = out.error;
      return paint();
    }
    dk.used = { id: out.id, name: r.name, before, known, fresh: r.widgets.filter((w) => !w.have || !copiesOf(w.id).length).map((w) => w.id) };
    delete $("desk-news").dataset.id;
    closeSheet?.();
    send({ cmd: "desk-use", id: out.id });
    go("escritorio");
    document.querySelector(".main").scrollTop = 0;
  };
  const paint = () => {
    const left = r.widgets.length - v.skip.size;
    view.replaceChildren(v.now ? deskView(nowItems(), dk.wall) : deskView(items(), v.theirs && wallOk ? "escritorios/recibido.jpg?t=" + turn : dk.wall),
      el("div", { class: "segmented", role: "group", "aria-label": tr("Compare", "Comparar") },
        pick("see-new", tr("How it will look", "Así quedará"), !v.now, () => { v.now = false; }),
        pick("see-now", tr("How it is now", "Como lo tienes"), v.now, () => { v.now = true; })));
    const why = v.theirs
      ? r.wallpaper && !r.can_wallpaper ? tr("Your wallpaper moves or changes by itself, so it stays.", "Tu fondo se mueve o cambia solo, así que se queda.") : r.author ? tr(`Just as ${r.author} made it.`, `Tal como lo preparó ${r.author}.`) : tr("Just as it was made.", "Tal como se preparó.")
      : tr("The widgets take the colors of your wallpaper.", "Los widgets toman los colores de tu fondo.");
    side.replaceChildren(
      el("div", {}, el("h2", { text: r.name, title: r.name }), r.author ? el("p", { text: tr("by ", "de ") + r.author }) : "",
        el("div", { class: "seals" }, el("span", { class: "tag-pill " + (net.length > v.skip.size ? "net" : "basic"), text: net.length > v.skip.size ? tr("Connected", "Conectado") : tr("Basic", "Básico") }), tr("Unreviewed file", "Archivo sin revisar"))),
      el("div", {}, el("div", { class: "sheet-label", text: wallOk ? tr("Wallpaper", "Fondo de pantalla") : tr("Colors", "Colores") }),
        el("div", { class: "segmented", role: "group", "aria-label": wallOk ? tr("Wallpaper", "Fondo de pantalla") : tr("Colors", "Colores") },
          pick("wall-theirs", wallOk ? tr("Theirs", "El suyo") : tr("Theirs", "Los suyos"), v.theirs, () => { v.theirs = true; v.now = false; }),
          pick("wall-mine", wallOk ? tr("Mine", "El mío") : tr("My wallpaper’s", "Los de mi fondo"), !v.theirs, () => { v.theirs = false; v.now = false; })),
        el("div", { class: "sheet-help", text: why })),
      net.length ? el("div", { class: "net-box" }, el("div", { class: "sheet-label", text: tr("Connects to the internet", "Se conecta a internet") }),
        ...net.map((w) => el("div", { class: "sheet-row" }, el("span", {}, w.name, el("small", { text: w.network.join(", ") })),
          switchBox("net-" + w.dir, tr(`Include ${w.name}`, `Incluir ${w.name}`), !v.skip.has(w.id), (on) => { if (on) v.skip.delete(w.id); else v.skip.add(w.id); v.now = false; paint(); $("net-" + w.dir)?.focus(); })))) : "",
      el("ul", { class: "ticks" }, el("li", { text: tr("No widget can run programs", "Ningún widget puede ejecutar programas") }), el("li", { text: tr("Your current desktop is saved", "Tu escritorio de ahora se guarda") })),
      v.error ? el("div", { class: "card-error", role: "alert", text: v.error }) : "",
      el("div", { class: "modal-buttons" }, el("button", { class: "btn", text: tr("Cancel", "Cancelar"), disabled: v.busy, onclick: () => closeSheet() }),
        el("button", { class: "btn primary", id: "desk-take", text: v.busy ? tr("Setting up…", "Preparando…") : tr("Use this desktop", "Usar este escritorio"), disabled: v.busy || left < 1, onclick: take })));
  };
  paint();
  openSheet("wide", r.name, view, side);
  $("desk-take").focus();
}

// --- Arranque ---------------------------------------------------------------------------------

{
  // Un archivo abierto con Harusaka puede llegar antes que el estado.
  const { focus, state: onState } = window.hk;
  let waiting = null;
  window.hk.focus = function (f) {
    if (!f.desk) return focus.call(this, f);
    go("escritorio");
    if (state) openDesk(f.desk);
    else waiting = f.desk;
  };
  window.hk.state = function (...args) {
    onState.apply(this, args);
    if (waiting && state) { const file = waiting; waiting = null; openDesk(file); }
  };
}
window.addEventListener("DOMContentLoaded", () => {
  $("desk-open").addEventListener("click", () => openDesk());
  $("desk-share").addEventListener("click", shareDesk);
});
window.addEventListener("focus", () => {
  dk.wallTurn = (dk.wallTurn ?? 0) + 1;
  if (state && !offline && page() === "escritorio") showWallpaper($("desk"));
});
