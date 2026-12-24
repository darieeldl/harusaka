// Harusaka Studio: el mejiro, que acompaña. En el menú lateral saluda y cuenta
// cosas de Harusaka; en el editor se posa sobre el widget, celebra cuando se
// guarda, busca cuando algo falla y se duerme si nadie toca nada. Nunca hace
// falta para usar Studio, y se quita en Ajustes.
"use strict";

const TIPS = {
  side: [
    tr("Right-click a widget on your desktop to see its options.", "Haz clic derecho en un widget del escritorio para ver sus opciones."),
    tr("Hold Alt while you drag a widget and it won’t stick to anything.", "Mantén Alt al arrastrar un widget y no se pegará a nada."),
    tr("You can have the same widget several times, each with its own settings.", "Puedes tener el mismo widget varias veces, cada uno con sus ajustes."),
    tr("“Make my version” opens a copy of a widget for you to change.", "«Hacer mi versión» abre una copia del widget para que la cambies."),
    tr("Harusaka’s color is in Settings. You can choose your own.", "El color de Harusaka está en Ajustes. Puedes elegir el tuyo."),
    tr("Turn the wheel over a long note to read the rest.", "Gira la rueda sobre una nota larga para leer el resto."),
  ],
  editor: [
    tr("In Free, you can put text on top of a picture.", "En Libre puedes poner texto encima de una foto."),
    tr("Pictures can be round, a flower or a hexagon: look for “Shape”.", "Las imágenes pueden ser un círculo, una flor o un hexágono: busca «Forma»."),
    tr("Ctrl+Z undoes the last change, so try things.", "Ctrl+Z deshace el último cambio: prueba sin miedo."),
    tr("Too much for one widget? Turn on “Scroll with the wheel”.", "¿No cabe todo? Activa «Recorrer con la rueda»."),
    tr("In Free, the arrow keys move a piece pixel by pixel.", "En Libre, las flechas mueven una pieza de píxel en píxel."),
    tr("In “Code & AI”, your AI can make the widget for you.", "En «Código e IA», tu IA puede hacer el widget por ti."),
  ],
};
const SAY_MS = 9000;             // lo que dura un mensaje
const FIRST_TIP_MS = 25000;      // en el editor, cuándo sale el primer consejo
const NEXT_TIP_MS = 300000;      // y los demás, como mucho
const SLEEP_MS = 120000;         // sin tocar nada, se duerme
const PARTY_MS = 2500;
const PARTY_EVERY_MS = 60000;    // se guarda solo a cada cambio: no siempre celebra

const mj = { asleep: false, party: 0, partied: 0, sayTimer: 0, sleepTimer: 0, tipTimer: 0, greeted: false, place: null };

const mejiroOn = () => stored("mejiro") !== "no";

function hush() {
  clearTimeout(mj.sayTimer);
  $("mejiro-say").hidden = $("ed-mejiro-say").hidden = true;
}

function say(text) {
  hush();
  const editor = page() === "editor";
  const box = $(editor ? "ed-mejiro-say" : "mejiro-say");
  box.textContent = text;
  box.hidden = false;
  mj.sayTimer = setTimeout(hush, SAY_MS);
}

// El siguiente consejo de ese sitio, siguiendo donde se quedó la última vez.
function tip() {
  const where = page() === "editor" ? "editor" : "side", list = TIPS[where];
  const n = Number(stored("consejo-" + where)) || 0;
  store("consejo-" + where, String((n + 1) % list.length));
  say(list[n % list.length]);
}

function greeting() {
  const h = new Date().getHours();
  const hello = h < 6 || h >= 20 ? tr("Good evening!", "¡Buenas noches!") : h < 12 ? tr("Good morning!", "¡Buenos días!") : tr("Good afternoon!", "¡Buenas tardes!");
  return hello + " " + tr("Click me if you want a tip.", "Haz clic en mí si quieres un consejo.");
}

function pose(img, name) {
  const src = `mascota/${name}.svg`;
  if (img.getAttribute("src") !== src) img.setAttribute("src", src);
}

// El dibujo son 20 × 20 cuadros. Con la pantalla al 125 o 150 %, o en medio
// píxel, unos saldrían más anchos que otros: cada cuadro mide píxeles enteros
// y el dibujo empieza en uno. Devuelve lo que mide un cuadro.
function crisp(img, cell) {
  const d = devicePixelRatio, c = Math.round(cell * d) / d;
  img.style.width = img.style.height = c * 20 + "px";
  img.style.left = img.style.top = "0";
  const r = img.getBoundingClientRect(), off = (v) => Math.round(v * d) / d - v + "px";
  img.style.left = off(r.left);
  img.style.top = off(r.top);
  return c;
}

// Lo llaman `render`, `placeStage` y `setStatus`: solo cambia lo que toca.
function renderMejiro() {
  const now = page(), on = mejiroOn() && !offline && !!state;
  // Uno a la vez: si la página ya enseña al mejiro, el del menú no sale.
  const shown = [...document.querySelectorAll(".page .bird")].some((b) => b.checkVisibility());
  $("mejiro-box").hidden = !on || shown || now === "editor";
  $("ed-mejiro-box").hidden = !on || now !== "editor" || ed.sharing;
  if (mj.place !== now) {
    mj.place = now;
    hush();
    clearTimeout(mj.tipTimer);
    if (now === "editor" && on) mj.tipTimer = setTimeout(editorTip, FIRST_TIP_MS);
  }
  if (!$("mejiro-box").hidden) {
    pose($("mejiro-img"), mj.asleep ? "rama-duerme" : "rama");
    crisp($("mejiro-img"), 4);
    if (!mj.greeted) {
      mj.greeted = true;
      if (greeted()) say(greeting());
    }
  }
  if ($("ed-mejiro-box").hidden) return;
  const bad = $("ed-status").classList.contains("bad");
  pose($("ed-mejiro-img"), mj.party ? "celebra" : bad ? "busca" : mj.asleep ? "duerme" : "normal");
  // Posado arriba a la derecha del widget; si no hay sitio, en la esquina.
  const s = $("ed-stage").getBoundingClientRect(), c = $("ed-canvas").getBoundingClientRect();
  const perched = c.top - s.top > 124 && c.width > 100;
  const box = $("ed-mejiro-box");
  box.classList.toggle("in-corner", !perched);
  // En una ventana muy estrecha, la ayuda de abajo llega hasta la esquina: no cabe.
  if (!perched && $("ed-hint").textContent && $("ed-hint").getBoundingClientRect().right > s.right - 80) {
    box.hidden = true;
    return;
  }
  // Los pies están dos cuadros por encima del borde del dibujo.
  const cell = Math.round(3 * devicePixelRatio) / devicePixelRatio;
  Object.assign(box.style, perched
    ? { right: s.right - c.right + 24 + "px", bottom: s.bottom - c.top - 2 * cell + "px" }
    : { right: "16px", bottom: "16px" });
  crisp($("ed-mejiro-img"), 3);
}

function editorTip() {
  if (page() !== "editor") return;
  if (!mj.asleep && !ed.sharing && !cv.on && !$("ed-status").classList.contains("bad")) {
    tip();
    // Sin que nadie lo pida, no tapa el widget.
    if ($("ed-mejiro-say").getBoundingClientRect().left < $("ed-canvas").getBoundingClientRect().right && $("ed-mejiro-box").classList.contains("in-corner")) hush();
  }
  mj.tipTimer = setTimeout(editorTip, NEXT_TIP_MS);
}

// Se guardó algo nuevo.
function celebrate() {
  if (Date.now() - mj.partied < PARTY_EVERY_MS) return;
  mj.partied = Date.now();
  clearTimeout(mj.party);
  mj.party = setTimeout(() => { mj.party = 0; renderMejiro(); }, PARTY_MS);
  renderMejiro();
}

function wake() {
  clearTimeout(mj.sleepTimer);
  mj.sleepTimer = setTimeout(() => { mj.asleep = true; hush(); renderMejiro(); }, SLEEP_MS);
  if (!mj.asleep) return;
  mj.asleep = false;
  renderMejiro();
}

window.addEventListener("DOMContentLoaded", () => {
  for (const id of ["mejiro", "ed-mejiro"]) $(id).addEventListener("click", tip);
  $("mejiro-on").checked = mejiroOn();
  $("mejiro-on").addEventListener("change", (e) => {
    store("mejiro", e.target.checked ? "si" : "no");
    hush();
    renderMejiro();
  });
  for (const k of ["pointerdown", "keydown", "wheel"]) window.addEventListener(k, wake, { capture: true, passive: true });
  wake();
});
