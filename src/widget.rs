//! Modelo de un widget cargado desde `widget.json` (formato 1; ver
//! `docs/hwidget-v1.md`).
//!
//! La carga valida todo de una vez y resuelve las plantillas `{{fuente.campo}}`
//! a índices, de modo que en ejecución no se busca nada por nombre.

use crate::image::{Crop, SHAPES};
use std::path::Path;

use serde_json::Value;

use crate::settings::{self, Setting, Val};
use crate::{media, sys, time};

/// La versión del formato que lee este motor. También lee el 0, el borrador
/// anterior, con las mismas reglas.
pub const FORMAT: u64 = 1;
/// Lo que se añade a un error de algo que el formato no conoce: puede ser de
/// una versión más nueva.
const NEWER: &str = "si el widget es para una versión más nueva de Harusaka, actualiza Harusaka";
const NEWER_EN: &str = "if the widget is for a newer version of Harusaka, update Harusaka";

/// Límites que impone el motor, sea cual sea el widget.
pub const MAX_JSON_BYTES: u64 = 256 * 1024;
pub const MAX_ASSETS_BYTES: u64 = 2 * 1024 * 1024;
pub const MAX_NODES: usize = 256;
/// Alto mínimo de una columna que se recorre con la rueda.
const MIN_SCROLL_H: f64 = 24.0;
/// Profundidad máxima del árbol `ui` (la raíz es 1). `serde_json` además
/// corta el JSON a 128 niveles, así que el análisis no agota la pila.
pub const MAX_UI_DEPTH: usize = 16;
pub const MIN_SIZE: u32 = 40;
pub const MAX_SIZE: u32 = 1600;
/// Las fuentes que puede pedir un texto (`font`), por su nombre en el formato.
/// El orden es el índice en la tabla de familias del tema (`view::FAMILIES`).
pub const FONTS: [&str; 7] = [
    "bahnschrift",
    "palatino",
    "consolas",
    "ink-free",
    "segoe-script",
    "impact",
    "comic-sans",
];
/// Ancho mínimo de una pieza en `free`, en px lógicos.
const MIN_FREE_W: f64 = 16.0;
/// Tamaño de letra de un texto (`size`), en px lógicos.
const MIN_FONT: f64 = 8.0;
const MAX_FONT: f64 = 200.0;
/// Filas de un `list`, como máximo.
pub const MAX_LIST: usize = 20;
/// Longitud de la plantilla `action.web`.
pub const MAX_URL: usize = 512;
/// Caracteres del `placeholder` de `input`.
pub const MAX_PLACEHOLDER: usize = 120;
/// Longitud del `id`.
/// Idiomas de `translations` y textos de cada uno.
pub const MAX_LANGUAGES: usize = 32;
pub const MAX_TRANSLATIONS: usize = 200;
pub const MAX_ID: usize = 100;
/// Caracteres de `name`, `author` y `license`; de `description`; y de
/// `homepage`.
pub const MAX_NAME: usize = 64;
pub const MAX_DESCRIPTION: usize = 280;
pub const MAX_HOMEPAGE: usize = 512;
/// `http-json`: fuentes por widget, longitud de la URL, campos por fuente,
/// partes de una ruta, entradas de `map` y su longitud, dominios permitidos.
pub const MAX_HTTP_SOURCES: usize = 4;
pub const MAX_HTTP_URL: usize = 2048;
pub const MAX_HTTP_FIELDS: usize = 32;
pub const MAX_PATH_PARTS: usize = 16;
pub const MAX_MAP: usize = 64;
pub const MAX_MAP_TEXT: usize = 64;
pub const MAX_DOMAINS: usize = 16;
/// Decimales de `decimals`, como máximo.
pub const MAX_DECIMALS: u64 = 6;
/// Columnas de `grid`, como mucho.
pub const MAX_COLUMNS: u64 = 12;
/// Puntos de una `sparkline`: los últimos valores que guarda.
pub const MIN_POINTS: u64 = 10;
pub const MAX_POINTS: u64 = 120;
pub const DEFAULT_POINTS: usize = 30;
/// Alto de una `sparkline`, en DIP.
pub const MIN_SPARK_H: f64 = 16.0;
pub const MAX_SPARK_H: f64 = 128.0;
pub const DEFAULT_SPARK_H: f32 = 32.0;
/// Lado de la caja de `image`, en DIP.
pub const MIN_IMAGE: f64 = 8.0;
pub const MAX_IMAGE: f64 = 256.0;
/// Diámetro de `button`, en DIP. El mínimo, para poder acertar con el ratón.
pub const MIN_BUTTON: f64 = 24.0;
pub const MAX_BUTTON: f64 = 96.0;
pub const DEFAULT_BUTTON: f32 = 36.0;
/// Alto de `note`, en DIP.
pub const MIN_NOTE_H: f64 = 40.0;
pub const MAX_NOTE_H: f64 = 1200.0;
/// Ruta de una imagen (`assets/…`), como mucho.
const MAX_ASSET_PATH: usize = 200;
/// Reglas de un `color` con condiciones, como mucho.
pub const MAX_RULES: usize = 8;
/// Umbral de una regla de color, en valor absoluto.
const MAX_THRESHOLD: f64 = 1e9;

#[derive(Debug)]
pub struct Widget {
    /// Identificador único en notación de dominio invertido (ver [`valid_id`]).
    pub id: String,
    pub name: String,
    pub version: String,
    /// Para la galería y la instalación (opcionales): qué hace, quién lo hizo,
    /// con qué licencia (identificador SPDX, p. ej. `Apache-2.0`) y su página.
    pub description: Option<String>,
    pub author: Option<String>,
    pub license: Option<String>,
    pub homepage: Option<String>,
    pub w: f32,
    pub h: f32,
    pub surface: Surface,
    pub sources: Vec<Source>,
    /// Lo que cada copia puede ajustar (ver `settings`).
    pub settings: Vec<Setting>,
    /// Árbol en un vector; la raíz es el nodo 0.
    pub nodes: Vec<Node>,
    /// Color de cada nodo (`color`), con el mismo índice que `nodes`.
    pub paints: Vec<Paint>,
    /// Atajo de teclado. En los widgets de acción (buscador), que no van al
    /// escritorio, los hace aparecer encima; en uno con `note`, que sí va al
    /// escritorio, abre su nota (ver [`Widget::on_desktop`]).
    pub action: Option<Action>,
    /// Dominios a los que puede ir `http-json` (`permissions.network`), en
    /// minúsculas: `ejemplo.com` o `*.ejemplo.com` (cualquier subdominio).
    pub network: Vec<String>,
}

#[derive(Debug, PartialEq)]
pub struct Action {
    pub hotkey: Hotkey,
    /// Plantilla de búsqueda web con `{query}`, o `None` si no hay fila web.
    pub web: Option<String>,
}

/// Combinación de teclas para `RegisterHotKey`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hotkey {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    /// Código de tecla virtual.
    pub vk: u16,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Surface {
    Glass,
}

#[derive(Debug)]
pub struct Source {
    pub name: String,
    pub provider: Provider,
    pub every_ms: u32,
    /// Lo usa al menos un componente; si no, el proveedor no se arranca.
    pub used: bool,
    /// Qué campos usa (bit `i` = campo `i`): `system` solo lee lo que se usa.
    pub fields: u64,
    /// Qué pedir y qué campos sacar, solo con `http-json`.
    pub http: Option<HttpSpec>,
    /// Con `time`, el ajuste (de tipo `zone`) que da la zona horaria de
    /// cada copia; sin él, la hora local.
    pub zone: Option<usize>,
}

impl Source {
    /// Nombre del campo `field`.
    pub fn field_name(&self, field: usize) -> &str {
        match &self.http {
            Some(h) => &h.fields[field].name,
            None => self.provider.fields()[field],
        }
    }

    /// Los nombres de sus campos, para los avisos.
    fn field_names(&self) -> Vec<&str> {
        match &self.http {
            Some(h) => h.fields.iter().map(|f| f.name.as_str()).collect(),
            None => self.provider.fields().to_vec(),
        }
    }

    fn field_index(&self, name: &str) -> Option<usize> {
        match &self.http {
            Some(h) => h.fields.iter().position(|f| f.name == name),
            None => self.provider.fields().iter().position(|f| *f == name),
        }
    }

    /// El campo es un porcentaje (0–100) y puede alimentar `bar` y `ring`.
    pub fn is_percent(&self, field: usize) -> bool {
        match &self.http {
            Some(h) => h.fields[field].percent,
            None => self.provider.is_percent(field),
        }
    }
}

/// Una fuente `http-json`: la URL y los campos que se sacan de la respuesta.
#[derive(Clone, Debug, PartialEq)]
pub struct HttpSpec {
    /// `https://`, ya comprobada contra `permissions.network`. En la fuente
    /// tal como se declara puede llevar `{{settings.…}}` (ver `tpl`); en la
    /// de una copia ([`Widget::http_for`]) ya va con sus valores.
    pub url: String,
    /// Dominio de la URL, en minúsculas. Los ajustes nunca lo cambian: solo
    /// pueden ir detrás de él.
    pub host: String,
    pub fields: Vec<HttpField>,
    /// La `url` en partes, si lleva ajustes; vacía si no (o ya resuelta).
    pub tpl: Vec<Seg>,
}

/// Un campo de `http-json`: dónde está en el JSON y cómo se escribe.
#[derive(Clone, Debug, PartialEq)]
pub struct HttpField {
    pub name: String,
    /// Ruta separada por puntos: claves de objetos o, en listas, índices
    /// (`daily.temperature_2m_max.0`).
    pub path: Vec<String>,
    /// Redondear un número a tantos decimales.
    pub decimals: Option<u8>,
    /// Es un porcentaje (0–100): puede alimentar `bar` y `ring`.
    pub percent: bool,
    /// Sustituciones del texto resultante (p. ej. código del tiempo →
    /// «Nublado»); lo que no está, se queda como está.
    pub map: Vec<(String, String)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Provider {
    Time,
    System,
    /// Aplicaciones del menú Inicio, para `list`. Por evento: se leen al
    /// abrir el widget de acción, no con temporizador.
    Apps,
    /// Una URL que devuelve JSON (ver `net`). Necesita permiso de red.
    HttpJson,
    /// La música que suena (ver `media`). Por evento: Windows avisa.
    Media,
}

impl Provider {
    fn from_name(s: &str) -> Option<Self> {
        match s {
            "time" => Some(Self::Time),
            "system" => Some(Self::System),
            "apps" => Some(Self::Apps),
            "http-json" => Some(Self::HttpJson),
            "media" => Some(Self::Media),
            _ => None,
        }
    }
    /// Campos fijos del proveedor (los de `http-json` los declara cada
    /// fuente: ver [`Source::field_name`]).
    fn fields(self) -> &'static [&'static str] {
        match self {
            Self::Time => time::FIELDS,
            Self::System => sys::FIELDS,
            Self::Media => media::FIELDS,
            Self::Apps | Self::HttpJson => &[],
        }
    }
    fn is_percent(self, field: usize) -> bool {
        match self {
            Self::Time | Self::Apps | Self::HttpJson | Self::Media => false,
            Self::System => sys::PERCENT[field],
        }
    }
    /// Intervalo mínimo permitido para este proveedor.
    fn min_every_ms(self) -> u32 {
        match self {
            Self::Time | Self::System | Self::Apps | Self::Media => 1000,
            // Cada petición es un proceso hijo y una visita a un servidor
            // ajeno: no más de una cada 5 minutos.
            Self::HttpJson => 5 * 60_000,
        }
    }
}

/// El orden es el índice en la tabla de estilos del tema (`view::STYLES`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Style {
    Display,
    Title,
    Body,
    Caption,
}

/// Radio de las esquinas de un recorte `rounded` y lo más que se acerca.
const DEFAULT_CROP_RADIUS: f64 = 12.0;
const MAX_CROP_RADIUS: f64 = 128.0;
const MAX_CROP_ZOOM: f64 = 4.0;

/// El recorte de una `image`: `{ "shape": "circle", "x": 50, "y": 50, "zoom": 1 }`.
fn parse_crop(v: &Value) -> Result<Crop, String> {
    let name = v.get("shape").and_then(Value::as_str).ok_or_else(|| {
        crate::tr!(
            "it needs \"shape\" (e.g. \"circle\")",
            "necesita \"shape\" (p. ej. \"circle\")"
        )
    })?;
    let shape = SHAPES
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, s)| *s)
        .ok_or_else(|| {
            crate::tr!(
                "unknown shape \"{name}\": {NEWER_EN}",
                "forma \"{name}\" desconocida: {NEWER}"
            )
        })?;
    let num = |k: &str, min: f64, max: f64, default: f64| match v.get(k) {
        None => Ok(default as f32),
        Some(n) => n
            .as_f64()
            .filter(|n| (min..=max).contains(n))
            .map(|n| n as f32)
            .ok_or_else(|| {
                crate::tr!(
                    "\"{k}\" must be a number from {min} to {max}",
                    "\"{k}\" debe ser un número de {min} a {max}"
                )
            }),
    };
    Ok(Crop {
        shape,
        x: num("x", 0.0, 100.0, 50.0)? / 100.0,
        y: num("y", 0.0, 100.0, 50.0)? / 100.0,
        zoom: num("zoom", 1.0, MAX_CROP_ZOOM, 1.0)?,
        radius: num("radius", 0.0, MAX_CROP_RADIUS, DEFAULT_CROP_RADIUS)?,
    })
}

/// Dónde va una pieza en un eje de `free`: pegada a un margen, centrada, o a
/// una distancia fija del borde izquierdo o de arriba, en px lógicos.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pos {
    Start,
    Center,
    End,
    At(f32),
}

/// El sitio de una pieza de `free`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub x: Pos,
    pub y: Pos,
    /// Ancho, para lo que si no ocuparía todo.
    pub w: Option<f32>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Seg {
    Lit(String),
    Var {
        src: usize,
        field: usize,
    },
    /// `{{settings.<ajuste>.<campo>}}`: depende de la copia.
    Set {
        setting: usize,
        field: usize,
    },
}

/// Color con nombre (§5): el autor dice qué significa y el tema pone el
/// tono, para que todos los widgets combinen. `Default` es el de siempre:
/// el del estilo en los textos y el color de Harusaka en barras y anillos.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Ink {
    #[default]
    Default,
    Accent,
    Good,
    Warn,
    Bad,
    Muted,
}

impl Ink {
    fn from_name(s: &str) -> Option<Self> {
        Some(match s {
            "accent" => Self::Accent,
            "good" => Self::Good,
            "warn" => Self::Warn,
            "bad" => Self::Bad,
            "muted" => Self::Muted,
            _ => return None,
        })
    }
}

/// «Si el dato pasa de `at`» (`above`) o «si baja de `at`».
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rule {
    pub above: bool,
    pub at: f32,
    pub ink: Ink,
}

/// El `color` de un nodo: fijo, o según el valor de un campo (`from`), con
/// reglas que se miran en orden; gana la primera que se cumple.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Paint {
    pub base: Ink,
    pub from: Option<Num>,
    pub when: Vec<Rule>,
}

impl Paint {
    /// El color para el valor `v`. Sin dato (NaN), el de por defecto.
    pub fn eval(&self, v: f32) -> Ink {
        if v.is_finite() {
            for r in &self.when {
                if (r.above && v > r.at) || (!r.above && v < r.at) {
                    return r.ink;
                }
            }
        }
        self.base
    }
}

/// Valor numérico de `bar` y `ring`: fijo o un campo porcentual.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Num {
    Const(f32),
    Var { src: usize, field: usize },
}

/// Lo que hace un `button` al pulsarlo (`do`): una lista cerrada, que el
/// motor conoce, por ahora solo de la música. Nada de abrir programas ni
/// direcciones.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Do {
    Toggle,
    Next,
    Previous,
}

impl Do {
    fn from_name(s: &str) -> Option<Self> {
        Some(match s {
            "media.toggle" => Self::Toggle,
            "media.next" => Self::Next,
            "media.previous" => Self::Previous,
            _ => return None,
        })
    }
}

#[derive(Debug)]
pub enum Node {
    Column(Vec<usize>),
    /// Una columna que se recorre con la rueda (`scroll`): se ve hasta `h`
    /// DIP de alto, o lo que mida el widget.
    Scroll {
        h: Option<f32>,
        kids: Vec<usize>,
    },
    Row(Vec<usize>),
    /// Cuadrícula de ancho completo: los hijos, de izquierda a derecha y de
    /// arriba abajo, en `columns` columnas iguales. Cada uno, centrado en su
    /// celda o, con `start`, a su izquierda.
    Grid {
        columns: usize,
        start: bool,
        kids: Vec<usize>,
    },
    /// Línea fina de ancho completo, para separar partes.
    Divider,
    /// Gráfica de línea de ancho completo con los últimos `points` valores
    /// de un campo de `system`, uno por lectura. `percent`: escala fija de
    /// 0 a 100; si no, de 0 al mayor valor que se ve.
    Sparkline {
        src: usize,
        field: usize,
        points: usize,
        h: f32,
        percent: bool,
    },
    /// Cada pieza en su sitio, sin ordenarse: solo en la raíz.
    Free {
        kids: Vec<usize>,
        spots: Vec<Spot>,
    },
    /// El mes de la fecha de una fuente `time` (`src`), de ancho completo,
    /// con los días de la semana del idioma del usuario y hoy marcado.
    Calendar {
        src: usize,
    },
    Text {
        tpl: Vec<Seg>,
        style: Style,
        /// Tamaño de letra propio, en px lógicos; sin él, el del estilo.
        size: Option<f32>,
        /// Fuente propia (índice en [`FONTS`]); sin ella, la del estilo.
        font: Option<usize>,
    },
    /// Barra de ancho completo, de 0 a 100.
    Bar(Num),
    /// Anillo de 0 a 100 con un texto opcional (estilo `caption`) al centro.
    Ring {
        value: Num,
        label: Vec<Seg>,
    },
    /// Campo de texto de un widget de acción; `placeholder` se ve vacío.
    Input {
        placeholder: String,
    },
    /// Imagen PNG de `assets/`, dentro de una caja de `w × h` DIP y sin
    /// deformarse. `src` puede llevar campos y ajustes (el icono del clima):
    /// la ruta se comprueba con [`valid_asset`] cada vez que cambia.
    Image {
        src: Vec<Seg>,
        w: f32,
        h: f32,
        /// Llena la caja y se recorta con una forma.
        crop: Option<Crop>,
    },
    /// Botón redondo de `size` DIP con un icono de `assets/` (como el `src`
    /// de `image`). `src` es la fuente `media` a la que manda.
    Button {
        icon: Vec<Seg>,
        act: Do,
        src: usize,
        size: f32,
    },
    /// La nota de esta copia (ver el módulo `note`), de ancho completo y `h`
    /// DIP de alto. Un clic la abre para escribir; vacía, se ve
    /// `placeholder`.
    Note {
        placeholder: String,
        h: f32,
    },
    /// Resultados de la fuente `apps` que nombra `items`: `max` filas como mucho,
    /// sin contar la fila de búsqueda web.
    List {
        max: usize,
    },
}

/// Lee y valida un `widget.json`. El texto viene de terceros: primero se
/// limita su tamaño, después lo analiza `serde_json` y por último se aplican
/// los límites del formato.
pub fn load(src: &str) -> Result<Widget, String> {
    load_in(src, crate::lang::get().code())
}

/// Como [`load`], con los textos en el idioma `lang` si el widget los trae en
/// `translations`; si no, tal como los escribió el autor.
fn load_in(src: &str, lang: &str) -> Result<Widget, String> {
    if src.len() as u64 > MAX_JSON_BYTES {
        return Err(crate::tr!(
            "widget.json is over the {} KB limit",
            "widget.json supera el límite de {} KB",
            MAX_JSON_BYTES / 1024
        ));
    }
    // Algunos editores de Windows escriben BOM; serde_json no lo admite.
    let src = src.strip_prefix('\u{feff}').unwrap_or(src);
    let mut root: Value =
        serde_json::from_str(src).map_err(|e| crate::jsonpos::syntax_message(&e, src))?;
    translate(&mut root, lang)?;
    let root = root;
    let req = |k: &str| {
        root.get(k)
            .ok_or_else(|| crate::tr!("\"{k}\" is missing", "falta \"{k}\""))
    };
    let req_str = |k: &str| {
        req(k)?
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| crate::tr!("\"{k}\" must be text", "\"{k}\" debe ser texto"))
    };

    // El 0 es el borrador anterior: se lee igual que el 1.
    match req("format")?.as_u64() {
        Some(0..=FORMAT) => {}
        Some(n) => {
            return Err(crate::tr!(
                "this widget uses format {n} and this Harusaka reads up to {FORMAT}: update Harusaka",
                "este widget usa el formato {n} y este Harusaka lee hasta el {FORMAT}: actualiza Harusaka"
            ));
        }
        None => {
            return Err(crate::tr!(
                "\"format\" must be a whole number (e.g. {FORMAT})",
                "\"format\" debe ser un número entero (p. ej. {FORMAT})"
            ));
        }
    }
    // La instalación usa el `id` como nombre de carpeta.
    let id = req_str("id")?;
    if !valid_id(&id) {
        return Err(crate::tr!(
            "invalid \"id\": \"{id}\". Use reverse domain notation with letters, digits, “-” and “_” (e.g. \"dev.author.name\"), up to {MAX_ID} characters",
            "\"id\" no válido: \"{id}\". Usa notación de dominio invertido con letras, cifras, «-» y «_» (p. ej. \"dev.autor.nombre\"), de hasta {MAX_ID} caracteres"
        ));
    }
    let name = req_str("name")?;
    if !valid_text(&name, MAX_NAME) {
        return Err(crate::tr!(
            "\"name\" must have between 1 and {MAX_NAME} characters, with no line breaks",
            "\"name\" debe tener entre 1 y {MAX_NAME} caracteres, sin saltos de línea"
        ));
    }
    let version = req_str("version")?;
    if !valid_version(&version) {
        return Err(crate::tr!(
            "invalid \"version\": \"{version}\". Use three numbers separated by dots (e.g. \"1.0.0\")",
            "\"version\" no válida: \"{version}\". Usa tres números separados por puntos (p. ej. \"1.0.0\")"
        ));
    }
    let meta = |k: &str, max: usize| match root.get(k) {
        None => Ok(None),
        Some(v) => v
            .as_str()
            .filter(|t| valid_text(t, max))
            .map(|t| Some(t.to_owned()))
            .ok_or_else(|| {
                crate::tr!(
                    "\"{k}\" must be text of 1 to {max} characters, with no line breaks",
                    "\"{k}\" debe ser texto de 1 a {max} caracteres, sin saltos de línea"
                )
            }),
    };
    let description = meta("description", MAX_DESCRIPTION)?;
    let author = meta("author", MAX_NAME)?;
    let license = meta("license", MAX_NAME)?;
    let homepage = meta("homepage", MAX_HOMEPAGE)?;
    if let Some(h) = &homepage
        && !is_https_link(h)
    {
        return Err(crate::lang::t(
            "\"homepage\" must be an https:// address with no spaces",
            "\"homepage\" debe ser una dirección https:// sin espacios",
        )
        .into());
    }

    let size = req("size")?;
    let dim = |k: &str| {
        size.get(k)
            .and_then(Value::as_f64)
            .filter(|v| (f64::from(MIN_SIZE)..=f64::from(MAX_SIZE)).contains(v))
            .map(|v| v as f32)
            .ok_or_else(|| {
                crate::tr!(
                    "size.{k} must be a number between {MIN_SIZE} and {MAX_SIZE}",
                    "size.{k} debe ser un número entre {MIN_SIZE} y {MAX_SIZE}"
                )
            })
    };
    let (w, h) = (dim("w")?, dim("h")?);

    let surface = match root.get("surface").map(|v| v.as_str()) {
        None | Some(Some("glass")) => Surface::Glass,
        Some(Some(s)) => {
            return Err(crate::tr!(
                "unknown surface \"{s}\": {NEWER_EN}",
                "surface \"{s}\" desconocida: {NEWER}"
            ));
        }
        Some(None) => {
            return Err(
                crate::lang::t("\"surface\" must be text", "\"surface\" debe ser texto").into(),
            );
        }
    };

    let action = root.get("action").map(parse_action).transpose()?;
    let network = parse_permissions(root.get("permissions"))?;
    let settings = settings::parse(root.get("settings"))?;
    // Un widget con `note` va al escritorio aunque tenga atajo: no es «de
    // acción», y puede llevar lo mismo que cualquier otro.
    let note = root.get("ui").is_some_and(has_note);
    if note && action.as_ref().is_some_and(|a| a.web.is_some()) {
        return Err(crate::lang::t(
            "action.web is only for the search widget: it can’t be used with \"note\"",
            "action.web es solo para el buscador: no vale con \"note\"",
        )
        .into());
    }
    let quick = action.is_some() && !note;
    if quick && !settings.is_empty() {
        return Err(crate::lang::t(
            "\"settings\" isn’t available in action widgets yet",
            "\"settings\" aún no está disponible en widgets de acción",
        )
        .into());
    }

    let mut sources = Vec::new();
    if let Some(data) = root.get("data") {
        let data = data.as_object().ok_or(crate::lang::t(
            "\"data\" must be an object",
            "\"data\" debe ser un objeto",
        ))?;
        for (name, def) in data {
            if !settings::valid_key(name) {
                return Err(crate::tr!(
                    "data: the name \"{name}\" can only have ASCII letters, digits and “_” (up to 32)",
                    "data: el nombre \"{name}\" solo puede llevar letras ASCII, cifras y «_» (hasta 32)"
                ));
            }
            if name == "settings" {
                return Err(crate::lang::t(
                    "data.settings: “settings” is reserved for the settings; use another name",
                    "data.settings: «settings» está reservado para los ajustes; usa otro nombre",
                )
                .into());
            }
            let p = def.get("provider").and_then(Value::as_str).ok_or_else(|| {
                crate::tr!(
                    "data.{name}: \"provider\" is missing",
                    "data.{name}: falta \"provider\""
                )
            })?;
            let provider = Provider::from_name(p).ok_or_else(|| {
                crate::tr!(
                    "data.{name}: unknown provider \"{p}\": {NEWER_EN}",
                    "data.{name}: proveedor \"{p}\" desconocido: {NEWER}"
                )
            })?;
            match (provider, quick) {
                (Provider::Apps, false) => {
                    return Err(crate::tr!(
                        "data.{name}: \"apps\" is only available in action widgets",
                        "data.{name}: \"apps\" solo está disponible en widgets de acción"
                    ));
                }
                (
                    Provider::Time | Provider::System | Provider::HttpJson | Provider::Media,
                    true,
                ) => {
                    return Err(crate::tr!(
                        "data.{name}: in an action widget, \"{p}\" isn’t supported yet",
                        "data.{name}: en un widget de acción, \"{p}\" aún no implementado"
                    ));
                }
                _ => {}
            }
            let every_ms = match def.get("every") {
                // Va por eventos: `every` no cuenta, y todas las fuentes
                // `media` comparten un solo proveedor.
                _ if provider == Provider::Media => provider.min_every_ms(),
                None => provider.min_every_ms(),
                Some(v) => v.as_str().and_then(parse_interval).ok_or_else(|| {
                    crate::tr!(
                        "data.{name}.every: use e.g. \"1s\", \"5m\", \"1h\"",
                        "data.{name}.every: usa p. ej. \"1s\", \"5m\", \"1h\""
                    )
                })?,
            };
            if every_ms < provider.min_every_ms() {
                let min = provider.min_every_ms() / 1000;
                let min = if min >= 60 {
                    format!("{} min", min / 60)
                } else {
                    format!("{min} s")
                };
                return Err(crate::tr!(
                    "data.{name}.every: the minimum for \"{p}\" is {min}",
                    "data.{name}.every: el mínimo para \"{p}\" es {min}"
                ));
            }
            let http = match provider {
                Provider::HttpJson => Some(
                    parse_http(def, &network, &settings)
                        .map_err(|e| format!("data.{name}: {e}"))?,
                ),
                _ => None,
            };
            // `"zone": "<ajuste>"`: la hora de la zona de ese ajuste (de tipo
            // `zone`) en cada copia. Solo con `time`.
            let zone = match def.get("zone") {
                None => None,
                Some(z) => {
                    let z = z.as_str().unwrap_or_default();
                    let k = settings
                        .iter()
                        .position(|s| s.name == z && matches!(s.kind, settings::Kind::Zone { .. }))
                        .filter(|_| provider == Provider::Time)
                        .ok_or_else(|| {
                            crate::tr!("data.{name}.zone: with \"time\", the name of a setting of type \"zone\"", "data.{name}.zone: con \"time\", el nombre de un ajuste de tipo \"zone\"")
                        })?;
                    Some(k)
                }
            };
            sources.push(Source {
                name: name.clone(),
                provider,
                every_ms,
                used: false,
                fields: 0,
                http,
                zone,
            });
        }
        let http = sources.iter().filter(|s| s.http.is_some()).count();
        if http > MAX_HTTP_SOURCES {
            return Err(crate::tr!(
                "a widget can have at most {MAX_HTTP_SOURCES} \"http-json\" sources",
                "un widget puede tener como mucho {MAX_HTTP_SOURCES} fuentes \"http-json\""
            ));
        }
    }

    let mut nodes = Vec::new();
    let mut paints = Vec::new();
    let ctx = Ctx {
        action: quick,
        in_row: false,
        in_scroll: false,
        settings: &settings,
    };
    build(
        req("ui")?,
        &mut sources,
        &mut nodes,
        &mut paints,
        "ui",
        1,
        ctx,
    )?;
    if quick {
        check_action_ui(&nodes)?;
    }
    if nodes
        .iter()
        .filter(|n| matches!(n, Node::Note { .. }))
        .count()
        > 1
    {
        return Err(crate::lang::t(
            "a widget can only have one \"note\"",
            "un widget solo puede tener una \"note\"",
        )
        .into());
    }
    Ok(Widget {
        id,
        name,
        version,
        description,
        author,
        license,
        homepage,
        w,
        h,
        surface,
        sources,
        settings,
        nodes,
        paints,
        action,
        network,
    })
}

/// Aplica `translations`: `{ "es": { "Clock": "Reloj" } }`, un diccionario
/// por idioma del texto original al traducido. Se hace antes de validar, así
/// que un texto traducido cumple los mismos límites que el original.
fn translate(root: &mut Value, lang: &str) -> Result<(), String> {
    let Some(all) = root.get_mut("translations").map(Value::take) else {
        return Ok(());
    };
    let all = all
        .as_object()
        .filter(|a| a.len() <= MAX_LANGUAGES && a.keys().all(|k| valid_language(k)))
        .ok_or_else(|| {
            crate::tr!(
                "\"translations\" must be an object with up to {MAX_LANGUAGES} languages (e.g. {{ \"es\": {{ \"Clock\": \"Reloj\" }} }})",
                "\"translations\" debe ser un objeto con hasta {MAX_LANGUAGES} idiomas (p. ej. {{ \"es\": {{ \"Clock\": \"Reloj\" }} }})"
            )
        })?;
    for (code, texts) in all {
        let ok = texts
            .as_object()
            .is_some_and(|t| t.len() <= MAX_TRANSLATIONS && t.values().all(Value::is_string));
        if !ok {
            return Err(crate::tr!(
                "translations.{code} must be an object with up to {MAX_TRANSLATIONS} texts",
                "translations.{code} debe ser un objeto con hasta {MAX_TRANSLATIONS} textos"
            ));
        }
    }
    if let Some(texts) = all.get(lang).and_then(Value::as_object) {
        translate_node(root, texts);
    }
    Ok(())
}

/// `es`, `pt-br`…
fn valid_language(code: &str) -> bool {
    (2..=8).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_lowercase() || b == b'-')
}

/// Solo cambia los textos que se enseñan: los de estas claves y los valores
/// de `map`. Nunca direcciones, permisos, fuentes ni identificadores.
fn translate_node(v: &mut Value, texts: &serde_json::Map<String, Value>) {
    let swap = |v: &mut Value| {
        if let Some(t) = v.as_str().and_then(|s| texts.get(s)) {
            *v = t.clone();
        }
    };
    match v {
        Value::Array(list) => list.iter_mut().for_each(|v| translate_node(v, texts)),
        Value::Object(o) => {
            for (k, v) in o {
                match (k.as_str(), &mut *v) {
                    (
                        "name" | "description" | "label" | "value" | "placeholder",
                        Value::String(_),
                    ) => {
                        swap(v);
                    }
                    ("map", Value::Object(m)) => m.values_mut().for_each(swap),
                    _ => translate_node(v, texts),
                }
            }
        }
        _ => {}
    }
}

/// El nombre y la descripción tal como los escribió el autor y en cada idioma
/// de `translations`, para el índice del catálogo. Carga el widget en todos:
/// un texto traducido que no vale es un error, aunque aquí no se use.
pub fn catalog_texts(src: &str) -> Result<(Widget, Value), String> {
    let base = load_in(src, "")?;
    let root: Value = serde_json::from_str(src.strip_prefix('\u{feff}').unwrap_or(src))
        .map_err(|e| crate::jsonpos::syntax_message(&e, src))?;
    let mut out = serde_json::Map::new();
    if let Some(all) = root.get("translations").and_then(Value::as_object) {
        for code in all.keys() {
            let w = load_in(src, code).map_err(|e| format!("translations.{code}: {e}"))?;
            out.insert(
                code.clone(),
                serde_json::json!({ "name": w.name, "description": w.description }),
            );
        }
    }
    Ok((base, Value::Object(out)))
}

/// El árbol `ui` tiene un componente `note` (se mira antes de validarlo). No
/// agota la pila: `serde_json` corta el JSON a 128 niveles.
fn has_note(ui: &Value) -> bool {
    ui.get("type").and_then(Value::as_str) == Some("note")
        || ui
            .get("children")
            .and_then(Value::as_array)
            .is_some_and(|kids| kids.iter().any(has_note))
}

impl Widget {
    /// Tiene una nota: cada copia, la suya.
    pub fn has_note(&self) -> bool {
        self.nodes.iter().any(|n| matches!(n, Node::Note { .. }))
    }

    /// Va al escritorio. Los que no, solo aparecen con su atajo (buscador).
    pub fn on_desktop(&self) -> bool {
        self.action.is_none() || self.has_note()
    }

    /// Comprueba que las imágenes de ruta fija existen y se pueden usar, para
    /// avisar al cargar el widget en vez de dejar un hueco. Las que llevan
    /// campos se comprueban al dibujarlas.
    pub fn check_images(&self, dir: &Path) -> Result<(), String> {
        for node in &self.nodes {
            if let Node::Image { src, .. } | Node::Button { icon: src, .. } = node
                && let [Seg::Lit(p)] = src.as_slice()
            {
                crate::image::check(&dir.join(p)).map_err(|e| format!("{p}: {e}"))?;
            }
        }
        Ok(())
    }

    /// La fuente `http-json` número `src` para una copia con los ajustes
    /// `vals`: la URL con los valores puestos (codificados), comprobada otra
    /// vez. `None` si la fuente no es `http-json` o el resultado no vale
    /// (p. ej. supera la longitud máxima).
    pub fn http_for(&self, src: usize, vals: &[Val]) -> Option<HttpSpec> {
        let spec = self.sources.get(src)?.http.as_ref()?;
        if spec.tpl.is_empty() {
            return Some(spec.clone());
        }
        let mut url = String::new();
        for seg in &spec.tpl {
            match seg {
                Seg::Lit(s) => url.push_str(s),
                Seg::Set { setting, field } => {
                    let s = &self.settings[*setting];
                    url.push_str(&settings::url_encode(&s.text(vals.get(*setting)?, *field)));
                }
                Seg::Var { .. } => return None,
            }
        }
        if url_host(&url).as_deref() != Some(spec.host.as_str())
            || !host_allowed(&spec.host, &self.network)
        {
            return None;
        }
        Some(HttpSpec {
            url,
            host: spec.host.clone(),
            fields: spec.fields.clone(),
            tpl: Vec::new(),
        })
    }
}

/// `"permissions": { "network": ["api.ejemplo.com", "*.ejemplo.org"] }`.
/// Sin `permissions` (o sin `network`), ninguno. Cada dominio en minúsculas,
/// con letras, cifras y `-`; `*.` delante vale para cualquier subdominio, y
/// necesita al menos dos partes detrás (no `*` ni `*.com`).
fn parse_permissions(v: Option<&Value>) -> Result<Vec<String>, String> {
    let Some(v) = v else {
        return Ok(Vec::new());
    };
    let p = v.as_object().ok_or(crate::lang::t(
        "\"permissions\" must be an object",
        "\"permissions\" debe ser un objeto",
    ))?;
    let Some(list) = p.get("network") else {
        return Ok(Vec::new());
    };
    let list = list.as_array().ok_or(crate::lang::t(
        "permissions.network must be a list of domains",
        "permissions.network debe ser una lista de dominios",
    ))?;
    if list.len() > MAX_DOMAINS {
        return Err(crate::tr!(
            "permissions.network: at most {MAX_DOMAINS} domains",
            "permissions.network: como mucho {MAX_DOMAINS} dominios"
        ));
    }
    list.iter()
        .map(|d| {
            let d = d
                .as_str()
                .ok_or(crate::lang::t("permissions.network: each domain must be text", "permissions.network: cada dominio debe ser texto"))?
                .to_ascii_lowercase();
            let (wild, host) = match d.strip_prefix("*.") {
                Some(rest) => (true, rest),
                None => (false, d.as_str()),
            };
            if !valid_host(host) || (wild && host.split('.').count() < 2) {
                return Err(crate::tr!(
                    "permissions.network: “{d}” isn’t a valid domain (e.g. \"api.example.com\" or \"*.example.com\")", "permissions.network: «{d}» no es un dominio válido (p. ej. \"api.ejemplo.com\" o \"*.ejemplo.com\")"
                ));
            }
            Ok(d)
        })
        .collect()
}

/// Nombre de dominio: partes no vacías de letras minúsculas, cifras y `-`
/// (sin `-` al principio ni al final), separadas por puntos, hasta 253
/// caracteres. Sin puertos, usuarios ni direcciones IPv6.
pub fn valid_host(host: &str) -> bool {
    host.len() <= 253
        && host.split('.').all(|part| {
            (1..=63).contains(&part.len())
                && !part.starts_with('-')
                && !part.ends_with('-')
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
}

/// ¿Permite `network` ir a `host`? `ejemplo.com` solo vale para ese
/// dominio; `*.ejemplo.com`, para cualquiera de sus subdominios.
pub fn host_allowed(host: &str, network: &[String]) -> bool {
    network.iter().any(|d| match d.strip_prefix("*.") {
        Some(base) => host
            .strip_suffix(base)
            .is_some_and(|sub| sub.len() > 1 && sub.ends_with('.')),
        None => host == d,
    })
}

/// El dominio de una URL `https://`, en minúsculas, si la URL es aceptable:
/// sin espacios ni caracteres de control, sin puerto, usuario ni
/// fragmento, y con un dominio válido. Es una comprobación estricta a
/// propósito: lo que no encaja se rechaza. El proceso hijo que hace la
/// petición vuelve a analizarla con WinHTTP y compara el dominio.
pub fn url_host(url: &str) -> Option<String> {
    if url.len() > MAX_HTTP_URL || url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let rest = url.strip_prefix("https://")?;
    if rest.contains('#') {
        return None;
    }
    let end = rest.find(['/', '?']).unwrap_or(rest.len());
    let host = rest[..end].to_ascii_lowercase();
    valid_host(&host).then_some(host)
}

/// El resto de una fuente `http-json`: `url` y `fields`.
fn parse_http(def: &Value, network: &[String], settings: &[Setting]) -> Result<HttpSpec, String> {
    let url = def
        .get("url")
        .and_then(Value::as_str)
        .ok_or(crate::lang::t("\"url\" is missing", "falta \"url\""))?;
    // Con ajustes, la URL es una plantilla que solo admite `{{settings.…}}`.
    // Su forma se comprueba con un valor cualquiera en cada hueco.
    let tpl = if url.contains("{{") {
        parse_template(url, &mut [], settings)?
    } else {
        Vec::new()
    };
    let probe: String = if tpl.is_empty() {
        url.to_owned()
    } else {
        tpl.iter()
            .map(|s| match s {
                Seg::Lit(l) => l.as_str(),
                _ => "x",
            })
            .collect()
    };
    let host = url_host(&probe).ok_or_else(|| {
        crate::tr!("\"url\" must be an https:// address of up to {MAX_HTTP_URL} characters, with no spaces, port or user", "\"url\" debe ser una dirección https:// de hasta {MAX_HTTP_URL} caracteres, sin espacios, puerto ni usuario")
    })?;
    // Los ajustes, nunca antes del final del dominio: el dominio es fijo.
    let head = format!("https://{host}");
    let after = url.get(head.len()..);
    let fixed_host = url
        .get(..head.len())
        .is_some_and(|h| h.eq_ignore_ascii_case(&head))
        && after.is_some_and(|a| a.is_empty() || a.starts_with(['/', '?']));
    if !fixed_host {
        return Err(crate::lang::t(
            "\"url\": settings ({{settings.…}}) can only go after the domain",
            "\"url\": los ajustes ({{settings.…}}) solo pueden ir después del dominio",
        )
        .into());
    }
    if !host_allowed(&host, network) {
        return Err(crate::tr!(
            "the domain “{host}” isn’t in permissions.network",
            "el dominio «{host}» no está en permissions.network"
        ));
    }
    let fields = def
        .get("fields")
        .and_then(Value::as_object)
        .ok_or(crate::lang::t(
            "\"fields\" is missing (e.g. { \"temp\": \"current.temperature_2m\" })",
            "falta \"fields\" (p. ej. { \"temp\": \"current.temperature_2m\" })",
        ))?;
    if fields.is_empty() || fields.len() > MAX_HTTP_FIELDS {
        return Err(crate::tr!(
            "\"fields\" must have between 1 and {MAX_HTTP_FIELDS} fields",
            "\"fields\" debe tener entre 1 y {MAX_HTTP_FIELDS} campos"
        ));
    }
    let fields = fields
        .iter()
        .map(|(name, spec)| parse_http_field(name, spec).map_err(|e| format!("fields.{name}: {e}")))
        .collect::<Result<_, _>>()?;
    Ok(HttpSpec {
        url: url.to_owned(),
        host,
        fields,
        tpl,
    })
}

/// Un campo: `"ruta"` o `{ "path": "ruta", "decimals": 0, "percent": true,
/// "map": { "0": "Despejado" } }`.
fn parse_http_field(name: &str, spec: &Value) -> Result<HttpField, String> {
    if !settings::valid_key(name) {
        return Err(crate::lang::t(
            "the name can only have ASCII letters, digits and “_” (up to 32)",
            "el nombre solo puede llevar letras ASCII, cifras y «_» (hasta 32)",
        )
        .into());
    }
    let (path, obj) = match spec {
        Value::String(p) => (p.as_str(), None),
        Value::Object(o) => (
            o.get("path")
                .and_then(Value::as_str)
                .ok_or(crate::lang::t("\"path\" is missing", "falta \"path\""))?,
            Some(o),
        ),
        _ => {
            return Err(crate::lang::t(
                "it must be a path (text) or an object with \"path\"",
                "debe ser una ruta (texto) o un objeto con \"path\"",
            )
            .into());
        }
    };
    let parts: Vec<String> = path.split('.').map(str::to_owned).collect();
    if path.is_empty() || parts.iter().any(String::is_empty) || parts.len() > MAX_PATH_PARTS {
        return Err(crate::tr!(
            "\"{path}\": the path is made of keys separated by dots (up to {MAX_PATH_PARTS}), e.g. \"current.temperature_2m\"",
            "\"{path}\": la ruta son claves separadas por puntos (hasta {MAX_PATH_PARTS}), p. ej. \"current.temperature_2m\""
        ));
    }
    let mut field = HttpField {
        name: name.to_owned(),
        path: parts,
        decimals: None,
        percent: false,
        map: Vec::new(),
    };
    let Some(o) = obj else {
        return Ok(field);
    };
    if let Some(d) = o.get("decimals") {
        let d = d.as_u64().filter(|d| *d <= MAX_DECIMALS).ok_or_else(|| {
            crate::tr!(
                "\"decimals\" must be a whole number from 0 to {MAX_DECIMALS}",
                "\"decimals\" debe ser un entero de 0 a {MAX_DECIMALS}"
            )
        })?;
        field.decimals = Some(d as u8);
    }
    if let Some(p) = o.get("percent") {
        field.percent = p.as_bool().ok_or(crate::lang::t(
            "\"percent\" must be true or false",
            "\"percent\" debe ser true o false",
        ))?;
    }
    if let Some(m) = o.get("map") {
        let m = m.as_object().ok_or(crate::lang::t(
            "\"map\" must be an object of texts",
            "\"map\" debe ser un objeto de textos",
        ))?;
        if m.len() > MAX_MAP {
            return Err(crate::tr!(
                "\"map\" allows at most {MAX_MAP} entries",
                "\"map\" admite como mucho {MAX_MAP} entradas"
            ));
        }
        for (k, v) in m {
            let v = v
                .as_str()
                .filter(|v| v.chars().count() <= MAX_MAP_TEXT && k.chars().count() <= MAX_MAP_TEXT)
                .ok_or_else(|| {
                    crate::tr!(
                        "\"map\": each entry is text of up to {MAX_MAP_TEXT} characters",
                        "\"map\": cada entrada es un texto de hasta {MAX_MAP_TEXT} caracteres"
                    )
                })?;
            field.map.push((k.clone(), v.to_owned()));
        }
    }
    Ok(field)
}

/// `"action": { "hotkey": "Alt+Space", "web": "https://…{query}" }`.
fn parse_action(v: &Value) -> Result<Action, String> {
    let hotkey = v
        .get("hotkey")
        .and_then(Value::as_str)
        .ok_or(crate::lang::t(
            "action: \"hotkey\" is missing (e.g. \"Alt+Space\")",
            "action: falta \"hotkey\" (p. ej. \"Alt+Space\")",
        ))?;
    let hotkey = parse_hotkey(hotkey).ok_or_else(|| {
        crate::tr!("action.hotkey \"{hotkey}\": use modifiers (Ctrl, Alt, Shift, Win) and a key (Space, A–Z, 0–9, F1–F24), e.g. \"Alt+Space\"", "action.hotkey \"{hotkey}\": usa modificadores (Ctrl, Alt, Shift, Win) y una tecla (Space, A–Z, 0–9, F1–F24), p. ej. \"Alt+Space\"")
    })?;
    let web = match v.get("web") {
        None => None,
        Some(w) => {
            let w = w.as_str().ok_or(crate::lang::t(
                "action.web must be text",
                "action.web debe ser texto",
            ))?;
            if w.len() > MAX_URL || !w.starts_with("https://") || w.matches("{query}").count() != 1
            {
                return Err(crate::tr!(
                    "action.web: an https:// URL of up to {MAX_URL} characters with a single {{query}}",
                    "action.web: una URL https:// de hasta {MAX_URL} caracteres con un único {{query}}"
                ));
            }
            Some(w.to_owned())
        }
    };
    Ok(Action { hotkey, web })
}

/// El atajo escrito como en `action.hotkey` (p. ej. «Alt+Shift+Space»).
pub fn hotkey_text(hk: Hotkey) -> String {
    let mut parts: Vec<String> = [
        (hk.ctrl, "Ctrl"),
        (hk.alt, "Alt"),
        (hk.shift, "Shift"),
        (hk.win, "Win"),
    ]
    .iter()
    .filter(|(on, _)| *on)
    .map(|(_, n)| (*n).to_owned())
    .collect();
    parts.push(match hk.vk {
        0x20 => "Space".to_owned(),
        0x70..=0x87 => format!("F{}", hk.vk - 0x70 + 1),
        v => char::from(v as u8).to_string(),
    });
    parts.join("+")
}

/// "Alt+Shift+Space" → modificadores y tecla virtual. Al menos un
/// modificador: una tecla sola quitaría esa tecla a todas las aplicaciones.
impl Hotkey {
    /// Para enseñarlo: «Alt + Shift + Espacio».
    pub fn text(&self) -> String {
        let mut parts: Vec<String> = [
            (self.ctrl, "Ctrl"),
            (self.alt, "Alt"),
            (self.shift, "Shift"),
            (self.win, "Win"),
        ]
        .iter()
        .filter(|(on, _)| *on)
        .map(|(_, m)| (*m).to_owned())
        .collect();
        parts.push(match self.vk {
            0x20 => crate::lang::t("Space", "Espacio").to_owned(),
            vk @ 0x70..=0x87 => format!("F{}", vk - 0x70 + 1),
            vk => char::from_u32(u32::from(vk)).map_or_else(String::new, String::from),
        });
        parts.join(" + ")
    }
}

pub fn parse_hotkey(s: &str) -> Option<Hotkey> {
    let mut hk = Hotkey {
        ctrl: false,
        alt: false,
        shift: false,
        win: false,
        vk: 0,
    };
    let parts: Vec<&str> = s.split('+').map(str::trim).collect();
    let (key, mods) = parts.split_last()?;
    for m in mods {
        let flag = match m.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => &mut hk.ctrl,
            "alt" => &mut hk.alt,
            "shift" => &mut hk.shift,
            "win" => &mut hk.win,
            _ => return None,
        };
        if std::mem::replace(flag, true) {
            return None; // repetido
        }
    }
    if !(hk.ctrl || hk.alt || hk.win) {
        return None; // Shift solo cambiaría lo que se escribe
    }
    let k = key.to_ascii_uppercase();
    hk.vk = match k.as_bytes() {
        b"SPACE" => 0x20,
        [c @ (b'A'..=b'Z' | b'0'..=b'9')] => u16::from(*c),
        [b'F', rest @ ..] => {
            let n: u16 = std::str::from_utf8(rest).ok()?.parse().ok()?;
            if !(1..=24).contains(&n) || rest.starts_with(b"0") {
                return None;
            }
            0x70 + n - 1 // VK_F1…
        }
        _ => return None,
    };
    Some(hk)
}

/// Un texto que se enseña (nombre, autor…): de 1 a `max` caracteres, no solo
/// espacios, y sin caracteres de control (saltos de línea incluidos).
fn valid_text(t: &str, max: usize) -> bool {
    !t.trim().is_empty() && t.chars().count() <= max && !t.chars().any(char::is_control)
}

/// `version`: tres números separados por puntos (`1.0.0`), sin ceros a la
/// izquierda ni sufijos, para que la galería pueda compararlas.
pub fn valid_version(v: &str) -> bool {
    let parts: Vec<&str> = v.split('.').collect();
    parts.len() == 3
        && parts.iter().all(|p| {
            !p.is_empty()
                && p.len() <= 6
                && p.bytes().all(|b| b.is_ascii_digit())
                && (p.len() == 1 || !p.starts_with('0'))
        })
}

/// Una página que se puede abrir: `https://`, sin espacios ni caracteres de
/// control.
fn is_https_link(url: &str) -> bool {
    url.len() > "https://".len()
        && url.starts_with("https://")
        && !url.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// `id` en notación de dominio invertido: dos o más partes separadas por
/// puntos, cada una con minúsculas ASCII, cifras, `-` o `_`. Solo minúsculas
/// porque se usa como nombre de carpeta y Windows no distingue mayúsculas.
/// La primera parte no puede ser un nombre de dispositivo de Windows (`con`,
/// `nul`…), que lo es aunque lleve extensión.
pub fn valid_id(id: &str) -> bool {
    let parts: Vec<&str> = id.split('.').collect();
    id.len() <= MAX_ID
        && parts.len() >= 2
        && parts.iter().all(|p| {
            !p.is_empty()
                && p.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
        })
        && !is_device_name(parts[0])
}

/// Nombres de dispositivo de Windows (sin la extensión).
const ASSET_RULE_EN: &str =
    "a .png image inside assets/, with names made of ASCII letters and digits, “.”, “-” and “_”";
const ASSET_RULE: &str =
    "una imagen .png dentro de assets/, con nombres de letras y cifras ASCII, «.», «-» y «_»";

/// Ruta de una imagen: `assets/` y de 1 a 4 nombres que cumplen la lista
/// blanca de los paquetes (§1), acabada en `.png`. Sin `..`, rutas absolutas
/// ni otras carpetas: un campo de internet no puede sacar la imagen de
/// `assets/`.
pub fn valid_asset(path: &str) -> bool {
    let Some(rest) = path.strip_prefix("assets/") else {
        return false;
    };
    let parts: Vec<&str> = rest.split('/').collect();
    path.len() <= MAX_ASSET_PATH
        && (1..=4).contains(&parts.len())
        && parts.iter().all(|p| {
            !p.is_empty()
                && p.len() <= 64
                && !p.starts_with('.')
                && !p.ends_with('.')
                && p.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
                && !is_device_name(p.split('.').next().unwrap_or(p))
        })
        && parts
            .last()
            .is_some_and(|l| l.to_ascii_lowercase().ends_with(".png"))
}

pub fn is_device_name(stem: &str) -> bool {
    let s = stem.to_ascii_lowercase();
    matches!(
        s.as_str(),
        "con" | "prn" | "aux" | "nul" | "conin$" | "conout$"
    ) || ((s.starts_with("com") || s.starts_with("lpt"))
        && s.len() == 4
        && s.as_bytes()[3].is_ascii_digit())
}

/// Por ahora un widget de acción es siempre una columna con un `input` y,
/// opcionalmente, un `list` debajo.
fn check_action_ui(nodes: &[Node]) -> Result<(), String> {
    let shape = crate::lang::t(
        "in format 1, an action widget must be a \"column\" with an \"input\" and, optionally, a \"list\" below it",
        "en el formato 1, un widget de acción debe ser una \"column\" con un \"input\" y, opcionalmente, un \"list\" debajo",
    );
    let Node::Column(kids) = &nodes[0] else {
        return Err(shape.into());
    };
    match kids.as_slice() {
        [i] | [i, _] if !matches!(nodes[*i], Node::Input { .. }) => Err(shape.into()),
        [_] => Ok(()),
        [_, l] if matches!(nodes[*l], Node::List { .. }) => Ok(()),
        _ => Err(shape.into()),
    }
}

/// Contexto de `build` que se hereda hacia abajo.
#[derive(Clone, Copy)]
struct Ctx<'a> {
    action: bool,
    in_row: bool,
    /// Dentro de una columna que se recorre: ahí no cabe otra, ni una nota
    /// (que ya se recorre sola).
    in_scroll: bool,
    settings: &'a [Setting],
}

/// Comprueba el peso total de `assets/` (si existe). Los enlaces simbólicos y
/// otros puntos de reanálisis se rechazan: un widget no puede apuntar fuera
/// de su carpeta.
pub fn check_assets(dir: &Path) -> Result<(), String> {
    fn walk(dir: &Path, total: &mut u64) -> Result<(), String> {
        let entries = std::fs::read_dir(dir).map_err(|e| format!("assets: {e}"))?;
        for entry in entries {
            let entry = entry.map_err(|e| format!("assets: {e}"))?;
            let meta =
                std::fs::symlink_metadata(entry.path()).map_err(|e| format!("assets: {e}"))?;
            if meta.is_symlink() {
                return Err(crate::lang::t(
                    "assets: links aren’t allowed",
                    "assets: no se admiten enlaces",
                )
                .into());
            }
            if meta.is_dir() {
                walk(&entry.path(), total)?;
            } else {
                *total += meta.len();
                if *total > MAX_ASSETS_BYTES {
                    return Err(crate::tr!(
                        "assets/ is over the {} MB limit",
                        "assets/ supera el límite de {} MB",
                        MAX_ASSETS_BYTES / (1024 * 1024)
                    ));
                }
            }
        }
        Ok(())
    }
    match std::fs::symlink_metadata(dir) {
        Err(_) => Ok(()), // sin assets/
        Ok(m) if m.is_symlink() => Err(crate::lang::t(
            "assets: links aren’t allowed",
            "assets: no se admiten enlaces",
        )
        .into()),
        Ok(m) if !m.is_dir() => {
            Err(crate::lang::t("assets must be a folder", "assets debe ser una carpeta").into())
        }
        Ok(_) => walk(dir, &mut 0),
    }
}

/// "500ms" no se admite: el formato trabaja en segundos o más.
fn parse_interval(s: &str) -> Option<u32> {
    let (num, mul) = match s.as_bytes().last()? {
        b's' => (&s[..s.len() - 1], 1000),
        b'm' => (&s[..s.len() - 1], 60_000),
        b'h' => (&s[..s.len() - 1], 3_600_000),
        _ => return None,
    };
    let n: u32 = num.parse().ok().filter(|&n| n > 0)?;
    n.checked_mul(mul)
}

/// El `placeholder` (opcional) de `input` y `note`.
fn parse_placeholder(v: &Value, path: &str) -> Result<String, String> {
    match v.get("placeholder") {
        None => Ok(String::new()),
        Some(p) => p
            .as_str()
            .filter(|p| p.chars().count() <= MAX_PLACEHOLDER)
            .map(str::to_owned)
            .ok_or_else(|| {
                crate::tr!(
                    "{path}: \"placeholder\" must be text of up to {MAX_PLACEHOLDER} characters",
                    "{path}: \"placeholder\" debe ser texto de hasta {MAX_PLACEHOLDER} caracteres"
                )
            }),
    }
}

/// `x` o `y` de una pieza de `free`.
fn parse_pos(v: &Value, key: &str, path: &str) -> Result<Pos, String> {
    let bad = || {
        crate::tr!(
            "{path}: \"{key}\" must be \"start\", \"center\", \"end\" or a number from 0 to {MAX_SIZE}",
            "{path}: \"{key}\" debe ser \"start\", \"center\", \"end\" o un número de 0 a {MAX_SIZE}"
        )
    };
    Ok(match v.get(key) {
        None => Pos::Start,
        Some(Value::String(s)) => match s.as_str() {
            "start" => Pos::Start,
            "center" => Pos::Center,
            "end" => Pos::End,
            _ => return Err(bad()),
        },
        Some(n) => Pos::At(
            n.as_f64()
                .filter(|n| (0.0..=f64::from(MAX_SIZE)).contains(n))
                .ok_or_else(bad)? as f32,
        ),
    })
}

/// El `scroll` de una columna: `true` (solo la primera: todo el alto del
/// widget) o el alto que se ve. `None`: no se recorre.
fn parse_scroll(
    v: &Value,
    path: &str,
    depth: usize,
    ctx: Ctx,
) -> Result<Option<Option<f32>>, String> {
    let h = match v.get("scroll") {
        None | Some(Value::Bool(false)) => return Ok(None),
        Some(Value::Bool(true)) if depth == 1 => None,
        Some(s) => Some(
            s.as_f64()
                .filter(|h| (MIN_SCROLL_H..=f64::from(MAX_SIZE)).contains(h))
                .ok_or_else(|| {
                    crate::tr!(
                        "{path}: \"scroll\" must be a number from {MIN_SCROLL_H} to {MAX_SIZE} (or true, only in the first \"column\")",
                        "{path}: \"scroll\" debe ser un número de {MIN_SCROLL_H} a {MAX_SIZE} (o true, solo en la primera \"column\")"
                    )
                })? as f32,
        ),
    };
    if ctx.in_row || ctx.in_scroll || ctx.action {
        return Err(crate::tr!(
            "{path}: a \"column\" with \"scroll\" can’t go inside \"row\", \"grid\", another one with \"scroll\" or a search widget",
            "{path}: una \"column\" con \"scroll\" no puede ir dentro de \"row\", \"grid\", otra con \"scroll\" ni un buscador"
        ));
    }
    Ok(Some(h))
}

fn build(
    v: &Value,
    sources: &mut [Source],
    nodes: &mut Vec<Node>,
    paints: &mut Vec<Paint>,
    path: &str,
    depth: usize,
    ctx: Ctx,
) -> Result<usize, String> {
    if nodes.len() >= MAX_NODES {
        return Err(crate::tr!(
            "the widget is over the limit of {MAX_NODES} nodes",
            "el widget supera el límite de {MAX_NODES} nodos"
        ));
    }
    if depth > MAX_UI_DEPTH {
        return Err(crate::tr!(
            "{path}: \"ui\" is nested deeper than {MAX_UI_DEPTH}",
            "{path}: anidamiento de \"ui\" mayor que {MAX_UI_DEPTH}"
        ));
    }
    let ty = v
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| crate::tr!("{path}: \"type\" is missing", "{path}: falta \"type\""))?;
    let idx = nodes.len();
    nodes.push(Node::Column(Vec::new())); // se reemplaza abajo
    paints.push(Paint::default());
    let color = v.get("color");
    if color.is_some()
        && matches!(
            ty,
            "column" | "row" | "grid" | "free" | "input" | "list" | "note"
        )
    {
        return Err(crate::tr!(
            "{path}: \"color\" only works in \"text\", \"bar\", \"ring\", \"sparkline\", \"image\", \"button\" and \"calendar\"",
            "{path}: \"color\" solo vale en \"text\", \"bar\", \"ring\", \"sparkline\", \"image\", \"button\" y \"calendar\""
        ));
    }
    let node = match ty {
        "column" | "row" => {
            let list = v.get("children").and_then(Value::as_array).ok_or_else(|| {
                crate::tr!(
                    "{path}: \"{ty}\" needs \"children\"",
                    "{path}: \"{ty}\" necesita \"children\""
                )
            })?;
            let scroll = match ty {
                "column" => parse_scroll(v, path, depth, ctx)?,
                _ => None,
            };
            let mut kids = Vec::with_capacity(list.len());
            for (i, c) in list.iter().enumerate() {
                kids.push(build(
                    c,
                    sources,
                    nodes,
                    paints,
                    &format!("{path}.children[{i}]"),
                    depth + 1,
                    Ctx {
                        in_row: ctx.in_row || ty == "row",
                        in_scroll: ctx.in_scroll || scroll.is_some(),
                        ..ctx
                    },
                )?);
            }
            if ty == "row" {
                Node::Row(kids)
            } else if let Some(h) = scroll {
                Node::Scroll { h, kids }
            } else {
                Node::Column(kids)
            }
        }
        "text" => {
            let value = v.get("value").and_then(Value::as_str).ok_or_else(|| {
                crate::tr!(
                    "{path}: \"text\" needs \"value\"",
                    "{path}: \"text\" necesita \"value\""
                )
            })?;
            let style = match v.get("style").and_then(Value::as_str) {
                Some("display") => Style::Display,
                Some("title") => Style::Title,
                Some("body") => Style::Body,
                Some("caption") => Style::Caption,
                Some(s) => {
                    return Err(crate::tr!(
                        "{path}: unknown style \"{s}\": {NEWER_EN}",
                        "{path}: estilo \"{s}\" desconocido: {NEWER}"
                    ));
                }
                None if v.get("style").is_none() => Style::Body,
                None => {
                    return Err(crate::tr!(
                        "{path}: \"style\" must be text",
                        "{path}: \"style\" debe ser texto"
                    ));
                }
            };
            let tpl =
                parse_template(value, sources, ctx.settings).map_err(|e| format!("{path}: {e}"))?;
            paints[idx] = parse_paint(color, None, sources, ctx.settings)
                .map_err(|e| format!("{path}: {e}"))?;
            let size = match v.get("size") {
                None => None,
                Some(s) => Some(
                    s.as_f64()
                        .filter(|n| (MIN_FONT..=MAX_FONT).contains(n))
                        .ok_or_else(|| {
                            crate::tr!(
                                "{path}: \"size\" must be a number from {MIN_FONT} to {MAX_FONT}",
                                "{path}: \"size\" debe ser un número de {MIN_FONT} a {MAX_FONT}"
                            )
                        })? as f32,
                ),
            };
            let font = match v.get("font") {
                None => None,
                Some(f) => {
                    let name = f.as_str().ok_or_else(|| {
                        crate::tr!(
                            "{path}: \"font\" must be text",
                            "{path}: \"font\" debe ser texto"
                        )
                    })?;
                    Some(FONTS.iter().position(|n| *n == name).ok_or_else(|| {
                        crate::tr!(
                            "{path}: unknown font \"{name}\": {NEWER_EN}",
                            "{path}: fuente \"{name}\" desconocida: {NEWER}"
                        )
                    })?)
                }
            };
            Node::Text {
                tpl,
                style,
                size,
                font,
            }
        }
        "bar" => {
            if ctx.in_row {
                return Err(crate::tr!(
                    "{path}: \"bar\" takes the full width and can’t go inside \"row\"",
                    "{path}: \"bar\" ocupa todo el ancho y no puede ir dentro de \"row\""
                ));
            }
            let value = parse_num(v.get("value"), sources, ctx.settings)
                .map_err(|e| format!("{path}: {e}"))?;
            paints[idx] = parse_paint(color, Some(value), sources, ctx.settings)
                .map_err(|e| format!("{path}: {e}"))?;
            Node::Bar(value)
        }
        "ring" => {
            let value = parse_num(v.get("value"), sources, ctx.settings)
                .map_err(|e| format!("{path}: {e}"))?;
            let label = match v.get("label") {
                None => Vec::new(),
                Some(l) => {
                    let l = l.as_str().ok_or_else(|| {
                        crate::tr!(
                            "{path}: \"label\" must be text",
                            "{path}: \"label\" debe ser texto"
                        )
                    })?;
                    parse_template(l, sources, ctx.settings).map_err(|e| format!("{path}: {e}"))?
                }
            };
            paints[idx] = parse_paint(color, Some(value), sources, ctx.settings)
                .map_err(|e| format!("{path}: {e}"))?;
            Node::Ring { value, label }
        }
        "grid" => {
            if ctx.in_row {
                return Err(crate::tr!(
                    "{path}: \"grid\" takes the full width and can’t go inside \"row\" or another \"grid\"",
                    "{path}: \"grid\" ocupa todo el ancho y no puede ir dentro de \"row\" ni de otro \"grid\""
                ));
            }
            let columns = v
                .get("columns")
                .and_then(Value::as_u64)
                .filter(|c| (1..=MAX_COLUMNS).contains(c))
                .ok_or_else(|| {
                    crate::tr!("{path}: \"grid\" needs \"columns\", a whole number from 1 to {MAX_COLUMNS}", "{path}: \"grid\" necesita \"columns\", un entero de 1 a {MAX_COLUMNS}")
                })? as usize;
            let list = v.get("children").and_then(Value::as_array).ok_or_else(|| {
                crate::tr!(
                    "{path}: \"grid\" needs \"children\"",
                    "{path}: \"grid\" necesita \"children\""
                )
            })?;
            let mut kids = Vec::with_capacity(list.len());
            for (i, c) in list.iter().enumerate() {
                kids.push(build(
                    c,
                    sources,
                    nodes,
                    paints,
                    &format!("{path}.children[{i}]"),
                    depth + 1,
                    // Lo que ocupa todo el ancho no cabe en una celda.
                    Ctx {
                        in_row: true,
                        ..ctx
                    },
                )?);
            }
            let start = match v.get("align").map(Value::as_str) {
                None | Some(Some("center")) => false,
                Some(Some("start")) => true,
                _ => {
                    return Err(crate::tr!(
                        "{path}: \"align\" must be \"center\" or \"start\"",
                        "{path}: \"align\" debe ser \"center\" o \"start\""
                    ));
                }
            };
            Node::Grid {
                columns,
                start,
                kids,
            }
        }
        "free" => {
            if depth > 1 {
                return Err(crate::tr!(
                    "{path}: \"free\" can only be the first component of \"ui\"",
                    "{path}: \"free\" solo puede ser el primer componente de \"ui\""
                ));
            }
            let list = v.get("children").and_then(Value::as_array).ok_or_else(|| {
                crate::tr!(
                    "{path}: \"free\" needs \"children\"",
                    "{path}: \"free\" necesita \"children\""
                )
            })?;
            let mut kids = Vec::with_capacity(list.len());
            let mut spots = Vec::with_capacity(list.len());
            for (i, c) in list.iter().enumerate() {
                let path = format!("{path}.children[{i}]");
                spots.push(Spot {
                    x: parse_pos(c, "x", &path)?,
                    y: parse_pos(c, "y", &path)?,
                    // `image` ya tiene su `w`.
                    w: match c.get("w") {
                        Some(w) if c["type"] != "image" => Some(
                            w.as_f64()
                                .filter(|n| (MIN_FREE_W..=f64::from(MAX_SIZE)).contains(n))
                                .ok_or_else(|| {
                                    crate::tr!(
                                        "{path}: \"w\" must be a number from {MIN_FREE_W} to {MAX_SIZE}",
                                        "{path}: \"w\" debe ser un número de {MIN_FREE_W} a {MAX_SIZE}"
                                    )
                                })? as f32,
                        ),
                        _ => None,
                    },
                });
                kids.push(build(c, sources, nodes, paints, &path, depth + 1, ctx)?);
            }
            Node::Free { kids, spots }
        }
        "divider" => {
            if ctx.in_row {
                return Err(crate::tr!(
                    "{path}: \"divider\" takes the full width and can’t go inside \"row\" or \"grid\"",
                    "{path}: \"divider\" ocupa todo el ancho y no puede ir dentro de \"row\" ni de \"grid\""
                ));
            }
            Node::Divider
        }
        "sparkline" => {
            if ctx.in_row {
                return Err(crate::tr!(
                    "{path}: \"sparkline\" takes the full width and can’t go inside \"row\" or \"grid\"",
                    "{path}: \"sparkline\" ocupa todo el ancho y no puede ir dentro de \"row\" ni de \"grid\""
                ));
            }
            const VALUE_EN: &str =
                "\"value\" must be exactly \"{{source.field}}\", with a \"system\" source";
            const VALUE: &str =
                "\"value\" debe ser exactamente \"{{fuente.campo}}\", con una fuente \"system\"";
            let s = v
                .get("value")
                .and_then(Value::as_str)
                .ok_or_else(|| crate::tr!("{path}: {VALUE_EN}", "{path}: {VALUE}"))?;
            let (src, field) = match *parse_template(s.trim(), sources, ctx.settings)
                .map_err(|e| format!("{path}: {e}"))?
                .as_slice()
            {
                [Seg::Var { src, field }] if sources[src].provider == Provider::System => {
                    (src, field)
                }
                _ => return Err(crate::tr!("{path}: {VALUE_EN}", "{path}: {VALUE}")),
            };
            let points = match v.get("points") {
                None => DEFAULT_POINTS,
                Some(p) => p
                    .as_u64()
                    .filter(|p| (MIN_POINTS..=MAX_POINTS).contains(p))
                    .ok_or_else(|| {
                        crate::tr!(
                            "{path}: \"points\" must be a whole number from {MIN_POINTS} to {MAX_POINTS}", "{path}: \"points\" debe ser un entero de {MIN_POINTS} a {MAX_POINTS}"
                        )
                    })? as usize,
            };
            let h = match v.get("h") {
                None => DEFAULT_SPARK_H,
                Some(h) => h
                    .as_f64()
                    .filter(|h| (MIN_SPARK_H..=MAX_SPARK_H).contains(h))
                    .ok_or_else(|| {
                        crate::tr!(
                            "{path}: \"h\" must be a number from {MIN_SPARK_H} to {MAX_SPARK_H}",
                            "{path}: \"h\" debe ser un número de {MIN_SPARK_H} a {MAX_SPARK_H}"
                        )
                    })? as f32,
            };
            let own = Num::Var { src, field };
            paints[idx] = parse_paint(color, Some(own), sources, ctx.settings)
                .map_err(|e| format!("{path}: {e}"))?;
            Node::Sparkline {
                src,
                field,
                points,
                h,
                percent: sources[src].is_percent(field),
            }
        }
        "calendar" => {
            if ctx.in_row {
                return Err(crate::tr!(
                    "{path}: \"calendar\" takes the full width and can’t go inside \"row\" or \"grid\"",
                    "{path}: \"calendar\" ocupa todo el ancho y no puede ir dentro de \"row\" ni de \"grid\""
                ));
            }
            let name = v.get("source").and_then(Value::as_str).ok_or_else(|| {
                crate::tr!(
                    "{path}: \"calendar\" needs \"source\" (a \"time\" source from \"data\")",
                    "{path}: \"calendar\" necesita \"source\" (una fuente \"time\" de \"data\")"
                )
            })?;
            let src = sources.iter().position(|s| s.name == name).ok_or_else(|| {
                crate::tr!(
                    "{path}: data source \"{name}\" isn’t declared in \"data\"",
                    "{path}: fuente de datos \"{name}\" no declarada en \"data\""
                )
            })?;
            if sources[src].provider != Provider::Time {
                return Err(crate::tr!(
                    "{path}: \"{name}\" isn’t a date (use the \"time\" provider)",
                    "{path}: \"{name}\" no es una fecha (usa el proveedor \"time\")"
                ));
            }
            sources[src].used = true;
            sources[src].fields |= time::DATE_FIELDS;
            paints[idx] = parse_paint(color, None, sources, ctx.settings)
                .map_err(|e| format!("{path}: {e}"))?;
            Node::Calendar { src }
        }
        "image" => {
            let tpl = parse_asset(v, ty, "src", sources, ctx.settings)
                .map_err(|e| format!("{path}: {e}"))?;
            let side = |k: &str| {
                v.get(k)
                    .and_then(Value::as_f64)
                    .filter(|n| (MIN_IMAGE..=MAX_IMAGE).contains(n))
                    .map(|n| n as f32)
                    .ok_or_else(|| {
                        crate::tr!("{path}: \"image\" needs \"{k}\", a number from {MIN_IMAGE} to {MAX_IMAGE}", "{path}: \"image\" necesita \"{k}\", un número de {MIN_IMAGE} a {MAX_IMAGE}")
                    })
            };
            let (w, h) = (side("w")?, side("h")?);
            paints[idx] = parse_paint(color, None, sources, ctx.settings)
                .map_err(|e| format!("{path}: {e}"))?;
            let crop = match v.get("crop") {
                None => None,
                Some(c) => Some(parse_crop(c).map_err(|e| format!("{path}: \"crop\": {e}"))?),
            };
            Node::Image {
                src: tpl,
                w,
                h,
                crop,
            }
        }
        "button" => {
            let icon = parse_asset(v, ty, "icon", sources, ctx.settings)
                .map_err(|e| format!("{path}: {e}"))?;
            let act = v.get("do").and_then(Value::as_str).ok_or_else(|| {
                crate::tr!(
                    "{path}: \"button\" needs \"do\" (e.g. \"media.toggle\")",
                    "{path}: \"button\" necesita \"do\" (p. ej. \"media.toggle\")"
                )
            })?;
            let act = Do::from_name(act).ok_or_else(|| {
                crate::tr!(
                    "{path}: unknown action \"{act}\": {NEWER_EN}",
                    "{path}: acción \"{act}\" desconocida: {NEWER}"
                )
            })?;
            // La fuente se declara, como con cualquier dato: así se ve en
            // `data` lo que usa el widget.
            let src = sources
                .iter()
                .position(|s| s.provider == Provider::Media)
                .ok_or_else(|| {
                    crate::tr!(
                        "{path}: music buttons need a \"media\" source in \"data\"",
                        "{path}: los botones de música necesitan una fuente \"media\" en \"data\""
                    )
                })?;
            sources[src].used = true;
            let size = match v.get("size") {
                None => DEFAULT_BUTTON,
                Some(s) => s
                    .as_f64()
                    .filter(|n| (MIN_BUTTON..=MAX_BUTTON).contains(n))
                    .ok_or_else(|| {
                        crate::tr!(
                            "{path}: \"size\" must be a number from {MIN_BUTTON} to {MAX_BUTTON}",
                            "{path}: \"size\" debe ser un número de {MIN_BUTTON} a {MAX_BUTTON}"
                        )
                    })? as f32,
            };
            paints[idx] = parse_paint(color, None, sources, ctx.settings)
                .map_err(|e| format!("{path}: {e}"))?;
            Node::Button {
                icon,
                act,
                src,
                size,
            }
        }
        "note" => {
            if ctx.in_scroll {
                return Err(crate::tr!(
                    "{path}: \"note\" can’t go inside a \"column\" with \"scroll\": it already scrolls",
                    "{path}: \"note\" no puede ir dentro de una \"column\" con \"scroll\": ya se recorre sola"
                ));
            }
            if ctx.in_row {
                return Err(crate::tr!(
                    "{path}: \"note\" takes the full width and can’t go inside \"row\" or \"grid\"",
                    "{path}: \"note\" ocupa todo el ancho y no puede ir dentro de \"row\" ni de \"grid\""
                ));
            }
            let h = v
                .get("h")
                .and_then(Value::as_f64)
                .filter(|h| (MIN_NOTE_H..=MAX_NOTE_H).contains(h))
                .ok_or_else(|| {
                    crate::tr!(
                        "{path}: \"note\" needs \"h\", a number from {MIN_NOTE_H} to {MAX_NOTE_H}",
                        "{path}: \"note\" necesita \"h\", un número de {MIN_NOTE_H} a {MAX_NOTE_H}"
                    )
                })? as f32;
            Node::Note {
                placeholder: parse_placeholder(v, path)?,
                h,
            }
        }
        "input" | "list" if !ctx.action => {
            return Err(crate::tr!(
                "{path}: \"{ty}\" is only available in action widgets (with \"action\")",
                "{path}: \"{ty}\" solo está disponible en widgets de acción (con \"action\")"
            ));
        }
        "input" => {
            let placeholder = parse_placeholder(v, path)?;
            Node::Input { placeholder }
        }
        "list" => {
            let name = v.get("items").and_then(Value::as_str).ok_or_else(|| {
                crate::tr!(
                    "{path}: \"list\" needs \"items\" (a source from \"data\")",
                    "{path}: \"list\" necesita \"items\" (una fuente de \"data\")"
                )
            })?;
            let src = sources.iter().position(|s| s.name == name).ok_or_else(|| {
                crate::tr!(
                    "{path}: data source \"{name}\" isn’t declared in \"data\"",
                    "{path}: fuente de datos \"{name}\" no declarada en \"data\""
                )
            })?;
            if sources[src].provider != Provider::Apps {
                return Err(crate::tr!(
                    "{path}: \"{name}\" isn’t a list (use the \"apps\" provider)",
                    "{path}: \"{name}\" no es una lista (usa el proveedor \"apps\")"
                ));
            }
            sources[src].used = true;
            let max = match v.get("max") {
                None => MAX_LIST,
                Some(m) => m
                    .as_u64()
                    .filter(|m| (1..=MAX_LIST as u64).contains(m))
                    .ok_or_else(|| {
                        crate::tr!(
                            "{path}: \"max\" must be a whole number from 1 to {MAX_LIST}",
                            "{path}: \"max\" debe ser un entero de 1 a {MAX_LIST}"
                        )
                    })? as usize,
            };
            Node::List { max }
        }
        _ => {
            return Err(crate::tr!(
                "{path}: unknown component \"{ty}\": {NEWER_EN}",
                "{path}: componente \"{ty}\" desconocido: {NEWER}"
            ));
        }
    };
    nodes[idx] = node;
    Ok(idx)
}

/// La ruta de una imagen de `assets/` (la clave `key` del componente `ty`),
/// que puede llevar campos y ajustes.
fn parse_asset(
    v: &Value,
    ty: &str,
    key: &str,
    sources: &mut [Source],
    settings: &[Setting],
) -> Result<Vec<Seg>, String> {
    let s = v.get(key).and_then(Value::as_str).ok_or_else(|| {
        crate::tr!(
            "\"{ty}\" needs \"{key}\" (e.g. \"assets/icon.png\")",
            "\"{ty}\" necesita \"{key}\" (p. ej. \"assets/icono.png\")"
        )
    })?;
    let tpl = parse_template(s, sources, settings)?;
    match tpl.first() {
        Some(Seg::Lit(l)) if l.starts_with("assets/") => {}
        _ => {
            return Err(crate::tr!(
                "\"{key}\" must start with \"assets/\" (images go in the widget’s assets folder)",
                "\"{key}\" debe empezar por \"assets/\" (las imágenes van en la carpeta assets del widget)"
            ));
        }
    }
    if let [Seg::Lit(l)] = tpl.as_slice()
        && !valid_asset(l)
    {
        return Err(crate::tr!(
            "\"{key}\": {ASSET_RULE_EN}",
            "\"{key}\": {ASSET_RULE}"
        ));
    }
    Ok(tpl)
}

/// `color` de `text`, `bar` y `ring` (§3): un nombre, o un objeto con
/// `default`, `from` (el campo que se mira; en `bar` y `ring`, si falta, su
/// `value`) y `when` (reglas `above` / `below` con su `color`).
fn parse_paint(
    v: Option<&Value>,
    own: Option<Num>,
    sources: &mut [Source],
    settings: &[Setting],
) -> Result<Paint, String> {
    const NAMES_EN: &str = "\"accent\", \"good\", \"warn\", \"bad\" or \"muted\"";
    const NAMES: &str = "\"accent\", \"good\", \"warn\", \"bad\" o \"muted\"";
    let ink = |v: &Value, what: &str| -> Result<Ink, String> {
        let s = v
            .as_str()
            .ok_or_else(|| crate::tr!("{what} must be {NAMES_EN}", "{what} debe ser {NAMES}"))?;
        Ink::from_name(s).ok_or_else(|| {
            crate::tr!(
                "unknown color \"{s}\": {NEWER_EN}",
                "color \"{s}\" desconocido: {NEWER}"
            )
        })
    };
    let obj = match v {
        None => return Ok(Paint::default()),
        Some(Value::String(_)) => {
            return Ok(Paint {
                base: ink(v.unwrap(), "\"color\"")?,
                ..Paint::default()
            });
        }
        Some(Value::Object(o)) => o,
        Some(_) => {
            return Err(crate::tr!(
                "\"color\" must be {NAMES_EN}, or an object with \"when\"",
                "\"color\" debe ser {NAMES}, o un objeto con \"when\""
            ));
        }
    };
    let base = match obj.get("default") {
        None => Ink::Default,
        Some(d) => ink(d, "\"color.default\"")?,
    };
    let from = match obj.get("from") {
        Some(f) => {
            let from_shape = crate::lang::t(
                "\"color.from\" must be exactly \"{{source.field}}\"",
                "\"color.from\" debe ser exactamente \"{{fuente.campo}}\"",
            );
            let f = f.as_str().ok_or(from_shape)?;
            match *parse_template(f.trim(), sources, settings)?.as_slice() {
                [Seg::Var { src, field }] => Num::Var { src, field },
                _ => return Err(from_shape.into()),
            }
        }
        None => own.ok_or(crate::lang::t(
            "\"color\" with conditions needs \"from\" (the field to check)",
            "\"color\" con condiciones necesita \"from\" (el campo que se mira)",
        ))?,
    };
    let list = obj
        .get("when")
        .and_then(Value::as_array)
        .filter(|l| (1..=MAX_RULES).contains(&l.len()))
        .ok_or_else(|| {
            crate::tr!(
                "\"color.when\" must be a list of 1 to {MAX_RULES} rules",
                "\"color.when\" debe ser una lista de 1 a {MAX_RULES} reglas"
            )
        })?;
    let mut when = Vec::with_capacity(list.len());
    for (i, r) in list.iter().enumerate() {
        let at = format!("\"color.when[{i}]\"");
        let (above, n) = match (r.get("above"), r.get("below")) {
            (Some(n), None) => (true, n),
            (None, Some(n)) => (false, n),
            _ => {
                return Err(crate::tr!(
                    "{at} needs \"above\" or \"below\" (one of them)",
                    "{at} necesita \"above\" o \"below\" (uno de los dos)"
                ));
            }
        };
        let n = n
            .as_f64()
            .filter(|n| n.abs() <= MAX_THRESHOLD)
            .ok_or_else(|| {
                crate::tr!(
                    "{at}: the threshold must be a number",
                    "{at}: el umbral debe ser un número"
                )
            })?;
        let c = r
            .get("color")
            .ok_or_else(|| crate::tr!("{at} needs \"color\"", "{at} necesita \"color\""))?;
        when.push(Rule {
            above,
            at: n as f32,
            ink: ink(c, &format!("{at}.color"))?,
        });
    }
    Ok(Paint {
        base,
        from: Some(from),
        when,
    })
}

/// `value` de `bar` y `ring`: un número de 0 a 100 o exactamente
/// `"{{fuente.campo}}"` con un campo porcentual.
fn parse_num(
    v: Option<&Value>,
    sources: &mut [Source],
    settings: &[Setting],
) -> Result<Num, String> {
    let range = crate::lang::t(
        "\"value\" must be a number from 0 to 100 or \"{{source.field}}\"",
        "\"value\" debe ser un número de 0 a 100 o \"{{fuente.campo}}\"",
    );
    match v {
        None => Err(crate::lang::t("\"value\" is missing", "falta \"value\"").into()),
        Some(Value::Number(n)) => n
            .as_f64()
            .filter(|x| (0.0..=100.0).contains(x))
            .map(|x| Num::Const(x as f32))
            .ok_or_else(|| range.into()),
        Some(Value::String(s)) => match *parse_template(s.trim(), sources, settings)?.as_slice() {
            [Seg::Var { src, field }] => {
                if sources[src].is_percent(field) {
                    Ok(Num::Var { src, field })
                } else {
                    Err(crate::tr!(
                        "\"{}.{}\" isn’t a percentage (0–100)",
                        "\"{}.{}\" no es un porcentaje (0–100)",
                        sources[src].name,
                        sources[src].field_name(field)
                    ))
                }
            }
            _ => Err(range.into()),
        },
        Some(_) => Err(range.into()),
    }
}

/// Parte "a{{src.campo}}b" en segmentos y marca la fuente como usada.
/// `{{settings.ajuste.campo}}` es un ajuste de la copia.
fn parse_template(
    s: &str,
    sources: &mut [Source],
    settings: &[Setting],
) -> Result<Vec<Seg>, String> {
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(open) = rest.find("{{") {
        if open > 0 {
            out.push(Seg::Lit(rest[..open].to_owned()));
        }
        let after = &rest[open + 2..];
        let close = after.find("}}").ok_or(crate::lang::t(
            "template with no closing \"}}\"",
            "plantilla sin cerrar \"}}\"",
        ))?;
        let expr = after[..close].trim();
        let (src_name, field_name) = expr.split_once('.').ok_or_else(|| {
            crate::tr!(
                "\"{{{{{expr}}}}}\": use {{{{source.field}}}}",
                "\"{{{{{expr}}}}}\": usa {{{{fuente.campo}}}}"
            )
        })?;
        if src_name == "settings" {
            let (set_name, field_name) = field_name.split_once('.').ok_or_else(|| {
                crate::tr!(
                    "\"{{{{{expr}}}}}\": use {{{{settings.setting.field}}}}",
                    "\"{{{{{expr}}}}}\": usa {{{{settings.ajuste.campo}}}}"
                )
            })?;
            let setting = settings
                .iter()
                .position(|s| s.name == set_name)
                .ok_or_else(|| {
                    crate::tr!(
                        "setting \"{set_name}\" isn’t declared in \"settings\"",
                        "ajuste \"{set_name}\" no declarado en \"settings\""
                    )
                })?;
            let field = settings[setting].field_index(field_name).ok_or_else(|| {
                crate::tr!(
                    "the setting \"{set_name}\" has no field \"{field_name}\"",
                    "el ajuste \"{set_name}\" no tiene el campo \"{field_name}\""
                )
            })?;
            out.push(Seg::Set { setting, field });
            rest = &after[close + 2..];
            continue;
        }
        let src = sources
            .iter()
            .position(|d| d.name == src_name)
            .ok_or_else(|| {
                crate::tr!(
                    "data source \"{src_name}\" isn’t declared in \"data\"",
                    "fuente de datos \"{src_name}\" no declarada en \"data\""
                )
            })?;
        let field = sources[src].field_index(field_name).ok_or_else(|| {
            let names = sources[src].field_names();
            let has = if names.is_empty() {
                String::new()
            } else {
                crate::tr!(" (it has: {})", " (tiene: {})", names.join(", "))
            };
            crate::tr!(
                "\"{src_name}\" has no field \"{field_name}\"{has}",
                "\"{src_name}\" no tiene el campo \"{field_name}\"{has}"
            )
        })?;
        sources[src].used = true;
        sources[src].fields |= 1u64.checked_shl(field as u32).unwrap_or(0);
        out.push(Seg::Var { src, field });
        rest = &after[close + 2..];
    }
    if !rest.is_empty() {
        out.push(Seg::Lit(rest.to_owned()));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::Shape;

    #[test]
    fn loads_clock_example() {
        let w = load(include_str!("../examples/clock/widget.json")).unwrap();
        assert_eq!((w.w, w.h, w.surface), (260.0, 120.0, Surface::Glass));
        assert_eq!(w.sources.len(), 1);
        assert_eq!(w.sources[0].every_ms, 1000);
        assert!(w.sources[0].used);
        assert_eq!(w.nodes.len(), 5);
        let Node::Text {
            tpl,
            style,
            size: None,
            font: None,
        } = &w.nodes[2]
        else {
            panic!()
        };
        assert_eq!(*style, Style::Display);
        assert_eq!(
            tpl,
            &[
                Seg::Var { src: 0, field: 0 },
                Seg::Lit(":".into()),
                Seg::Var { src: 0, field: 1 }
            ]
        );
    }

    #[test]
    fn intervals() {
        assert_eq!(parse_interval("1s"), Some(1000));
        assert_eq!(parse_interval("5m"), Some(300_000));
        assert_eq!(parse_interval("0s"), None);
        assert_eq!(parse_interval("1"), None);
    }

    #[test]
    fn rejects_bad_widgets() {
        let base = include_str!("../examples/clock/widget.json");
        for (from, to) in [
            ("\"1s\"", "\"100ms\""),
            ("{{now.ss}}", "{{now.xx}}"),
            ("{{now.ss}}", "{{later.ss}}"),
            ("\"caption\"", "\"huge\""),
            ("\"row\"", "\"grid\""),
            ("\"format\": 1", "\"format\": 2"),
            ("\"format\": 1", "\"format\": 1.5"),
            ("\"w\": 260", "\"w\": 5"),
        ] {
            let src = base.replacen(from, to, 1);
            assert!(load(&src).is_err(), "{from} -> {to}");
        }
    }

    /// Lo que el formato 1 fijó: versiones, nombres, metadatos, el borrador 0
    /// y los avisos de «actualiza Harusaka».
    #[test]
    fn format_1_rules() {
        let base = include_str!("../examples/clock/widget.json");
        let w = load(base).unwrap();
        assert_eq!(w.author.as_deref(), Some("Harusaka"));
        assert_eq!(w.license.as_deref(), Some("Apache-2.0"));
        assert!(w.description.is_some());
        assert_eq!(w.homepage, None);
        // El borrador 0 se sigue leyendo.
        assert!(load(&base.replacen("\"format\": 1", "\"format\": 0", 1)).is_ok());
        let err = load(&base.replacen("\"format\": 1", "\"format\": 7", 1)).unwrap_err();
        assert!(
            err.contains("formato 7") && err.contains("actualiza Harusaka"),
            "{err}"
        );

        for v in ["1.0.0", "0.10.2", "12.0.999999"] {
            assert!(valid_version(v), "{v}");
        }
        for v in [
            "1.0",
            "1.0.0.0",
            "v1.0.0",
            "1.0.0-beta",
            "01.0.0",
            "1..0",
            "1.0.1234567",
            "",
        ] {
            assert!(!valid_version(v), "{v}");
        }
        let with = |from: &str, to: &str| load(&base.replacen(from, to, 1));
        assert!(with("\"1.1.0\"", "\"1.0\"").is_err());
        assert!(with("\"Clock\"", "\"\"").is_err());
        assert!(with("\"Clock\"", "\"   \"").is_err());
        assert!(with("\"Clock\"", &format!("\"{}\"", "x".repeat(65))).is_err());
        assert!(with("\"Clock\"", &format!("\"{}\"", "x".repeat(64))).is_ok());
        assert!(with("\"Harusaka\"", "\"Ana\\nB\"").is_err());
        assert!(with("\"Harusaka\"", "3").is_err());
        let home = |url: &str| {
            with(
                "\"license\"",
                &format!("\"homepage\": \"{url}\", \"license\""),
            )
        };
        assert_eq!(
            home("https://ejemplo.com/reloj")
                .unwrap()
                .homepage
                .as_deref(),
            Some("https://ejemplo.com/reloj")
        );
        assert!(home("http://ejemplo.com").is_err());
        assert!(home("https://ejemplo .com").is_err());
        assert!(home("https://").is_err());

        // Nombres de fuentes y de campos: letras ASCII, cifras y «_».
        assert!(with("\"now\":", "\"a.b\":").is_err());
        assert!(
            with("\"now\":", "\"ahora_2\":")
                .unwrap_err()
                .contains("\"now\"")
        );
        // `style` es opcional (`body`); si está, tiene que ser texto.
        assert!(with("\"style\": \"caption\"", "\"style\": 3").is_err());
        // `size` también: un número razonable.
        let sized = |n: &str| {
            with(
                "\"style\": \"caption\"",
                &format!("\"style\": \"caption\", \"size\": {n}"),
            )
        };
        assert!(
            sized("31.5")
                .unwrap()
                .nodes
                .iter()
                .any(|n| matches!(n, Node::Text { size: Some(s), .. } if *s == 31.5))
        );
        // `font`: una de la lista; las que lleguen después piden actualizar.
        let font = |f: &str| {
            with(
                "\"style\": \"caption\"",
                &format!("\"style\": \"caption\", \"font\": {f}"),
            )
        };
        for name in FONTS {
            assert!(font(&format!("\"{name}\"")).is_ok(), "{name}");
        }
        assert!(font("\"Arial\"").unwrap_err().contains(NEWER));
        assert!(font("3").is_err());
        for bad in ["7", "201", "\"20\"", "null"] {
            assert!(sized(bad).unwrap_err().contains("\"size\""), "{bad}");
        }
        let plain = with(", \"style\": \"caption\"", "").unwrap();
        assert!(plain.nodes.iter().any(|n| matches!(
            n,
            Node::Text {
                style: Style::Body,
                ..
            }
        )));

        // Lo que el formato no conoce pide actualizar Harusaka.
        for (from, to) in [
            ("\"row\"", "\"table\""),
            ("\"caption\"", "\"huge\""),
            ("\"time\"", "\"calendar\""),
        ] {
            let err = with(from, to).unwrap_err();
            assert!(err.contains("actualiza Harusaka"), "{to}: {err}");
        }
    }

    /// La guía «Tu primer widget» funciona tal como está escrita: su widget
    /// carga, con los cambios que propone, y el error del campo mal escrito
    /// dice qué campos hay.
    #[test]
    fn first_widget_guide() {
        // Con CRLF si git lo saca así (como en la integración continua).
        for (doc, id) in [
            (
                include_str!("../docs/primer-widget.md"),
                "dev.tunombre.mi-reloj",
            ),
            (
                include_str!("../docs/first-widget.md"),
                "dev.yourname.my-clock",
            ),
        ] {
            let doc = doc.replace("\r\n", "\n");
            let first = doc
                .split("```json\n")
                .nth(1)
                .unwrap()
                .split("```")
                .next()
                .unwrap();
            let w = load(first).unwrap();
            assert_eq!(w.id, id);

            let row = doc
                .split("```json\n")
                .nth(2)
                .unwrap()
                .split("```")
                .next()
                .unwrap();
            let with_row = first.replace("\"1m\"", "\"1s\"").replace(
                "{ \"type\": \"text\", \"value\": \"{{now.hh}}:{{now.mm}}\", \"style\": \"display\" },",
                &format!("{},", row.trim()),
            );
            assert!(with_row.contains("\"row\"") && with_row.contains("\"1s\""));
            assert!(load(&with_row).is_ok(), "{with_row}");

            let system = first
                .replace(
                    "\"now\": { \"provider\": \"time\", \"every\": \"1m\" }",
                    "\"now\": { \"provider\": \"time\", \"every\": \"1m\" }, \"sys\": { \"provider\": \"system\", \"every\": \"2s\" }",
                )
                .replace(
                    "\"style\": \"caption\" }",
                    "\"style\": \"caption\" }, { \"type\": \"bar\", \"value\": \"{{sys.cpu}}\" }, { \"type\": \"ring\", \"value\": \"{{sys.mem}}\", \"label\": \"{{sys.mem}}%\" }",
                );
            assert!(system.contains("\"sys\"") && system.contains("\"ring\""));
            assert!(load(&system).is_ok(), "{system}");

            let err = load(&first.replace("{{now.mm}}", "{{now.minutos}}")).unwrap_err();
            assert!(err.contains("\"minutos\" (tiene: hh, mm, ss"), "{err}");
        }
    }

    #[test]
    fn unused_source_is_not_started() {
        let src = include_str!("../examples/clock/widget.json")
            .replace("{{now.hh}}:{{now.mm}}", "hola")
            .replace("{{now.ss}}", "")
            .replace("{{now.date_long}}", "");
        assert!(!load(&src).unwrap().sources[0].used);
    }

    const BASE: &str = include_str!("../examples/clock/widget.json");
    const SYSTEM: &str = include_str!("../examples/system/widget.json");

    #[test]
    fn loads_system_example() {
        let w = load(SYSTEM).unwrap();
        assert_eq!(w.sources.len(), 1);
        assert_eq!(w.sources[0].provider, Provider::System);
        assert!(w.sources[0].used);
        let count = |f: fn(&Node) -> bool| w.nodes.iter().filter(|n| f(n)).count();
        assert_eq!(count(|n| matches!(n, Node::Sparkline { .. })), 1);
        assert_eq!(count(|n| matches!(n, Node::Ring { .. })), 2);
        let ring = w.nodes.iter().find_map(|n| match n {
            Node::Ring { value, label } => Some((*value, label.len())),
            _ => None,
        });
        assert_eq!(ring, Some((Num::Var { src: 0, field: 1 }, 2)));
    }

    /// Valida `value` de `bar` y `ring`, y dónde puede ir una barra.
    #[test]
    fn colors_and_conditions() {
        let with_ui = |ui: &str| {
            let start = SYSTEM.find("\"ui\"").unwrap();
            format!("{}\"ui\": {ui}\n}}", &SYSTEM[..start])
        };
        let paint = |ui: &str| load(&with_ui(ui)).map(|w| w.paints[0].clone());
        // Sin `color`, el de siempre; con un nombre, ese.
        assert_eq!(
            paint(r#"{"type":"bar","value":5}"#).unwrap(),
            Paint::default()
        );
        assert_eq!(
            paint(r#"{"type":"text","value":"x","color":"muted"}"#)
                .unwrap()
                .base,
            Ink::Muted
        );
        // Una barra mira su propio valor si no dice `from`.
        let bar = paint(
            r#"{"type":"bar","value":"{{sys.cpu}}","color":{"when":[{"above":90,"color":"bad"},{"above":70,"color":"warn"}]}}"#,
        )
        .unwrap();
        assert!(matches!(bar.from, Some(Num::Var { .. })));
        assert_eq!(bar.eval(95.0), Ink::Bad);
        assert_eq!(bar.eval(90.0), Ink::Warn); // «pasa de 90»: 90 no cuenta
        assert_eq!(bar.eval(75.0), Ink::Warn);
        assert_eq!(bar.eval(34.0), Ink::Default);
        assert_eq!(bar.eval(f32::NAN), Ink::Default); // sin dato
        // Un texto mira cualquier campo, aunque no sea un porcentaje.
        let text = paint(
            r#"{"type":"text","value":"{{sys.mem_mb}} MB","color":{"from":"{{sys.mem_mb}}","default":"good","when":[{"below":1024,"color":"bad"}]}}"#,
        )
        .unwrap();
        assert_eq!(text.eval(512.0), Ink::Bad);
        assert_eq!(text.eval(4096.0), Ink::Good);
        let bad = [
            (r#"{"type":"bar","value":5,"color":"red"}"#, "desconocido"),
            (
                r##"{"type":"bar","value":5,"color":"#FF0000"}"##,
                "desconocido",
            ),
            (r#"{"type":"bar","value":5,"color":3}"#, "accent"),
            (
                r#"{"type":"column","color":"bad","children":[]}"#,
                "solo vale",
            ),
            (
                r#"{"type":"text","value":"x","color":{"when":[{"above":1,"color":"bad"}]}}"#,
                "from",
            ),
            (r#"{"type":"bar","value":5,"color":{"when":[]}}"#, "1 a 8"),
            (r#"{"type":"bar","value":5,"color":{}}"#, "1 a 8"),
            (
                r#"{"type":"bar","value":5,"color":{"when":[{"color":"bad"}]}}"#,
                "above",
            ),
            (
                r#"{"type":"bar","value":5,"color":{"when":[{"above":1,"below":2,"color":"bad"}]}}"#,
                "above",
            ),
            (
                r#"{"type":"bar","value":5,"color":{"when":[{"above":"9","color":"bad"}]}}"#,
                "umbral",
            ),
            (
                r#"{"type":"bar","value":5,"color":{"when":[{"above":9}]}}"#,
                "color",
            ),
            (
                r#"{"type":"bar","value":5,"color":{"when":[{"above":9,"color":"pink"}]}}"#,
                "desconocido",
            ),
            (
                r#"{"type":"bar","value":5,"color":{"from":"{{sys.cpu}}%","when":[{"above":9,"color":"bad"}]}}"#,
                "from",
            ),
            (
                r#"{"type":"bar","value":5,"color":{"from":"{{sys.gpu}}","when":[{"above":9,"color":"bad"}]}}"#,
                "campo",
            ),
        ];
        for (ui, msg) in bad {
            let e = load(&with_ui(ui)).unwrap_err();
            assert!(e.contains(msg), "{ui}: {e}");
        }
        let nine = format!(
            r#"{{"type":"bar","value":5,"color":{{"when":[{}]}}}}"#,
            [r#"{"above":1,"color":"bad"}"#; MAX_RULES + 1].join(",")
        );
        assert!(load(&with_ui(&nine)).unwrap_err().contains("1 a 8"));
    }

    #[test]
    fn sparklines() {
        let with_ui = |ui: &str| {
            let start = SYSTEM.find("\"ui\"").unwrap();
            format!("{}\"ui\": {ui}\n}}", &SYSTEM[..start])
        };
        let w = load(&with_ui(
            r#"{"type":"column","children":[{"type":"sparkline","value":"{{sys.cpu}}"},
                {"type":"sparkline","value":"{{sys.net_down}}","points":60,"h":48,"color":"good"}]}"#,
        ))
        .unwrap();
        assert!(matches!(
            w.nodes[1],
            Node::Sparkline {
                points: DEFAULT_POINTS,
                percent: true,
                ..
            }
        ));
        assert!(matches!(
            w.nodes[2],
            Node::Sparkline {
                points: 60,
                h: 48.0,
                percent: false,
                ..
            }
        ));
        assert_eq!(w.paints[2].base, Ink::Good);
        let bad = [
            (r#"{"type":"sparkline"}"#, "value"),
            (r#"{"type":"sparkline","value":50}"#, "value"),
            (r#"{"type":"sparkline","value":"CPU {{sys.cpu}}"}"#, "value"),
            (
                r#"{"type":"sparkline","value":"{{sys.cpu}}","points":5}"#,
                "points",
            ),
            (
                r#"{"type":"sparkline","value":"{{sys.cpu}}","points":121}"#,
                "points",
            ),
            (
                r#"{"type":"sparkline","value":"{{sys.cpu}}","h":8}"#,
                "\"h\"",
            ),
            (
                r#"{"type":"row","children":[{"type":"sparkline","value":"{{sys.cpu}}"}]}"#,
                "sparkline",
            ),
        ];
        for (ui, msg) in bad {
            let e = load(&with_ui(ui)).unwrap_err();
            assert!(e.contains(msg), "{ui}: {e}");
        }
        // Solo de `system`: la hora no es una serie.
        let clock = include_str!("../examples/clock/widget.json");
        let start = clock.find("\"ui\"").unwrap();
        let e = load(&format!(
            "{}\"ui\": {}\n}}",
            &clock[..start],
            r#"{"type":"sparkline","value":"{{now.ss}}"}"#
        ))
        .unwrap_err();
        assert!(e.contains("system"), "{e}");
    }

    #[test]
    fn calendar_and_grid() {
        let w = load(include_str!("../examples/calendar/widget.json")).unwrap();
        assert!(
            w.nodes
                .iter()
                .any(|n| matches!(n, Node::Calendar { src: 0 }))
        );
        assert_eq!(w.sources[0].fields & time::DATE_FIELDS, time::DATE_FIELDS);
        let with_ui = |ui: &str| {
            let start = SYSTEM.find("\"ui\"").unwrap();
            format!("{}\"ui\": {ui}\n}}", &SYSTEM[..start])
        };
        let w = load(&with_ui(
            r#"{"type":"column","children":[{"type":"grid","columns":2,"children":[
                {"type":"text","value":"{{sys.cpu}}"},{"type":"ring","value":"{{sys.mem}}"},
                {"type":"row","children":[{"type":"text","value":"a"}]}]}]}"#,
        ))
        .unwrap();
        assert!(
            matches!(&w.nodes[1], Node::Grid { columns: 2, start: false, kids } if kids.len() == 3)
        );
        let bad = [
            (r#"{"type":"grid","children":[]}"#, "columns"),
            (r#"{"type":"grid","columns":13,"children":[]}"#, "columns"),
            (r#"{"type":"grid","columns":2}"#, "children"),
            (
                r#"{"type":"grid","columns":2,"children":[{"type":"bar","value":"{{sys.cpu}}"}]}"#,
                "bar",
            ),
            (
                r#"{"type":"row","children":[{"type":"grid","columns":2,"children":[]}]}"#,
                "grid",
            ),
            (r#"{"type":"calendar"}"#, "source"),
            (r#"{"type":"calendar","source":"sys"}"#, "time"),
            (r#"{"type":"calendar","source":"otra"}"#, "no declarada"),
            (
                r#"{"type":"grid","columns":1,"children":[{"type":"calendar","source":"sys"}]}"#,
                "calendar",
            ),
            (
                r#"{"type":"grid","columns":1,"color":"good","children":[]}"#,
                "color",
            ),
        ];
        for (ui, msg) in bad {
            let e = load(&with_ui(ui)).unwrap_err();
            assert!(e.contains(msg), "{ui}: {e}");
        }
    }

    #[test]
    fn images() {
        let with_ui = |ui: &str| {
            let start = SYSTEM.find("\"ui\"").unwrap();
            format!("{}\"ui\": {ui}\n}}", &SYSTEM[..start])
        };
        // Rutas: dentro de assets/, nombres de la lista blanca, .png.
        for ok in [
            "assets/sol.png",
            "assets/clima/lluvia-2.PNG",
            "assets/a_b.c.png",
        ] {
            assert!(valid_asset(ok), "{ok}");
        }
        for bad in [
            "sol.png",
            "assets/",
            "assets/../widget.json",
            "assets/../../x.png",
            "assets//sol.png",
            "assets/.oculto.png",
            "assets/sol.jpg",
            "assets/C:/x.png",
            "assets/a\\b.png",
            "assets/con.png",
            "assets/sol png.png",
            "assets/a/b/c/d/e.png",
        ] {
            assert!(!valid_asset(bad), "{bad}");
        }
        let w = load(&with_ui(
            r#"{"type":"row","children":[{"type":"image","src":"assets/{{sys.cpu}}.png","w":48,"h":32,"color":"accent"}]}"#,
        ))
        .unwrap();
        assert!(
            matches!(&w.nodes[1], Node::Image { src, w: 48.0, h: 32.0, crop: None } if src.len() == 3)
        );
        assert_eq!(w.paints[1].base, Ink::Accent);
        let w = load(&with_ui(
            r#"{"type":"image","src":"assets/a.png","w":48,"h":48,"crop":{"shape":"circle","x":0,"zoom":2}}"#,
        ))
        .unwrap();
        let Node::Image { crop: Some(c), .. } = &w.nodes[0] else {
            panic!()
        };
        assert_eq!((c.shape, c.x, c.y, c.zoom), (Shape::Circle, 0.0, 0.5, 2.0));
        let bad = [
            (
                r#"{"type":"image","src":"assets/a.png","w":8,"h":8,"crop":{}}"#,
                "shape",
            ),
            (
                r#"{"type":"image","src":"assets/a.png","w":8,"h":8,"crop":{"shape":"nube"}}"#,
                "nube",
            ),
            (
                r#"{"type":"image","src":"assets/a.png","w":8,"h":8,"crop":{"shape":"circle","zoom":9}}"#,
                "zoom",
            ),
            (r#"{"type":"image","w":8,"h":8}"#, "src"),
            (r#"{"type":"image","src":"sol.png","w":8,"h":8}"#, "assets/"),
            (
                r#"{"type":"image","src":"{{sys.cpu}}.png","w":8,"h":8}"#,
                "assets/",
            ),
            (
                r#"{"type":"image","src":"assets/../x.png","w":8,"h":8}"#,
                "png",
            ),
            (r#"{"type":"image","src":"assets/x.png","h":8}"#, "\"w\""),
            (
                r#"{"type":"image","src":"assets/x.png","w":4,"h":8}"#,
                "\"w\"",
            ),
            (
                r#"{"type":"image","src":"assets/x.png","w":8,"h":300}"#,
                "\"h\"",
            ),
        ];
        for (ui, msg) in bad {
            let e = load(&with_ui(ui)).unwrap_err();
            assert!(e.contains(msg), "{ui}: {e}");
        }
        // Al cargar desde una carpeta, una imagen fija que falta se avisa.
        let fixed = load(&with_ui(
            r#"{"type":"image","src":"assets/x.png","w":8,"h":8}"#,
        ))
        .unwrap();
        let dir = std::env::temp_dir().join(format!("harusaka-imgs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(
            fixed
                .check_images(&dir)
                .unwrap_err()
                .contains("assets/x.png")
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn buttons() {
        let src = |data: &str, b: &str| {
            format!(
                r#"{{"format":1,"id":"dev.prueba.boton","name":"B","version":"1.0.0",
                "size":{{"w":200,"h":80}},"data":{{{data}}},"ui":{{"type":"row","children":[{b}]}}}}"#
            )
        };
        const M: &str = r#""m":{"provider":"media"}"#;
        let w = load(&src(
            M,
            r#"{"type":"button","icon":"assets/{{m.playing}}.png","do":"media.toggle","size":48,"color":"accent"},
               {"type":"button","icon":"assets/sig.png","do":"media.next"}"#,
        ))
        .unwrap();
        assert!(w.sources[0].used);
        assert!(matches!(
            &w.nodes[1],
            Node::Button { icon, act: Do::Toggle, src: 0, size: 48.0 } if icon.len() == 3
        ));
        assert_eq!(w.paints[1].base, Ink::Accent);
        assert!(matches!(
            &w.nodes[2],
            Node::Button { act: Do::Next, size, .. } if *size == DEFAULT_BUTTON
        ));
        for (data, b, needle) in [
            (M, r#"{"type":"button","do":"media.next"}"#, "\"icon\""),
            (M, r#"{"type":"button","icon":"assets/a.png"}"#, "\"do\""),
            (
                M,
                r#"{"type":"button","icon":"assets/../a.png","do":"media.next"}"#,
                "assets/",
            ),
            (
                M,
                r#"{"type":"button","icon":"assets/a.png","do":"cmd.exe"}"#,
                "cmd.exe",
            ),
            (
                M,
                r#"{"type":"button","icon":"assets/a.png","do":"media.next","size":10}"#,
                "\"size\"",
            ),
            (
                "",
                r#"{"type":"button","icon":"assets/a.png","do":"media.next"}"#,
                "\"media\"",
            ),
        ] {
            let e = load(&src(data, b)).unwrap_err();
            assert!(e.contains(needle), "{b}: {e}");
        }
    }

    /// El ejemplo de música y sus iconos: los dos estados del botón de pausa
    /// existen (la ruta con un campo no se comprueba al cargar).
    #[test]
    fn loads_music_example() {
        let w = load(include_str!("../examples/music/widget.json")).unwrap();
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/music");
        w.check_images(&dir).unwrap();
        for state in ["0", "1"] {
            crate::image::check(&dir.join(format!("assets/estado-{state}.png"))).unwrap();
        }
        let acts: Vec<Do> = w
            .nodes
            .iter()
            .filter_map(|n| match n {
                Node::Button { act, .. } => Some(*act),
                _ => None,
            })
            .collect();
        assert_eq!(acts, [Do::Previous, Do::Toggle, Do::Next]);
    }

    #[test]
    fn bar_and_ring_limits() {
        let with_ui = |ui: &str| {
            let start = SYSTEM.find("\"ui\"").unwrap();
            format!("{}\"ui\": {ui}\n}}", &SYSTEM[..start])
        };
        let ok = [
            r#"{"type":"bar","value":0}"#,
            r#"{"type":"bar","value":100}"#,
            r#"{"type":"bar","value":"{{sys.disk_free}}"}"#,
            r#"{"type":"bar","value":" {{ sys.cpu }} "}"#,
            r#"{"type":"ring","value":42.5}"#,
            r#"{"type":"row","children":[{"type":"ring","value":"{{sys.mem}}","label":"{{sys.mem}}%"}]}"#,
        ];
        for ui in ok {
            assert!(load(&with_ui(ui)).is_ok(), "{ui}");
        }
        let bad = [
            (r#"{"type":"bar"}"#, "falta"),
            (r#"{"type":"bar","value":-1}"#, "0 a 100"),
            (r#"{"type":"bar","value":100.5}"#, "0 a 100"),
            (r#"{"type":"bar","value":"50"}"#, "0 a 100"),
            (r#"{"type":"bar","value":true}"#, "0 a 100"),
            (r#"{"type":"bar","value":"{{sys.cpu}} %"}"#, "0 a 100"),
            (r#"{"type":"bar","value":"{{sys.mem_mb}}"}"#, "porcentaje"),
            (r#"{"type":"bar","value":"{{sys.gpu}}"}"#, "campo"),
            (r#"{"type":"ring","value":5,"label":7}"#, "label"),
            (r#"{"type":"ring","value":5,"label":"{{sys.x}}"}"#, "campo"),
            (
                r#"{"type":"row","children":[{"type":"bar","value":5}]}"#,
                "row",
            ),
            (
                r#"{"type":"row","children":[{"type":"column","children":[{"type":"bar","value":5}]}]}"#,
                "row",
            ),
        ];
        for (ui, why) in bad {
            let err = load(&with_ui(ui)).unwrap_err();
            assert!(err.contains(why), "{ui}: {err}");
        }
        // Un campo de `time` no es un porcentaje.
        let clock = BASE.replace(
            r#"{ "type": "text", "value": "{{now.ss}}", "style": "caption" }"#,
            r#"{ "type": "ring", "value": "{{now.ss}}" }"#,
        );
        assert!(load(&clock).unwrap_err().contains("porcentaje"));
        // El intervalo mínimo de `system` es 1 s.
        assert!(load(&SYSTEM.replace("\"2s\"", "\"0s\"")).is_err());
    }

    // Antes en json.rs: ahora comprueban el lector a través de `load`.

    #[test]
    fn json_escapes_and_utf8() {
        let src = format!(
            "\u{feff}{}",
            BASE.replace("\"Reloj\"", r#""Rel\u00f3j \ud83d\ude00""#)
        );
        assert_eq!(load(&src).unwrap().name, "Relój 😀");
    }

    #[test]
    fn json_numbers() {
        for (w, want) in [("2.6e2", 260.0), ("260.5", 260.5), ("1E3", 1000.0)] {
            let src = BASE.replace("\"w\": 260", &format!("\"w\": {w}"));
            assert_eq!(load(&src).unwrap().w, want, "{w}");
        }
        for w in ["1e999", "-260", "\"260\"", "01"] {
            let src = BASE.replace("\"w\": 260", &format!("\"w\": {w}"));
            assert!(load(&src).is_err(), "{w}");
        }
    }

    #[test]
    fn json_malformed() {
        for bad in [
            String::new(),
            "{".into(),
            BASE.replace("\"name\": \"Clock\",", "\"name\": \"Clock\",,"),
            BASE.replace("\"1s\" }", "\"1s\", }"),
            BASE.replace("\"Clock\"", "\"Cl\\xock\""),
            BASE.replace("\"Clock\"", "\"Cl\nock\""),
            BASE.replace("\"Clock\"", r#""\ud800""#),
            format!("{BASE} 2"),
        ] {
            assert!(load(&bad).is_err(), "{bad:?}");
        }
        let deep = "[".repeat(200) + &"]".repeat(200);
        assert!(load(&deep).is_err());
    }

    #[test]
    fn engine_limits() {
        // Manifiesto demasiado grande, aunque sea JSON válido.
        let big = BASE.replacen(
            '{',
            &format!("{{\"pad\": \"{}\",", "x".repeat(300 * 1024)),
            1,
        );
        assert!(load(&big).unwrap_err().contains("256 KB"));

        // Anidamiento de la UI.
        let nest = |n: usize| {
            let mut ui = r#"{"type":"text","value":"x","style":"caption"}"#.to_string();
            for _ in 1..n {
                ui = format!(r#"{{"type":"column","children":[{ui}]}}"#);
            }
            let start = BASE.find("\"ui\"").unwrap();
            format!("{}\"ui\": {ui}\n}}", &BASE[..start])
        };
        assert!(load(&nest(MAX_UI_DEPTH)).is_ok());
        assert!(
            load(&nest(MAX_UI_DEPTH + 1))
                .unwrap_err()
                .contains("anidamiento")
        );

        // Número de nodos.
        let kids = vec![r#"{"type":"text","value":"x","style":"caption"}"#; MAX_NODES];
        let start = BASE.find("\"ui\"").unwrap();
        let wide = format!(
            "{}\"ui\": {{\"type\":\"column\",\"children\":[{}]}}\n}}",
            &BASE[..start],
            kids.join(",")
        );
        assert!(load(&wide).unwrap_err().contains("nodos"));
    }

    const SEARCH: &str = include_str!("../examples/search/widget.json");

    #[test]
    fn loads_search_example() {
        let w = load(SEARCH).unwrap();
        let action = w.action.unwrap();
        assert_eq!(action.hotkey, parse_hotkey("Alt+Space").unwrap());
        assert_eq!(
            action.web.as_deref(),
            Some("https://www.google.com/search?q={query}")
        );
        assert!(w.sources[0].used);
        assert!(matches!(&w.nodes[1], Node::Input { placeholder } if !placeholder.is_empty()));
        assert!(matches!(w.nodes[2], Node::List { max: 7 }));
    }

    #[test]
    fn ids_and_hotkey_text() {
        for ok in ["dev.harusaka.clock", "com.a-b.c_d", "a.b"] {
            assert!(valid_id(ok), "{ok}");
        }
        for bad in [
            "clock", "Dev.x", "a..b", ".a.b", "a.b.", "a/b.c", "con.x", "com1.y", "a.b c",
        ] {
            assert!(!valid_id(bad), "{bad}");
        }
        assert!(!valid_id(&format!("a.{}", "b".repeat(MAX_ID))));
        // Ida y vuelta: el texto vuelve a leerse como el mismo atajo.
        for s in ["Alt+Shift+Space", "Ctrl+Win+K", "Ctrl+F5", "Alt+7"] {
            let hk = parse_hotkey(s).unwrap();
            assert_eq!(hotkey_text(hk), s);
        }
    }

    #[test]
    fn hotkeys() {
        let hk = parse_hotkey("alt + shift + space").unwrap();
        assert!(hk.alt && hk.shift && !hk.ctrl && !hk.win && hk.vk == 0x20);
        assert_eq!(parse_hotkey("Ctrl+K").unwrap().vk, u16::from(b'K'));
        assert_eq!(parse_hotkey("Win+7").unwrap().vk, u16::from(b'7'));
        assert_eq!(parse_hotkey("Ctrl+F12").unwrap().vk, 0x7B);
        for bad in [
            "Space",
            "Shift+Space",
            "Alt+Alt+Space",
            "Alt+",
            "Alt+Enter",
            "Hyper+Space",
            "Ctrl+F0",
            "Ctrl+F25",
            "Ctrl+F01",
            "",
        ] {
            assert!(parse_hotkey(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn action_rules() {
        let bad = [
            // Componentes y proveedor de acción en un widget de escritorio.
            (
                BASE.replace(r#""type": "row""#, r#""type": "input""#),
                "acción",
            ),
            (
                BASE.replace(r#""provider": "time""#, r#""provider": "apps""#),
                "acción",
            ),
            // Proveedores con temporizador en un widget de acción.
            (
                SEARCH.replace(r#""provider": "apps""#, r#""provider": "time""#),
                "aún no",
            ),
            // Forma de la UI.
            (
                SEARCH.replace(r#""type": "input""#, r#""type": "list", "items": "apps""#),
                "column",
            ),
            // Atajo y URL web.
            (SEARCH.replace("Alt+Space", "Space"), "hotkey"),
            (SEARCH.replace("https://www", "http://www"), "web"),
            (SEARCH.replace("?q={query}", "?q="), "web"),
            (SEARCH.replace("?q={query}", "?q={query}&r={query}"), "web"),
            // `list`: fuente y máximo.
            (
                SEARCH.replace(r#""items": "apps""#, r#""items": "x""#),
                "no declarada",
            ),
            (SEARCH.replace(r#""max": 7"#, r#""max": 0"#), "max"),
            (SEARCH.replace(r#""max": 7"#, r#""max": 21"#), "max"),
        ];
        for (src, why) in bad {
            let err = load(&src).unwrap_err();
            assert!(err.contains(why), "{why}: {err}");
        }
        // Sin "web" ni "list" también vale.
        // Sin depender de los finales de línea de la copia (CRLF con autocrlf).
        let minimal = SEARCH
            .replace("\r\n", "\n")
            .replace(
                r#",
    "web": "https://www.google.com/search?q={query}""#,
                "",
            )
            .replace(
                r#",
      { "type": "list", "items": "apps", "max": 7 }"#,
                "",
            );
        let w = load(&minimal).unwrap();
        assert_eq!(w.action.unwrap().web, None);
        assert!(!w.sources[0].used);
        // `title` y `body` ya son estilos válidos.
        for s in ["title", "body"] {
            assert!(load(&BASE.replace("\"caption\"", &format!("\"{s}\""))).is_ok());
        }
    }

    const NOTES: &str = include_str!("../examples/notes/widget.json");

    #[test]
    fn notes() {
        let w = load(NOTES).unwrap();
        assert!(w.has_note() && w.on_desktop());
        assert_eq!(
            w.action.as_ref().unwrap().hotkey,
            parse_hotkey("Alt+N").unwrap()
        );
        assert!(!load(SEARCH).unwrap().on_desktop());
        assert!(load(BASE).unwrap().on_desktop());
        let ui = |ui: &str, extra: &str| {
            load(&format!(
                r#"{{"format":1,"id":"dev.prueba.nota","name":"N","version":"1.0.0",
                "size":{{"w":200,"h":200}},{extra}"ui":{ui}}}"#
            ))
        };
        let note = r#"{"type":"note","h":100}"#;
        // El atajo es opcional, y puede llevar datos como cualquier otro.
        let w = ui(note, r#""data":{"t":{"provider":"time"}},"#).unwrap();
        assert!(w.on_desktop() && w.action.is_none());
        let hk = r#""data":{"t":{"provider":"time"}},"action":{"hotkey":"Alt+N"},"#;
        assert!(ui(note, hk).is_ok());
        for (src, extra, why) in [
            (r#"{"type":"note"}"#.to_owned(), "", "\"h\""),
            (r#"{"type":"note","h":10}"#.to_owned(), "", "\"h\""),
            (
                r#"{"type":"note","h":99,"color":"bad"}"#.to_owned(),
                "",
                "color",
            ),
            (
                r#"{"type":"note","h":99,"placeholder":3}"#.to_owned(),
                "",
                "placeholder",
            ),
            (
                format!(r#"{{"type":"row","children":[{note}]}}"#),
                "",
                "row",
            ),
            (
                format!(r#"{{"type":"column","children":[{note},{note}]}}"#),
                "",
                "solo puede",
            ),
            (
                note.to_owned(),
                r#""action":{"hotkey":"Alt+N","web":"https://a.com/?q={query}"},"#,
                "action.web",
            ),
        ] {
            let err = ui(&src, extra).unwrap_err();
            assert!(err.contains(why), "{why}: {err}");
        }
    }

    const WORLD_CLOCK: &str = include_str!("../examples/world-clock/widget.json");

    #[test]
    fn loads_world_clock_example() {
        let w = load(WORLD_CLOCK).unwrap();
        assert_eq!(w.sources[0].zone, Some(0));
        // Cuatro ciudades, cada una con su ajuste y ya elegida.
        let zones: Vec<_> = w.sources.iter().map(|s| s.zone).collect();
        assert_eq!(zones, [Some(0), Some(1), Some(2), Some(3)]);
        assert!(w.settings.iter().all(|s| s.default_val().zone().is_some()));
        assert!(w.nodes.iter().any(|n| matches!(n, Node::Divider)));
        assert!(w.nodes.iter().any(|n| matches!(
            n,
            Node::Grid {
                columns: 3,
                start: true,
                ..
            }
        )));
        let e = load(&WORLD_CLOCK.replace("\"start\"", "\"end\"")).unwrap_err();
        assert!(e.contains("align"), "{e}");
        // `zone` solo con `time` y con el nombre de un ajuste de tipo `zone`.
        let bad = [
            WORLD_CLOCK.replace("\"zone\": \"zone\"", "\"zone\": \"otra\""),
            WORLD_CLOCK.replace("\"zone\": \"zone\"", "\"zone\": 3"),
            WORLD_CLOCK.replace("\"provider\": \"time\"", "\"provider\": \"system\""),
        ];
        for src in bad {
            let e = load(&src).unwrap_err();
            assert!(e.contains("zone"), "{e}");
        }
    }

    const WEATHER: &str = include_str!("../examples/weather/widget.json");

    #[test]
    fn loads_weather_example() {
        let w = load(WEATHER).unwrap();
        assert_eq!(w.network, ["api.open-meteo.com"]);
        let s = &w.sources[0];
        assert_eq!(
            (s.provider, s.every_ms, s.used),
            (Provider::HttpJson, 900_000, true)
        );
        let http = s.http.as_ref().unwrap();
        assert_eq!(http.host, "api.open-meteo.com");
        let sky = http.fields.iter().find(|f| f.name == "sky").unwrap();
        assert_eq!(sky.path, ["current", "weather_code"]);
        assert!(sky.map.iter().any(|(k, v)| k == "3" && v == "Nublado"));
        // `humidity` es un porcentaje: alimenta el anillo.
        let hum = http
            .fields
            .iter()
            .position(|f| f.name == "humidity")
            .unwrap();
        assert!(s.is_percent(hum));
        assert!(w.nodes.iter().any(
            |n| matches!(n, Node::Ring { value: Num::Var { field, .. }, .. } if *field == hum)
        ));
    }

    #[test]
    fn settings_per_copy() {
        let w = load(WEATHER).unwrap();
        assert_eq!(w.settings.len(), 2);
        // Por defecto: Madrid, métrico.
        let def = settings::values(&w.settings, &serde_json::Map::new());
        let url = w.http_for(0, &def).unwrap().url;
        assert!(url.contains("latitude=40.4168&longitude=-3.7038"), "{url}");
        assert!(
            url.contains("temperature_unit=celsius&wind_speed_unit=kmh"),
            "{url}"
        );
        // Otra copia: Lima, imperial. Otra URL, mismo dominio.
        let saved: serde_json::Map<String, Value> = serde_json::from_str(
            r#"{"city": {"name": "Lima", "lat": -12.0464, "lon": -77.0428}, "units": "imperial"}"#,
        )
        .unwrap();
        let lima = w
            .http_for(0, &settings::values(&w.settings, &saved))
            .unwrap();
        assert!(lima.url.contains("latitude=-12.0464&longitude=-77.0428"));
        assert!(
            lima.url
                .contains("temperature_unit=fahrenheit&wind_speed_unit=mph")
        );
        assert_eq!(lima.host, "api.open-meteo.com");
        assert!(lima.tpl.is_empty());
        // El nombre de la ciudad sale en el primer texto.
        let Node::Text { tpl, .. } = &w.nodes[1] else {
            panic!()
        };
        assert!(matches!(tpl[..], [Seg::Set { .. }]));

        let bad = [
            // Un ajuste no puede ir en el dominio.
            (
                WEATHER.replace(
                    "https://api.open-meteo.com/v1",
                    "https://{{settings.units.temp}}.open-meteo.com/v1",
                ),
                "después del dominio",
            ),
            (
                WEATHER.replace(
                    "api.open-meteo.com/v1",
                    "api.open-meteo.com{{settings.units.temp}}/v1",
                ),
                "después del dominio",
            ),
            // En la URL solo caben ajustes, no campos de fuentes.
            (
                WEATHER.replace("{{settings.city.lat}}", "{{wx.temp}}"),
                "no declarada",
            ),
            // Ajustes y campos que no existen.
            (
                WEATHER.replace("{{settings.city.name}}", "{{settings.town.name}}"),
                "no declarado",
            ),
            (
                WEATHER.replace("{{settings.city.name}}", "{{settings.city.zip}}"),
                "campo",
            ),
            (
                WEATHER.replace("{{settings.city.name}}", "{{settings.city}}"),
                "settings.ajuste.campo",
            ),
            // «settings» está reservado.
            (WEATHER.replace("\"wx\": {", "\"settings\": {"), "reservado"),
        ];
        for (src, why) in bad {
            let err = load(&src).unwrap_err();
            assert!(err.contains(why), "{why}: {err}");
        }
    }

    #[test]
    fn network_permissions() {
        let net = |list: &[&str]| list.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        let allowed = net(&["api.ejemplo.com", "*.datos.org"]);
        for (host, ok) in [
            ("api.ejemplo.com", true),
            ("ejemplo.com", false),
            ("x.api.ejemplo.com", false),
            ("a.datos.org", true),
            ("a.b.datos.org", true),
            ("datos.org", false),
            ("maldatos.org", false),
            ("xdatos.org", false),
        ] {
            assert_eq!(host_allowed(host, &allowed), ok, "{host}");
        }
        for (url, host) in [
            ("https://API.Ejemplo.com/v1?a=1", Some("api.ejemplo.com")),
            ("https://api.ejemplo.com", Some("api.ejemplo.com")),
            ("https://api.ejemplo.com?q=1", Some("api.ejemplo.com")),
            ("http://api.ejemplo.com/", None),
            ("https://api.ejemplo.com:8443/", None),
            ("https://usuario@api.ejemplo.com/", None),
            ("https://api.ejemplo.com/a b", None),
            ("https://api.ejemplo.com/#x", None),
            ("https://[::1]/", None),
            ("https:///x", None),
            ("https://-mal.com/", None),
        ] {
            assert_eq!(url_host(url).as_deref(), host, "{url}");
        }
        assert!(url_host(&format!("https://a.com/{}", "x".repeat(MAX_HTTP_URL))).is_none());

        let bad = [
            // Dominio fuera de la lista, o sin lista.
            (
                WEATHER.replace("[\"api.open-meteo.com\"]", "[\"otro.com\"]"),
                "permissions.network",
            ),
            (
                WEATHER.replace("\"network\": [\"api.open-meteo.com\"]", ""),
                "permissions.network",
            ),
            // Comodines demasiado amplios y dominios mal escritos.
            (
                WEATHER.replace("[\"api.open-meteo.com\"]", "[\"*\"]"),
                "dominio",
            ),
            (
                WEATHER.replace("[\"api.open-meteo.com\"]", "[\"*.com\"]"),
                "dominio",
            ),
            (
                WEATHER.replace("[\"api.open-meteo.com\"]", "[\"api.open-meteo.com:443\"]"),
                "dominio",
            ),
            (
                WEATHER.replace("[\"api.open-meteo.com\"]", "\"api.open-meteo.com\""),
                "lista",
            ),
            // URL, intervalo y campos.
            (
                WEATHER.replace("https://api.open-meteo", "http://api.open-meteo"),
                "https://",
            ),
            (WEATHER.replace("\"15m\"", "\"1m\""), "5 min"),
            (
                WEATHER.replace(
                    "\"path\": \"current.temperature_2m\"",
                    "\"path\": \"current..t\"",
                ),
                "ruta",
            ),
            (
                WEATHER.replace(
                    "\"current.temperature_2m\", \"decimals\": 0",
                    "\"current.temperature_2m\", \"decimals\": 9",
                ),
                "decimals",
            ),
            (WEATHER.replace("{{wx.temp}}", "{{wx.nope}}"), "campo"),
            (
                WEATHER.replace(
                    "\"value\": \"{{wx.humidity}}\"",
                    "\"value\": \"{{wx.temp}}\"",
                ),
                "porcentaje",
            ),
        ];
        for (src, why) in bad {
            let src = src.replace("\r\n", "\n");
            let err = load(&src).unwrap_err();
            assert!(err.contains(why), "{why}: {err}");
        }
        // Un comodín que cubre el dominio también vale.
        let wild = WEATHER.replace("[\"api.open-meteo.com\"]", "[\"*.open-meteo.com\"]");
        assert!(load(&wild).is_ok());
        // Como mucho MAX_HTTP_SOURCES fuentes de red.
        let mut v: Value = serde_json::from_str(WEATHER).unwrap();
        let src = v["data"]["wx"].clone();
        for i in 0..MAX_HTTP_SOURCES {
            v["data"][format!("wx{i}")] = src.clone();
        }
        assert!(load(&v.to_string()).unwrap_err().contains("fuentes"));
    }

    #[test]
    fn assets_weight() {
        let dir = std::env::temp_dir().join(format!("harusaka-assets-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(check_assets(&dir).is_ok(), "sin assets/ es válido");
        std::fs::create_dir_all(dir.join("img")).unwrap();
        std::fs::write(dir.join("img/a.bin"), vec![0u8; 1024 * 1024]).unwrap();
        assert!(check_assets(&dir).is_ok());
        std::fs::write(dir.join("b.bin"), vec![0u8; 1024 * 1024 + 1]).unwrap();
        let err = check_assets(&dir).unwrap_err();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(err.contains("2 MB"), "{err}");
    }

    /// Los widgets de serie están en inglés con todo traducido al español:
    /// cada texto traducido existe y cabe, y en los dos idiomas se cargan.
    #[test]
    fn examples_in_both_languages() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
        let mut seen = 0;
        for d in std::fs::read_dir(dir).unwrap().map(|d| d.unwrap().path()) {
            let Ok(src) = std::fs::read_to_string(d.join("widget.json")) else {
                continue;
            };
            let (base, langs) = catalog_texts(&src).unwrap();
            assert_ne!(langs["es"]["name"], base.name, "{d:?}");
            assert_ne!(langs["es"]["description"], base.description.unwrap());
            // Sin claves de más (una errata) ni letras del español fuera.
            let mut root: Value = serde_json::from_str(&src).unwrap();
            let all = root["translations"].take();
            let rest = root.to_string();
            for (en, es) in all["es"].as_object().unwrap() {
                assert!(rest.contains(&Value::from(en.as_str()).to_string()), "{en}");
                assert!(!es.as_str().unwrap().is_empty());
            }
            assert!(!rest.contains(['á', 'é', 'í', 'ó', 'ú', 'ñ']), "{d:?}");
            seen += 1;
        }
        assert_eq!(seen, 8);
    }

    #[test]
    fn translations() {
        use crate::lang::{Lang, set};
        let src = r#"{"format":1,"id":"a.b.c","name":"Rain","version":"1.0.0",
            "size":{"w":300,"h":100},"permissions":{"network":["rain!"]},
            "ui":{"type":"text","value":"Rain"},
            "translations":{"es":{"Rain":"Lluvia","rain!":"lluvia"},"fr":{}}}"#;
        // Solo lo que se enseña: ni permisos ni identificadores.
        let err = load(src).unwrap_err();
        assert!(err.contains("«rain!»"), "{err}");
        set(Lang::En);
        let err = load(src).unwrap_err();
        assert!(err.contains("“rain!”"), "{err}");
        let src = src.replace("[\"rain!\"]", "[\"rain.org\"]");
        assert_eq!(load(&src).unwrap().name, "Rain");
        set(Lang::Es);
        assert_eq!(load(&src).unwrap().name, "Lluvia");
        // Una traducción que no cabe se descubre aunque no sea el idioma en uso.
        let long = src.replace("\"Lluvia\"", &format!("\"{}\"", "x".repeat(65)));
        set(Lang::En);
        assert!(load(&long).is_ok());
        assert!(catalog_texts(&long).is_err());
        for bad in ["[]", "{\"ES\":{}}", "{\"es\":[]}", "{\"es\":{\"Rain\":1}}"] {
            let s = src.replace(r#"{"es":{"Rain":"Lluvia","rain!":"lluvia"},"fr":{}}"#, bad);
            assert!(load(&s).is_err(), "{bad}");
        }
    }
}
