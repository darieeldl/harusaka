//! Escritorio: qué copias hay de cada widget y dónde está cada una.
//!
//! Se guarda en `escritorio.json`, dentro de la carpeta de widgets (los
//! archivos sueltos no son widgets):
//!
//! ```json
//! {"bloqueado": true, "copias": [{"widget": "clock", "x": 1650, "y": 40}, {"widget": "clock"}]}
//! ```
//!
//! `widget` es el nombre de la carpeta del widget; `x` e `y`, la esquina
//! superior izquierda en píxeles de pantalla, con la escala `escala` (1 =
//! 100 %). Si al cargar la escala es otra, las posiciones se multiplican por
//! la proporción: los widgets crecen y la distribución se mantiene. Sin
//! `escala` (archivos de antes), la actual. Una copia sin posición (nunca
//! movida) se apila sola a la derecha, como antes de existir este archivo.
//! `bloqueado` (opcional) impide mover los widgets arrastrándolos.
//! `ajustes` (opcional) son los ajustes de esa copia (ver `settings`), p. ej.
//! `{"city": {"name": "Lima", "lat": -12.0464, "lon": -77.0428}, "units": "metric"}`.
//! `atajos` (opcional) son los atajos de teclado que el usuario eligió para
//! los widgets de acción, por carpeta: `{"search": "Ctrl+Alt+K"}`. Se validan
//! al usarlos; sin uno, vale el `action.hotkey` del widget.
//! `versiones` (opcional): `false` apaga la búsqueda diaria de versiones nuevas
//! de Harusaka (ver `update`).
//! `fondo` (opcional, en cada copia): cuánto se ve el panel del widget, de 0
//! (solo el contenido) a 100 (el panel entero, como sin el ajuste).
//! `tono` (opcional, en cada copia): `"claro"` para el panel claro con el texto
//! oscuro; sin él, el oscuro de siempre.
//! `fondo_igual` (opcional): `true` si cambiar el fondo (o el tono) de una copia
//! lo cambia en todas («Sincronizar» en Studio).
//! `nota` (opcional, en las copias de un widget de notas): el número de su nota,
//! que se guarda en `nota-<número>.txt`, en esta misma carpeta (ver `note`).
//! `color` (opcional): el color de Harusaka, `"#RRGGBB"` (ver `view::accent`);
//! sin él, el de por defecto.
//! `buscador` (opcional): el estilo del buscador, `"cuadricula"` o `"mixto"`
//! (ver `search::Look`); sin él, la lista.
//! `animaciones` (opcional): `false` deja quietas las imágenes animadas.
//! `escritorio` (opcional): cuál de los guardados es este (ver `desks`).
//! `fuera` (opcional): carpetas de widgets instalados que se quitaron de este
//! escritorio, para no tomarlos por recién instalados.

use std::path::Path;

use serde_json::{Map, Value, json};
use windows::Win32::Foundation::RECT;

use crate::library::MAX_WIDGETS;
use crate::search::Look;

/// Lo que guarda el archivo.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Saved {
    /// Los widgets no se mueven al arrastrarlos.
    pub locked: bool,
    pub copies: Vec<Placement>,
    /// Atajos elegidos por el usuario (`"atajos"`), por carpeta del widget.
    pub hotkeys: Map<String, Value>,
    /// Escala con la que se guardaron las posiciones (`"escala"`).
    pub scale: Option<f32>,
    /// No buscar versiones nuevas solo (`"versiones": false`).
    pub no_updates: bool,
    /// El fondo de todas las copias cambia a la vez (`"fondo_igual"`).
    pub same_opacity: bool,
    /// El color de Harusaka (`"color"`, 0xRRGGBB), si se eligió uno.
    pub color: Option<u32>,
    /// El estilo del buscador (`"buscador"`).
    pub search_look: Look,
    /// Las imágenes animadas, quietas (`"animaciones": false`).
    pub still: bool,
    /// Cuál de los guardados es (`"escritorio"`, ver `desks`).
    pub active: Option<String>,
    /// Widgets apartados de este escritorio (`"fuera"`).
    pub parked: Vec<String>,
    /// Su nombre (`"nombre"`): solo en los guardados.
    pub name: Option<String>,
}

/// Lo que se guarda aparte de las copias, los atajos y la escala.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Prefs {
    pub locked: bool,
    pub no_updates: bool,
    pub same_opacity: bool,
    /// El color de Harusaka; no se escribe si es el de por defecto.
    pub color: u32,
    /// El estilo del buscador; no se escribe si es la lista.
    pub search_look: Look,
    pub still: bool,
}

/// Un color `"#RRGGBB"` (de un archivo o de Studio) como 0xRRGGBB.
pub fn parse_color(s: &str) -> Option<u32> {
    let hex = s.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(hex, 16).ok()
}

/// 0xRRGGBB como `"#RRGGBB"`.
pub fn color_text(rgb: u32) -> String {
    format!("#{:06X}", rgb & 0xFF_FFFF)
}

impl Saved {
    /// Pasa las posiciones a la escala `to`, si se guardaron con otra: `at`
    /// recibe el widget, la posición y la proporción (`to / guardada`) y da
    /// la posición nueva (ver `rescale_axis`).
    pub fn rescale(&mut self, to: f32, mut at: impl FnMut(&str, (i32, i32), f32) -> (i32, i32)) {
        let Some(from) = self.scale.filter(|&f| (f - to).abs() > 0.001) else {
            return;
        };
        let k = to / from;
        for c in &mut self.copies {
            c.pos = c.pos.map(|p| at(&c.widget, p, k));
        }
        self.scale = Some(to);
    }
}

/// Una coordenada (`pos`, de un widget que medía `size` y pasa a medir
/// `size * k`) en la escala nueva, dentro de la pantalla `lo..hi`. Se ancla al
/// borde más cercano: la distancia a ese borde se multiplica por `k`. Así un
/// widget pegado a la derecha sigue pegado a la derecha, y no se sale de la
/// pantalla al crecer. Se convierte siempre desde la escala guardada, nunca
/// desde una ya convertida: así volver a la escala de antes deja cada widget
/// exactamente donde estaba.
pub fn rescale_axis(pos: i32, size: i32, k: f32, lo: i32, hi: i32) -> i32 {
    let scaled = |d: i32| (d as f32 * k).round() as i32;
    let new_size = scaled(size);
    let center = pos + size / 2;
    let pos = if center - lo <= hi - center {
        lo + scaled(pos - lo)
    } else {
        hi - new_size - scaled(hi - (pos + size))
    };
    // Dentro de la pantalla, si cabe.
    pos.min(hi - new_size).max(lo)
}

/// Nombre del archivo, dentro de la carpeta de widgets.
pub const FILE: &str = "escritorio.json";
/// Un archivo mayor no es nuestro (32 copias caben en unos 2 KB).
const MAX_FILE_BYTES: u64 = 64 * 1024;

/// El panel entero: el valor de `fondo` si no está.
pub const OPAQUE: u8 = 100;

/// El aspecto del panel de una copia: lo que cambia en todas a la vez con
/// «Sincronizar».
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Face {
    /// Cuánto se ve el panel (`"fondo"`), de 0 a [`OPAQUE`].
    pub opacity: u8,
    /// Panel claro con el texto oscuro (`"tono": "claro"`). Con un color
    /// liso lo decide el color (ver [`Face::set_solid`]).
    pub light: bool,
    /// Color liso del panel, 0xRRGGBB (`"panel": "#RRGGBB"`), en vez del
    /// cristal.
    pub solid: Option<u32>,
    /// Con un color liso, el degradado que empieza en él (`"degradado"`).
    pub fade: Option<Fade>,
}

/// Un degradado: en qué color acaba, 0xRRGGBB, y hacia dónde.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fade {
    pub to: u32,
    pub toward: Toward,
}

/// Hacia dónde va un degradado: en recto, `x` e `y` de -1 a 1 (a la derecha y
/// hacia abajo), o en círculo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Toward {
    Side(i8, i8),
    /// Del centro al borde.
    Out,
    /// Del borde al centro.
    In,
}

/// Sus nombres en `escritorio.json` y en las órdenes de Studio.
const TOWARD: [(&str, Toward); 10] = [
    ("abajo", Toward::Side(0, 1)),
    ("arriba", Toward::Side(0, -1)),
    ("derecha", Toward::Side(1, 0)),
    ("izquierda", Toward::Side(-1, 0)),
    ("abajo-derecha", Toward::Side(1, 1)),
    ("abajo-izquierda", Toward::Side(-1, 1)),
    ("arriba-derecha", Toward::Side(1, -1)),
    ("arriba-izquierda", Toward::Side(-1, -1)),
    ("afuera", Toward::Out),
    ("adentro", Toward::In),
];

impl Fade {
    /// `{"hasta": "#RRGGBB", "hacia": "abajo"}`.
    pub fn parse(v: &Value) -> Option<Self> {
        let name = v.get("hacia")?.as_str()?;
        Some(Self {
            to: parse_color(v.get("hasta")?.as_str()?)?,
            toward: TOWARD.iter().find(|(n, _)| *n == name)?.1,
        })
    }

    pub fn to_json(self) -> Value {
        let name = TOWARD.iter().find(|(_, t)| *t == self.toward);
        json!({ "hasta": color_text(self.to), "hacia": name.map(|(n, _)| n) })
    }
}

impl Face {
    /// El cristal, claro u oscuro.
    pub fn set_glass(&mut self, light: bool) {
        self.light = light;
        self.solid = None;
        self.fade = None;
    }

    /// Un color liso, o el degradado que empieza en él, con el texto que
    /// mejor se lea encima.
    pub fn set_solid(&mut self, rgb: u32, fade: Option<Fade>) {
        let shown = crate::view::fade_ends(rgb, fade.map_or(rgb, |f| f.to));
        self.light = crate::view::dark_text_on(shown[0]);
        self.solid = Some(rgb);
        self.fade = fade;
    }
}

impl Default for Face {
    fn default() -> Self {
        Self {
            opacity: OPAQUE,
            light: false,
            solid: None,
            fade: None,
        }
    }
}

/// Un tono, por su nombre en `escritorio.json` y en las órdenes de Studio:
/// `true` si es el claro.
pub fn parse_tone(s: &str) -> Option<bool> {
    match s {
        "claro" => Some(true),
        "oscuro" => Some(false),
        _ => None,
    }
}

pub fn tone_name(light: bool) -> &'static str {
    if light { "claro" } else { "oscuro" }
}

/// Una copia de un widget en el escritorio.
#[derive(Clone, Debug, PartialEq)]
pub struct Placement {
    /// Carpeta del widget.
    pub widget: String,
    /// Esquina superior izquierda, o `None` si se apila sola.
    pub pos: Option<(i32, i32)>,
    /// Sus ajustes (`"ajustes"`), tal como están guardados: se validan al
    /// usarlos (ver `settings`). Vacío: los de por defecto.
    pub settings: Map<String, Value>,
    pub face: Face,
    /// El número de su nota (`"nota"`), si es un widget de notas.
    pub note: Option<u32>,
}

/// Un valor de `fondo` leído de un archivo o de Studio: de 0 a [`OPAQUE`].
pub fn opacity(v: &Value) -> Option<u8> {
    v.as_u64().filter(|&o| o <= OPAQUE as u64).map(|o| o as u8)
}

/// Lee el archivo. `Ok(None)` si no existe; las copias mal escritas se
/// ignoran una a una, y solo falla si el archivo entero no se puede usar.
pub fn read(path: &Path) -> Result<Option<Saved>, String> {
    let ctx = |e: String| format!("{}:\n{e}", path.display());
    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(ctx(e.to_string())),
    };
    if meta.len() > MAX_FILE_BYTES {
        return Err(ctx(crate::tr!(
            "it’s over the {} KB limit",
            "supera el límite de {} KB",
            MAX_FILE_BYTES / 1024
        )));
    }
    let src = std::fs::read_to_string(path).map_err(|e| ctx(e.to_string()))?;
    parse(&src).map(Some).map_err(ctx)
}

pub fn parse(src: &str) -> Result<Saved, String> {
    let v: Value = serde_json::from_str(src)
        .map_err(|e| crate::tr!("Invalid JSON: {e}", "JSON no válido: {e}"))?;
    let list = v
        .get("copias")
        .and_then(Value::as_array)
        .ok_or(crate::lang::t(
            "the “copias” list is missing",
            "falta la lista «copias»",
        ))?;
    let locked = v.get("bloqueado").and_then(Value::as_bool).unwrap_or(false);
    let coord = |c: &Value, k: &str| c.get(k)?.as_i64()?.try_into().ok();
    let copies = list
        .iter()
        .filter_map(|c| {
            let widget = c.get("widget")?.as_str()?;
            if widget.is_empty() {
                return None;
            }
            let pos = coord(c, "x").zip(coord(c, "y"));
            let settings = c
                .get("ajustes")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            let name = |k: &str| c.get(k).and_then(Value::as_str);
            let mut face = Face {
                opacity: c.get("fondo").and_then(opacity).unwrap_or(OPAQUE),
                light: name("tono").and_then(parse_tone).unwrap_or(false),
                solid: None,
                fade: None,
            };
            if let Some(rgb) = name("panel").and_then(parse_color) {
                face.set_solid(rgb, c.get("degradado").and_then(Fade::parse));
            }
            Some(Placement {
                widget: widget.to_owned(),
                pos,
                settings,
                face,
                note: c
                    .get("nota")
                    .and_then(Value::as_u64)
                    .and_then(|n| u32::try_from(n).ok())
                    .filter(|&n| n > 0),
            })
        })
        .take(MAX_WIDGETS)
        .collect();
    let hotkeys = v
        .get("atajos")
        .and_then(Value::as_object)
        .map(|m| {
            m.iter()
                .filter(|(k, v)| !k.is_empty() && v.is_string())
                .take(MAX_WIDGETS)
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect()
        })
        .unwrap_or_default();
    let no_updates = v.get("versiones").and_then(Value::as_bool) == Some(false);
    let still = v.get("animaciones").and_then(Value::as_bool) == Some(false);
    let same_opacity = v.get("fondo_igual").and_then(Value::as_bool) == Some(true);
    let color = v.get("color").and_then(Value::as_str).and_then(parse_color);
    let search_look = v
        .get("buscador")
        .and_then(Value::as_str)
        .and_then(Look::parse)
        .unwrap_or_default();
    let scale = v
        .get("escala")
        .and_then(Value::as_f64)
        .filter(|s| (0.5..=5.0).contains(s))
        .map(|s| s as f32);
    let active = v
        .get("escritorio")
        .and_then(Value::as_str)
        .filter(|id| crate::desks::valid_id(id))
        .map(str::to_owned);
    let parked = v
        .get("fuera")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .take(MAX_WIDGETS)
        .map(str::to_owned)
        .collect();
    let name = v
        .get("nombre")
        .and_then(Value::as_str)
        .and_then(crate::desks::clean_name);
    Ok(Saved {
        locked,
        copies,
        hotkeys,
        scale,
        no_updates,
        same_opacity,
        color,
        search_look,
        still,
        active,
        parked,
        name,
    })
}

/// El contenido del archivo.
pub fn doc(copies: &[Placement], hotkeys: &Map<String, Value>, scale: f32, prefs: Prefs) -> Value {
    let list: Vec<Value> = copies
        .iter()
        .map(|c| {
            let mut o = json!({ "widget": c.widget });
            if let Some((x, y)) = c.pos {
                o["x"] = json!(x);
                o["y"] = json!(y);
            }
            if !c.settings.is_empty() {
                o["ajustes"] = Value::Object(c.settings.clone());
            }
            if c.face.opacity != OPAQUE {
                o["fondo"] = json!(c.face.opacity);
            }
            if let Some(rgb) = c.face.solid {
                o["panel"] = json!(color_text(rgb));
                if let Some(fade) = c.face.fade {
                    o["degradado"] = fade.to_json();
                }
            } else if c.face.light {
                o["tono"] = json!(tone_name(true));
            }
            if let Some(n) = c.note {
                o["nota"] = json!(n);
            }
            o
        })
        .collect();
    // `bloqueado`, `atajos`, `versiones`, `fondo`, `tono`, `panel`, `degradado`, `fondo_igual`,
    // `color`, `buscador` y `animaciones` solo se escriben si hacen falta: sin ellos, el
    // archivo es igual que antes.
    let mut doc = json!({ "copias": list, "escala": (scale * 100.0).round() / 100.0 });
    if prefs.locked {
        doc["bloqueado"] = json!(true);
    }
    if !hotkeys.is_empty() {
        doc["atajos"] = Value::Object(hotkeys.clone());
    }
    if prefs.no_updates {
        doc["versiones"] = json!(false);
    }
    if prefs.same_opacity {
        doc["fondo_igual"] = json!(true);
    }
    if prefs.color != crate::view::DEFAULT_ACCENT {
        doc["color"] = json!(color_text(prefs.color));
    }
    if prefs.search_look != Look::List {
        doc["buscador"] = json!(prefs.search_look.name());
    }
    if prefs.still {
        doc["animaciones"] = json!(false);
    }
    doc
}

/// Escribe el archivo entero. Primero a un temporal y luego se renombra:
/// un corte a mitad no deja un archivo a medias.
pub fn write_doc(path: &Path, doc: &Value) -> std::io::Result<()> {
    let text = serde_json::to_string_pretty(doc)?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

/// Copias que se colocan: las guardadas de los widgets que existen, en su
/// orden, y una más (sin posición) por cada widget que no tenga ninguna, que
/// es uno recién instalado: quitar la última copia desinstala el widget. Sin
/// archivo, una copia de cada widget, como antes. Como mucho `MAX_WIDGETS`.
///
/// `widgets` son las carpetas de los widgets de escritorio, en el orden de
/// la carpeta (también los que no se pudieron leer: sus copias se conservan
/// para cuando se arreglen).
pub fn plan(saved: Option<&[Placement]>, widgets: &[&str]) -> Vec<Placement> {
    let mut out: Vec<Placement> = saved
        .unwrap_or_default()
        .iter()
        .filter(|c| widgets.contains(&c.widget.as_str()))
        .cloned()
        .collect();
    for w in widgets {
        if !out.iter().any(|c| c.widget == *w) {
            out.push(Placement {
                widget: (*w).to_owned(),
                pos: None,
                settings: Map::new(),
                face: Face::default(),
                note: None,
            });
        }
    }
    out.truncate(MAX_WIDGETS);
    out
}

/// Con «Sincronizar» (`fondo_igual`): todas las copias con el fondo y el tono de
/// la primera. Hace falta tras [`plan`], que da el panel de siempre a las copias de
/// widgets recién instalados. `true` si cambió alguna.
pub fn even_faces(copies: &mut [Placement]) -> bool {
    let Some(first) = copies.first().map(|c| c.face) else {
        return false;
    };
    let mut changed = false;
    for c in copies.iter_mut().filter(|c| c.face != first) {
        c.face = first;
        changed = true;
    }
    changed
}

/// Cuánto hay que mover (dx, dy) la ventana `r` que se arrastra para pegarla
/// a lo que tenga a menos de `reach` píxeles, en cada eje por separado: los
/// bordes del área de trabajo `work` (pegada o a `margin`, como la pila) y
/// los de las otras ventanas (alineada con ellas o a `gap`, solo si están a
/// su lado en el otro eje). Gana el borde más cercano; sin ninguno, 0.
pub fn snap(r: RECT, work: RECT, others: &[RECT], margin: i32, gap: i32, reach: i32) -> (i32, i32) {
    // Cada candidato: (borde de `r` que se pega, posición a la que se pega).
    let mut xs = vec![
        (r.left, work.left),
        (r.left, work.left + margin),
        (r.right, work.right),
        (r.right, work.right - margin),
    ];
    let mut ys = vec![
        (r.top, work.top),
        (r.top, work.top + margin),
        (r.bottom, work.bottom),
        (r.bottom, work.bottom - margin),
    ];
    // Dos tramos están «al lado» si se solapan o los separa poco más que `gap`.
    let near = |a0: i32, a1: i32, b0: i32, b1: i32| a0 < b1 + gap + reach && b0 < a1 + gap + reach;
    for o in others {
        if near(r.top, r.bottom, o.top, o.bottom) {
            xs.extend([
                (r.left, o.left),
                (r.right, o.right),
                (r.left, o.right + gap),
                (r.right, o.left - gap),
            ]);
        }
        if near(r.left, r.right, o.left, o.right) {
            ys.extend([
                (r.top, o.top),
                (r.bottom, o.bottom),
                (r.top, o.bottom + gap),
                (r.bottom, o.top - gap),
            ]);
        }
    }
    let best = |cands: &[(i32, i32)]| {
        cands
            .iter()
            .map(|&(edge, to)| to - edge)
            .filter(|d| d.abs() <= reach)
            .min_by_key(|d| d.abs())
            .unwrap_or(0)
    };
    (best(&xs), best(&ys))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(widget: &str, pos: Option<(i32, i32)>) -> Placement {
        Placement {
            widget: widget.into(),
            pos,
            settings: Map::new(),
            face: Face::default(),
            note: None,
        }
    }

    #[test]
    fn parses_and_skips_bad_entries() {
        let src = r#"{"copias": [
            {"widget": "clock", "x": 10, "y": -20},
            {"widget": "clock"},
            {"widget": "system", "x": 5},
            {"widget": ""},
            {"x": 1, "y": 2},
            {"widget": "big", "x": 99999999999, "y": 0},
            "texto"
        ]}"#;
        let saved = parse(src).unwrap();
        assert!(!saved.locked);
        assert_eq!(
            saved.copies,
            [
                p("clock", Some((10, -20))),
                p("clock", None),
                p("system", None),
                p("big", None),
            ]
        );
        assert!(
            parse(r#"{"bloqueado": true, "copias": []}"#)
                .unwrap()
                .locked
        );
        assert!(
            !parse(r#"{"bloqueado": "sí", "copias": []}"#)
                .unwrap()
                .locked
        );
        // Los atajos que no son texto se ignoran.
        let saved = parse(r#"{"copias": [], "atajos": {"search": "Alt+Space", "x": 3}}"#).unwrap();
        assert_eq!(saved.hotkeys.len(), 1);
        assert!(parse("{}").is_err());
        assert!(parse("no es json").is_err());
    }

    #[test]
    fn caps_copies() {
        let many: Vec<Value> = (0..40).map(|_| json!({ "widget": "clock" })).collect();
        let src = json!({ "copias": many }).to_string();
        assert_eq!(parse(&src).unwrap().copies.len(), MAX_WIDGETS);
    }

    fn rect(x: i32, y: i32, w: i32, h: i32) -> RECT {
        RECT {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        }
    }

    #[test]
    fn snaps_to_edges_and_widgets() {
        let work = rect(0, 0, 1920, 1040);
        let s = |r: RECT, others: &[RECT]| snap(r, work, others, 24, 16, 10);
        // Lejos de todo: no se mueve.
        assert_eq!(s(rect(500, 500, 200, 100), &[]), (0, 0));
        // Cerca del margen izquierdo y del borde superior.
        assert_eq!(s(rect(30, 4, 200, 100), &[]), (-6, -4));
        // Cerca del margen derecho (1920 - 24 = 1896) y del inferior.
        assert_eq!(s(rect(1690, 920, 200, 100), &[]), (6, -4));
        // Debajo de otra ventana: a 16 px de ella y alineada a su izquierda.
        let other = rect(1000, 100, 300, 150);
        assert_eq!(s(rect(1004, 270, 200, 100), &[other]), (-4, -4));
        // A su derecha, a 16 px, con los bordes superiores alineados.
        assert_eq!(s(rect(1320, 95, 200, 100), &[other]), (-4, 5));
        // Lejos en el otro eje: no se alinea con ella.
        assert_eq!(s(rect(1004, 700, 200, 100), &[other]), (0, 0));
        // Gana el borde más cercano: el margen derecho (+2) frente a los
        // 16 px de la otra ventana (+6).
        assert_eq!(s(rect(1310, 100, 584, 100), &[other]), (2, 0));
    }

    #[test]
    fn plans_copies() {
        // Sin archivo: una por widget, apiladas.
        assert_eq!(
            plan(None, &["clock", "system"]),
            [p("clock", None), p("system", None)]
        );
        let saved = [
            p("system", Some((1, 2))),
            p("gone", Some((3, 4))),
            p("system", None),
        ];
        // Se conservan las guardadas en su orden, se descartan las de
        // widgets que ya no están y se añade una por cada widget nuevo.
        assert_eq!(
            plan(Some(&saved), &["clock", "system"]),
            [
                p("system", Some((1, 2))),
                p("system", None),
                p("clock", None)
            ]
        );
        let full: Vec<Placement> = (0..MAX_WIDGETS).map(|_| p("clock", None)).collect();
        assert_eq!(plan(Some(&full), &["clock", "new"]).len(), MAX_WIDGETS);
    }

    #[test]
    fn new_copies_follow_synced_opacity() {
        let mut clock = p("clock", Some((1, 2)));
        clock.face = Face {
            opacity: 40,
            light: true,
            solid: None,
            fade: None,
        };
        let mut desk = plan(Some(&[clock]), &["clock", "nuevo"]);
        assert_eq!(desk[1].face, Face::default());
        assert!(even_faces(&mut desk));
        assert_eq!(desk[1].face, desk[0].face);
        assert!(!even_faces(&mut desk));
        assert!(!even_faces(&mut []));
    }

    #[test]
    fn reads_colors() {
        assert_eq!(parse_color("#E0709A"), Some(0xE0709A));
        assert_eq!(parse_color("#4db2ec"), Some(0x4DB2EC));
        for bad in [
            "E0709A", "#E0709", "#E0709AA", "#GG0000", "#+12345", "", "#",
        ] {
            assert_eq!(parse_color(bad), None, "{bad}");
        }
        assert_eq!(color_text(0x0A0B0C), "#0A0B0C");
        let saved = parse(r##"{"copias": [], "color": "#9B8CF2"}"##).unwrap();
        assert_eq!(saved.color, Some(0x9B8CF2));
        assert_eq!(
            parse(r#"{"copias": [], "color": "rojo"}"#).unwrap().color,
            None
        );
    }

    #[test]
    fn reads_tones_and_notes() {
        let saved = parse(
            r#"{"copias": [
                {"widget": "a", "tono": "claro", "nota": 3}, {"widget": "b", "tono": "oscuro", "nota": 0},
                {"widget": "c", "tono": "verde", "nota": -1}, {"widget": "d", "tono": 1, "nota": "2"},
                {"widget": "e", "nota": 99999999999}
            ]}"#,
        )
        .unwrap();
        let got: Vec<(bool, Option<u32>)> = saved
            .copies
            .iter()
            .map(|c| (c.face.light, c.note))
            .collect();
        assert_eq!(got[0], (true, Some(3)));
        assert!(got[1..].iter().all(|g| *g == (false, None)), "{got:?}");
    }

    /// Un color liso manda sobre el tono, y el texto sale del color.
    #[test]
    fn reads_solid_panels() {
        let saved = parse(
            r##"{"copias": [
                {"widget": "a", "panel": "#F6D3DF", "fondo": 80}, {"widget": "b", "panel": "#1f2a44", "tono": "claro"},
                {"widget": "c", "panel": "rosa", "tono": "claro"}, {"widget": "d", "panel": 5}
            ]}"##,
        )
        .unwrap();
        let got: Vec<_> = saved
            .copies
            .iter()
            .map(|c| (c.face.solid, c.face.light, c.face.opacity))
            .collect();
        assert_eq!(
            got,
            [
                (Some(0xF6D3DF), true, 80),
                (Some(0x1F2A44), false, 100),
                (None, true, 100),
                (None, false, 100),
            ]
        );
    }

    /// Un degradado mal escrito deja el color liso.
    #[test]
    fn reads_fades() {
        let saved = parse(
            r##"{"copias": [
                {"widget": "a", "panel": "#1F2A44", "degradado": {"hasta": "#4a2b57", "hacia": "afuera"}},
                {"widget": "b", "panel": "#1F2A44", "degradado": {"hasta": "#4A2B57", "hacia": "lejos"}},
                {"widget": "c", "panel": "#1F2A44", "degradado": {"hacia": "abajo"}},
                {"widget": "d", "panel": "#1F2A44", "degradado": 3},
                {"widget": "e", "degradado": {"hasta": "#4A2B57", "hacia": "abajo"}}
            ]}"##,
        )
        .unwrap();
        let got: Vec<_> = saved
            .copies
            .iter()
            .map(|c| (c.face.solid, c.face.fade))
            .collect();
        let fade = Fade {
            to: 0x4A2B57,
            toward: Toward::Out,
        };
        assert_eq!(got[0], (Some(0x1F2A44), Some(fade)));
        assert!(got[1..4].iter().all(|g| *g == (Some(0x1F2A44), None)));
        assert_eq!(got[4], (None, None));
    }

    #[test]
    fn reads_opacity() {
        let saved = parse(
            r#"{"fondo_igual": true, "copias": [
                {"widget": "a", "fondo": 0}, {"widget": "b", "fondo": 60},
                {"widget": "c", "fondo": 101}, {"widget": "d", "fondo": -5},
                {"widget": "e", "fondo": 50.5}, {"widget": "f", "fondo": "40"},
                {"widget": "g"}
            ]}"#,
        )
        .unwrap();
        let got: Vec<u8> = saved.copies.iter().map(|c| c.face.opacity).collect();
        assert_eq!(got, [0, 60, 100, 100, 100, 100, 100]);
        assert!(saved.same_opacity);
        assert!(!parse(r#"{"copias": []}"#).unwrap().same_opacity);
    }

    #[test]
    fn writes_and_reads_back() {
        let dir = std::env::temp_dir().join(format!("harusaka-desk-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(FILE);
        assert_eq!(read(&path).unwrap(), None);
        let mut weather = p("weather", Some((1, 2)));
        weather.settings = serde_json::from_str(
            r#"{"city": {"name": "Lima", "lat": -12.0464, "lon": -77.0428}, "units": "imperial"}"#,
        )
        .unwrap();
        let mut clock = p("clock", Some((-5, 7)));
        clock.face.opacity = 0;
        clock.face.light = true;
        let mut system = p("system", None);
        system.face.opacity = 45;
        system.face.set_solid(0xF3EBDD, None);
        system.note = Some(7);
        let mut fades: Vec<_> = TOWARD
            .iter()
            .map(|&(_, toward)| {
                let mut c = p("clock", None);
                c.face.set_solid(
                    0x1F2A44,
                    Some(Fade {
                        to: 0x4A2B57,
                        toward,
                    }),
                );
                c
            })
            .collect();
        let mut copies = vec![clock, system, weather];
        copies.append(&mut fades);
        let hotkeys: Map<String, Value> =
            serde_json::from_str(r#"{"search": "Ctrl+Alt+K"}"#).unwrap();
        for (on, hotkeys) in [(false, Map::new()), (true, hotkeys)] {
            let prefs = Prefs {
                locked: on,
                no_updates: on,
                same_opacity: on,
                color: if on {
                    0x4DB2EC
                } else {
                    crate::view::DEFAULT_ACCENT
                },
                search_look: if on { Look::Mixed } else { Look::List },
                still: on,
            };
            write_doc(&path, &doc(&copies, &hotkeys, 1.25, prefs)).unwrap();
            let saved = read(&path).unwrap().unwrap();
            assert_eq!(saved.scale, Some(1.25));
            assert_eq!(saved.copies, copies);
            assert_eq!(saved.locked, on);
            assert_eq!(saved.hotkeys, hotkeys);
            assert_eq!(saved.no_updates, on);
            assert_eq!(saved.same_opacity, on);
            assert_eq!(saved.color, on.then_some(0x4DB2EC));
            assert_eq!(saved.search_look, prefs.search_look);
            assert_eq!(saved.still, on);
        }
        // Lo que está como siempre no se escribe.
        let prefs = Prefs {
            color: crate::view::DEFAULT_ACCENT,
            ..Prefs::default()
        };
        write_doc(&path, &doc(&[p("clock", None)], &Map::new(), 1.0, prefs)).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        for key in ["fondo", "tono", "panel", "nota", "color", "buscador"] {
            assert!(!text.contains(key), "{text}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn rescales_positions() {
        let mut s =
            parse(r#"{"copias": [{"widget": "clock", "x": 503, "y": 10}, {"widget": "clock"}]}"#)
                .unwrap();
        let prop = |_: &str, (x, y): (i32, i32), k: f32| {
            ((x as f32 * k).round() as i32, (y as f32 * k).round() as i32)
        };
        // Sin `escala` (archivo de antes): se queda como está.
        assert_eq!(s.scale, None);
        s.rescale(1.25, prop);
        assert_eq!(s.copies[0].pos, Some((503, 10)));
        // Guardado al 100 %, ahora al 125 %: la proporción la da `at`.
        s.scale = Some(1.0);
        s.rescale(1.25, prop);
        assert_eq!(
            (s.copies[0].pos, s.copies[1].pos, s.scale),
            (Some((629, 13)), None, Some(1.25))
        );
        // Y de vuelta.
        s.rescale(1.0, prop);
        assert_eq!(s.copies[0].pos, Some((503, 10)));
        // Una escala fuera de rango se ignora.
        assert_eq!(
            parse(r#"{"copias": [], "escala": 40}"#).unwrap().scale,
            None
        );
    }

    #[test]
    fn rescale_axis_keeps_the_nearest_edge() {
        // Pantalla de 1920, de 100 % a 150 %: el reloj (260 → 390) a la
        // izquierda se aleja del borde izquierdo en proporción.
        assert_eq!(rescale_axis(100, 260, 1.5, 0, 1920), 150);
        // Pegado a la derecha (10 px de margen): sigue pegado, sin salirse.
        let x = rescale_axis(1920 - 260 - 10, 260, 1.5, 0, 1920);
        assert_eq!(x + 390, 1920 - 15);
        // Otro monitor, a la derecha del principal.
        assert_eq!(rescale_axis(1920 + 40, 260, 1.25, 1920, 3840), 1920 + 50);
        // Ninguna posición se sale de la pantalla, ni a 200 %.
        for pos in (0..=1660).step_by(10) {
            for k in [1.25, 1.5, 2.0] {
                let x = rescale_axis(pos, 260, k, 0, 1920);
                let w = (260.0 * k) as i32;
                assert!(x >= 0 && x + w <= 1920, "{pos} a {k}: {x}");
            }
        }
    }
}
