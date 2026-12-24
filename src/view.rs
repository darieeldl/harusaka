//! Ventana de un widget: superficie, tema, layout y dibujo.
//!
//! Ventana emergente con capas (alfa por píxel). Direct2D dibuja en modo
//! software sobre una DIB de 32 bits que se entrega con
//! `UpdateLayeredWindowIndirect`. Solo se repinta, y solo se envía al
//! compositor, el rectángulo que cubre los nodos que cambiaron.
//!
//! Lo que no depende del tamaño de la ventana (fábricas, formatos de texto,
//! pinceles y el propio render target, que se enlaza a la DIB de cada ventana
//! antes de dibujar) vive una sola vez en [`Gfx`] y lo comparten todos los
//! widgets. Cada [`View`] solo guarda su DIB, su panel y su layout.
//!
//! En el panel glass, Direct2D pinta el tinte oscuro, el borde y el contenido;
//! después, debajo, se compone en la DIB el recorte del fondo de escritorio
//! desenfocado que queda bajo la ventana (si lo hay).
//!
//! El ajuste `fondo` de cada copia (ver `desk`) rebaja el tinte, el borde y
//! el fondo desenfocado a la vez; el contenido siempre se pinta entero. El
//! ajuste `tono` cambia todos los colores (ver [`Theme`]). Con `panel`, un
//! color liso ocupa el sitio del tinte y no hay fondo desenfocado.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use windows::Win32::Foundation::*;
use windows::Win32::Globalization::GetUserDefaultLocaleName;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;
use windows_numerics::Vector2;

use crate::backdrop::{self, Backdrop};
use crate::desk::{Face, Toward};
use crate::image::{Anim, Crop, Image};
use crate::widget::{Ink, Node, Pos, Style, Surface, Widget};

// --- Tema global (en DIP; se escalan con los ppp) ---------------------------

const RADIUS: f32 = 14.0;
const PADDING: f32 = 16.0;
const ROW_GAP: f32 = 6.0;
const COLUMN_GAP: f32 = 0.0;
/// Opacidad mínima del tinte: con el 62 % del panel oscuro, un alfa de 2/255,
/// invisible pero suficiente para que Windows lleve los clics a la ventana.
const MIN_HIT: f32 = 0.0125;

/// El ajuste `fondo` (0–100) como opacidad del panel (0–1).
fn panel_opacity(opacity: u8) -> f32 {
    f32::from(opacity.min(crate::desk::OPAQUE)) / f32::from(crate::desk::OPAQUE)
}
/// Barras: grosor y margen vertical (por encima y por debajo).
const BAR_H: f32 = 6.0;
const BAR_PAD: f32 = 6.0;
/// Aire por encima y por debajo de la línea de un `divider`.
const DIVIDER_PAD: f32 = 6.0;
/// Hueco entre el texto de una celda y la siguiente, si no cabe entero.
const CELL_GAP: f32 = 8.0;
/// Gráficas: grosor de la línea y opacidad del relleno de debajo.
const SPARK_STROKE: f32 = 1.5;
const SPARK_FILL: f32 = 0.22;
/// Calendario: alto de cada fila (la de los días de la semana y cada semana).
const CAL_ROW: f32 = 24.0;
/// Botones: lado del icono respecto al diámetro, y opacidad del icono cuando
/// no se puede pulsar.
const BUTTON_ICON: f32 = 0.5;
const BUTTON_OFF: f32 = 0.35;
/// Cuadrícula: espacio entre filas.
const GRID_GAP: f32 = 8.0;
/// Anillos: diámetro exterior y grosor del trazo.
const RING_D: f32 = 64.0;
const RING_STROKE: f32 = 6.0;
/// Nota: cuánto sobresale el resalte al pasar el ratón, y su radio.
const NOTE_PAD: f32 = 8.0;
/// Barra de lo que se recorre con la rueda: ancho, alto mínimo y sitio que se
/// le deja a la derecha.
const SCROLL_W: f32 = 3.0;
const SCROLL_MIN: f32 = 16.0;
const SCROLL_ROOM: f32 = 10.0;
const NOTE_RADIUS: f32 = 8.0;
/// Los colores de un tono del panel.
struct Theme {
    bg: D2D1_COLOR_F,
    edge: D2D1_COLOR_F,
    /// Fondo de barras y anillos.
    track: D2D1_COLOR_F,
    /// Texto de cada estilo, indexado por `Style as usize`.
    text: [D2D1_COLOR_F; 4],
    /// Colores con nombre de `color` (ver `widget::Ink`): `good`, `warn` y
    /// `bad`, legibles sobre `bg`. `accent` es el color de Harusaka, y
    /// `muted`, el del estilo `caption`.
    status: [D2D1_COLOR_F; 3],
}

const fn hex(rgb: u32, a: f32) -> D2D1_COLOR_F {
    rgba(
        ((rgb >> 16) & 0xFF) as f32 / 255.0,
        ((rgb >> 8) & 0xFF) as f32 / 255.0,
        (rgb & 0xFF) as f32 / 255.0,
        a,
    )
}

const DARK: Theme = Theme {
    bg: rgba(0.08, 0.09, 0.11, 0.62),
    edge: rgba(1.0, 1.0, 1.0, 0.10),
    track: rgba(1.0, 1.0, 1.0, 0.14),
    text: [
        rgba(1.0, 1.0, 1.0, 0.96),
        rgba(1.0, 1.0, 1.0, 0.96),
        rgba(1.0, 1.0, 1.0, 0.96),
        rgba(1.0, 1.0, 1.0, 0.62),
    ],
    status: [hex(0x4FC9A4, 1.0), hex(0xE9B44C, 1.0), hex(0xF2665E, 1.0)],
};

/// El panel tapa más que el oscuro: así el texto se lee también con un
/// fondo de escritorio oscuro detrás.
const LIGHT: Theme = Theme {
    bg: hex(0xF7F7FA, 0.76),
    edge: rgba(0.0, 0.0, 0.0, 0.10),
    track: rgba(0.0, 0.0, 0.0, 0.13),
    text: [
        hex(0x1B1D22, 0.96),
        hex(0x1B1D22, 0.96),
        hex(0x1B1D22, 0.96),
        hex(0x1B1D22, 0.70),
    ],
    status: [hex(0x14795A, 1.0), hex(0x8F5B00, 1.0), hex(0xBF3029, 1.0)],
};

/// Los colores de un aspecto del panel: los del tono o, con un color liso,
/// los del tono que toca ajustados para que se lean sobre él.
fn theme(face: Face) -> Theme {
    let mut t = if face.light { LIGHT } else { DARK };
    if let Some(bg) = shades(face) {
        t.bg = hex(bg[1], 1.0);
        t.text[Style::Caption as usize] = hex(muted_on(bg), 1.0);
        for c in &mut t.status {
            *c = hex(legible(to_rgb(*c), bg), 1.0);
        }
    }
    t
}

/// Los colores por los que pasa un degradado, de punta a punta.
fn along([a, b]: [u32; 2]) -> impl Iterator<Item = u32> {
    (0..=10).map(move |k| mix(a, b, k * 10))
}

/// Las puntas con las que se pinta un degradado de `a` a `b`: las suyas si el
/// mismo texto, claro u oscuro, se lee en todo él; si no, una se queda y la
/// otra se le acerca lo justo (la que menos tenga que cambiar).
pub fn fade_ends(a: u32, b: u32) -> [u32; 2] {
    let same_ink = |ends: [u32; 2]| {
        let first = dark_text_on(ends[0]);
        along(ends).all(|c| dark_text_on(c) == first)
    };
    // Cuánto hay que acercar `c` a `fixed`, de 0 a 100.
    let pull = |fixed, c| {
        (0..100)
            .step_by(2)
            .find(|&p| same_ink([fixed, mix(c, fixed, p)]))
            .unwrap_or(100)
    };
    let (pull_a, pull_b) = (pull(b, a), pull(a, b));
    // A igual cambio se queda la más oscura: invertir los colores no los
    // cambia.
    if pull_b < pull_a || pull_b == pull_a && luminance(a) <= luminance(b) {
        [a, mix(b, a, pull_b)]
    } else {
        [mix(a, b, pull_a), b]
    }
}

/// Las puntas con las que se pinta el panel, si no es de cristal: las dos
/// iguales con un color liso.
pub fn panel_ends(face: Face) -> Option<[u32; 2]> {
    let a = face.solid?;
    Some(fade_ends(a, face.fade.map_or(a, |f| f.to)))
}

/// Lo que hay que mirar para que algo se lea en todo el panel, si no es de
/// cristal: su color más oscuro, el de en medio y el más claro.
pub fn shades(face: Face) -> Option<[u32; 3]> {
    let ends = panel_ends(face)?;
    let by = |a: &u32, b: &u32| luminance(*a).total_cmp(&luminance(*b));
    Some([
        along(ends).min_by(by)?,
        mix(ends[0], ends[1], 50),
        along(ends).max_by(by)?,
    ])
}

/// Texto oscuro y claro, los de [`LIGHT`] y [`DARK`].
const INK_DARK: u32 = 0x1B1D22;
const INK_LIGHT: u32 = 0xFFFFFF;
/// Contraste mínimo (WCAG) sobre un color liso: el del texto tenue, y el de
/// barras, anillos y colores con nombre.
const MIN_TEXT: f32 = 4.5;
const MIN_SHAPE: f32 = 3.0;

/// Contraste (WCAG) entre dos colores 0xRRGGBB, de 1 a 21.
fn contrast(a: u32, b: u32) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Sobre un panel de color `bg`, el texto oscuro se lee mejor que el blanco.
pub fn dark_text_on(bg: u32) -> bool {
    contrast(INK_DARK, bg) > contrast(INK_LIGHT, bg)
}

/// El color del texto sobre un panel de color `bg`.
pub fn text_on(bg: u32) -> u32 {
    if dark_text_on(bg) {
        INK_DARK
    } else {
        INK_LIGHT
    }
}

/// Mezcla de `a` y `b`: `percent` de 0 (todo `a`) a 100 (todo `b`).
fn mix(a: u32, b: u32, percent: u32) -> u32 {
    let ch = |s: u32| {
        let (a, b) = ((a >> s) & 0xFF, (b >> s) & 0xFF);
        ((a * (100 - percent) + b * percent + 50) / 100) << s
    };
    ch(16) | ch(8) | ch(0)
}

/// El texto tenue sobre un panel con esos colores (ver [`shades`]): tan
/// apagado como en el cristal, o menos si no se leería.
pub fn muted_on(bg: [u32; 3]) -> u32 {
    let ink = text_on(bg[1]);
    (62..100)
        .step_by(2)
        .map(|p| mix(bg[1], ink, p))
        .find(|&c| stands_out(c, bg, MIN_TEXT))
        .unwrap_or(ink)
}

fn stands_out(c: u32, bg: [u32; 3], min: f32) -> bool {
    bg.iter().all(|&b| contrast(c, b) >= min)
}

/// `c` acercado al color del texto lo justo para que se distinga sobre un
/// panel con esos colores (ver [`shades`]).
fn legible(c: u32, bg: [u32; 3]) -> u32 {
    let ink = text_on(bg[1]);
    (0..100)
        .step_by(5)
        .map(|p| mix(c, ink, p))
        .find(|&c| stands_out(c, bg, MIN_SHAPE))
        .unwrap_or(ink)
}

/// 0xRRGGBB de un color de Direct2D, sin su alfa.
fn to_rgb(c: D2D1_COLOR_F) -> u32 {
    let ch = |v: f32| (v * 255.0).round() as u32;
    (ch(c.r) << 16) | (ch(c.g) << 8) | ch(c.b)
}

/// El color de Harusaka por defecto (Sakura, el del logo), 0xRRGGBB.
pub const DEFAULT_ACCENT: u32 = 0xE0709A;
/// El color de Harusaka: rellena barras y anillos, y en el buscador el
/// cursor y la selección. Lo elige el usuario en Studio (`color` en
/// `escritorio.json`); lo comparten todas las ventanas.
static ACCENT: AtomicU32 = AtomicU32::new(DEFAULT_ACCENT);

/// El color de Harusaka (0xRRGGBB).
pub fn accent_rgb() -> u32 {
    ACCENT.load(Ordering::Relaxed)
}

/// Cambia el color de Harusaka. Las ventanas que ya existen lo toman con
/// [`View::refresh_accent`].
pub fn set_accent_rgb(rgb: u32) {
    ACCENT.store(rgb & 0xFF_FFFF, Ordering::Relaxed);
}

/// El color de Harusaka con alfa `a`.
pub(crate) fn accent(a: f32) -> D2D1_COLOR_F {
    hex(accent_rgb(), a)
}

/// El color de Harusaka para un aspecto del panel. Sobre el cristal claro se
/// oscurece lo justo para que se lea (4,5:1 con blanco), sin cambiar de matiz;
/// sobre un color liso, ver [`legible`].
pub fn accent_on(face: Face) -> u32 {
    let mut c = accent_rgb();
    if let Some(bg) = shades(face) {
        return legible(c, bg);
    }
    while face.light && luminance(c) > 0.18 {
        let ch = |s: u32| ((c >> s) & 0xFF) * 95 / 100;
        c = (ch(16) << 16) | (ch(8) << 8) | ch(0);
    }
    c
}

/// Luminancia relativa (WCAG) de un color 0xRRGGBB, de 0 a 1.
fn luminance(rgb: u32) -> f32 {
    let lin = |s: u32| {
        let c = ((rgb >> s) & 0xFF) as f32 / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(16) + 0.7152 * lin(8) + 0.0722 * lin(0)
}

struct StyleDef {
    family: PCWSTR,
    weight: DWRITE_FONT_WEIGHT,
    size: f32,
}

/// Alto de una cifra o una mayúscula, y cuánto queda su centro por debajo del
/// de la línea; las dos, en partes del tamaño de la letra. Para centrar de
/// verdad un número en su círculo.
const CAP_H: f32 = 0.7;
const CAP_LOW: f32 = 0.064;

/// Indexado por `Style as usize`.
const STYLES: [StyleDef; 4] = [
    StyleDef {
        family: w!("Segoe UI Variable Display"),
        weight: DWRITE_FONT_WEIGHT_SEMI_BOLD,
        size: 48.0,
    },
    StyleDef {
        family: w!("Segoe UI Variable Display"),
        weight: DWRITE_FONT_WEIGHT_SEMI_BOLD,
        size: 20.0,
    },
    StyleDef {
        family: w!("Segoe UI Variable Text"),
        weight: DWRITE_FONT_WEIGHT_REGULAR,
        size: 14.0,
    },
    StyleDef {
        family: w!("Segoe UI Variable Text"),
        weight: DWRITE_FONT_WEIGHT_REGULAR,
        size: 14.0,
    },
];

/// Las familias de `widget::FONTS`, en su orden. Vienen con Windows 11 y no se
/// distribuyen: su licencia deja usarlas, no copiarlas. Si falta alguna,
/// Windows pone otra.
const FAMILIES: [PCWSTR; crate::widget::FONTS.len()] = [
    w!("Bahnschrift"),
    w!("Palatino Linotype"),
    w!("Consolas"),
    w!("Ink Free"),
    w!("Segoe Script"),
    w!("Impact"),
    w!("Comic Sans MS"),
];

const fn rgba(r: f32, g: f32, b: f32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r, g, b, a }
}

// ---------------------------------------------------------------------------

/// Recursos de dibujo compartidos por todas las ventanas.
pub struct Gfx {
    scale: f32,
    pub(crate) d2d: ID2D1Factory,
    pub(crate) dw: IDWriteFactory,
    pub(crate) formats: [IDWriteTextFormat; 4],
    /// Extremos redondeados para el arco de los anillos.
    round: ID2D1StrokeStyle,
}

/// Render target de una ventana, enlazado una sola vez a su DIB, y sus
/// pinceles (que dependen del render target). Volver a enlazar un render
/// target compartido en cada repintado costaba ~40 % más CPU por tic.
pub(crate) struct Target {
    pub(crate) rt: ID2D1DCRenderTarget,
    pub(crate) bg: ID2D1SolidColorBrush,
    pub(crate) edge: ID2D1SolidColorBrush,
    track: ID2D1SolidColorBrush,
    pub(crate) accent: ID2D1SolidColorBrush,
    pub(crate) brushes: [ID2D1SolidColorBrush; 4],
    /// `good`, `warn` y `bad`.
    status: [ID2D1SolidColorBrush; 3],
}

impl Target {
    fn new(d2d: &ID2D1Factory, dc: HDC, size: SIZE) -> Result<Self> {
        unsafe {
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                usage: D2D1_RENDER_TARGET_USAGE_NONE,
                minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
            };
            let rt = d2d.CreateDCRenderTarget(&props)?;
            let full = RECT {
                left: 0,
                top: 0,
                right: size.cx,
                bottom: size.cy,
            };
            rt.BindDC(dc, &full)?;
            // Sin ClearType: sobre fondo translúcido solo es válido el gris.
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let brush = |c: &D2D1_COLOR_F| rt.CreateSolidColorBrush(c, None);
            Ok(Self {
                bg: brush(&DARK.bg)?,
                edge: brush(&DARK.edge)?,
                track: brush(&DARK.track)?,
                accent: brush(&accent(1.0))?,
                brushes: [
                    brush(&DARK.text[0])?,
                    brush(&DARK.text[1])?,
                    brush(&DARK.text[2])?,
                    brush(&DARK.text[3])?,
                ],
                status: [
                    brush(&DARK.status[0])?,
                    brush(&DARK.status[1])?,
                    brush(&DARK.status[2])?,
                ],
                rt,
            })
        }
    }

    /// Pone los colores de un aspecto (se crea con el cristal oscuro) y el
    /// color de Harusaka de ahora.
    fn set_colors(&self, face: Face) {
        let t = theme(face);
        unsafe {
            self.bg.SetColor(&t.bg);
            self.edge.SetColor(&t.edge);
            self.track.SetColor(&t.track);
            self.accent.SetColor(&hex(accent_on(face), 1.0));
            for (b, c) in self.brushes.iter().zip(&t.text) {
                b.SetColor(c);
            }
            for (b, c) in self.status.iter().zip(&t.status) {
                b.SetColor(c);
            }
        }
    }
}

impl Gfx {
    pub fn new(scale: f32) -> Result<Self> {
        unsafe {
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let format = |s: &StyleDef| text_format(&dw, s.family, s.weight, s.size * scale);
            let round = d2d.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    dashCap: D2D1_CAP_STYLE_FLAT,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    miterLimit: 10.0,
                    dashStyle: D2D1_DASH_STYLE_SOLID,
                    dashOffset: 0.0,
                },
                None,
            )?;
            Ok(Self {
                scale,
                formats: [
                    format(&STYLES[0])?,
                    format(&STYLES[1])?,
                    format(&STYLES[2])?,
                    format(&STYLES[3])?,
                ],
                round,
                d2d,
                dw,
            })
        }
    }

    pub fn scale(&self) -> f32 {
        self.scale
    }

    pub(crate) fn px(&self, dip: f32) -> f32 {
        (dip * self.scale).round()
    }
}

/// Un formato de texto con letra de `size` píxeles: una línea, y «…» si no
/// cabe.
fn text_format(
    dw: &IDWriteFactory,
    family: PCWSTR,
    weight: DWRITE_FONT_WEIGHT,
    size: f32,
) -> Result<IDWriteTextFormat> {
    unsafe {
        let mut locale = [0u16; 85]; // LOCALE_NAME_MAX_LENGTH
        if GetUserDefaultLocaleName(&mut locale) == 0 {
            locale[0] = 0;
        }
        let f = dw.CreateTextFormat(
            family,
            None,
            weight,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            PCWSTR(locale.as_ptr()),
        )?;
        f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        let sign = dw.CreateEllipsisTrimmingSign(&f)?;
        let trim = DWRITE_TRIMMING {
            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
            delimiter: 0,
            delimiterCount: 0,
        };
        f.SetTrimming(&trim, &sign)?;
        Ok(f)
    }
}

/// Los tramos de una gráfica dentro de `area` (izquierda, arriba, derecha,
/// abajo), en píxeles: cada uno, de 2 o más puntos seguidos con dato (un
/// NaN corta la línea). Los `points` huecos se reparten a lo ancho y el
/// último valor va en el borde derecho. Escala: de 0 a 100 si es un
/// porcentaje; si no, de 0 al mayor valor que se ve (al menos 1).
fn spark_runs(
    series: &VecDeque<f32>,
    points: usize,
    percent: bool,
    area: [f32; 4],
) -> Vec<Vec<(f32, f32)>> {
    let [l, t, r, b] = area;
    let top = if percent {
        100.0
    } else {
        series
            .iter()
            .copied()
            .filter(|v| v.is_finite())
            .fold(1.0, f32::max)
    };
    let step = (r - l) / points.saturating_sub(1).max(1) as f32;
    let skip = points.saturating_sub(series.len());
    let mut runs: Vec<Vec<(f32, f32)>> = Vec::new();
    let mut run = Vec::new();
    for (i, &v) in series.iter().enumerate() {
        if v.is_finite() {
            let y = b - (v / top).clamp(0.0, 1.0) * (b - t);
            run.push((l + (skip + i) as f32 * step, y));
        } else if !run.is_empty() {
            runs.push(std::mem::take(&mut run));
        }
    }
    runs.push(run);
    runs.retain(|r| r.len() >= 2);
    runs
}

/// Un rectángulo en píxeles: izquierda, arriba, derecha y abajo.
struct Area([f32; 4]);

impl Area {
    fn contains(&self, x: f32, y: f32) -> bool {
        let [l, t, r, b] = self.0;
        x >= l && x < r && y >= t && y < b
    }
}

/// Caja de un nodo en píxeles. `base` es la línea base relativa a `y`.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
struct Frame {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    base: f32,
    /// Tiene línea base (texto, o contenedor que empieza por texto). Las
    /// barras y los anillos no: en una fila se centran en vertical.
    has_base: bool,
    /// Origen del texto relativo a `x`, `y` (el del anillo va centrado).
    tx: f32,
    ty: f32,
    /// Tinta real del texto (izq., arriba, der., abajo) relativa a `x`, `y`.
    ink: [f32; 4],
    /// Lo que no cabe y se recorre con la rueda.
    over: f32,
}

struct TextCache {
    s: String,
    style: Style,
    /// No cabe entero: acaba en «…».
    cut: bool,
    /// En una nota, dónde acaba cada línea.
    lines: Vec<f32>,
    ink: [f32; 4],
    layout: IDWriteTextLayout,
    w: f32,
    h: f32,
    base: f32,
}

/// Superficie de dibujo de una ventana con capas: DIB de 32 bpp con alfa
/// premultiplicado, render target por software enlazado a ella y la
/// posición y el tamaño con que se entrega al compositor. La comparten los
/// widgets del escritorio y los de acción.
pub(crate) struct Canvas {
    pub(crate) hwnd: HWND,
    mem_dc: HDC,
    dib: HBITMAP,
    pub(crate) size: SIZE,
    pub(crate) pos: POINT,
    pub(crate) t: Target,
    /// Píxeles de la DIB (BGRA premultiplicado), para componer el fondo.
    pub(crate) bits: *mut u32,
}

impl Canvas {
    pub(crate) fn new(gfx: &Gfx, hwnd: HWND, size: SIZE, pos: POINT) -> Result<Self> {
        unsafe {
            let screen = GetDC(None);
            let mem_dc = CreateCompatibleDC(Some(screen));
            ReleaseDC(None, screen);
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: size.cx,
                    biHeight: -size.cy, // de arriba abajo
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let dib = match CreateDIBSection(Some(mem_dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
            {
                Ok(d) => d,
                Err(e) => {
                    let _ = DeleteDC(mem_dc);
                    return Err(e);
                }
            };
            SelectObject(mem_dc, dib.into());
            let t = match Target::new(&gfx.d2d, mem_dc, size) {
                Ok(t) => t,
                Err(e) => {
                    let _ = DeleteDC(mem_dc);
                    let _ = DeleteObject(dib.into());
                    return Err(e);
                }
            };
            Ok(Self {
                hwnd,
                mem_dc,
                dib,
                size,
                pos,
                t,
                bits: bits.cast(),
            })
        }
    }

    /// Envía la DIB al compositor. `dirty` limita la copia a la región cambiada.
    pub(crate) fn present(&self, dirty: Option<RECT>) -> Result<()> {
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let src = POINT::default();
        let dirty_ptr = dirty
            .as_ref()
            .map_or(std::ptr::null(), |r| r as *const RECT);
        let info = UPDATELAYEREDWINDOWINFO {
            cbSize: size_of::<UPDATELAYEREDWINDOWINFO>() as u32,
            hdcDst: HDC::default(),
            // Sin posición: la ventana se queda donde esté (el usuario puede
            // moverla arrastrando; `pos` solo sirve para el fondo).
            pptDst: std::ptr::null(),
            psize: &self.size,
            hdcSrc: self.mem_dc,
            pptSrc: &src,
            crKey: COLORREF(0),
            pblend: &blend,
            dwFlags: ULW_ALPHA,
            prcDirty: dirty_ptr,
        };
        unsafe { UpdateLayeredWindowIndirect(self.hwnd, &info).ok() }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.mem_dc);
            let _ = DeleteObject(self.dib.into());
        }
    }
}

/// Forma del panel: rectángulo redondeado del tamaño de la ventana, medio
/// píxel hacia dentro para que el borde de 1 px quede nítido. Devuelve
/// también el radio en píxeles.
pub(crate) fn panel_geometry(
    gfx: &Gfx,
    size: SIZE,
) -> Result<(ID2D1RoundedRectangleGeometry, f32)> {
    let r = RADIUS * gfx.scale;
    let g = unsafe {
        gfx.d2d.CreateRoundedRectangleGeometry(&D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: 0.5,
                top: 0.5,
                right: size.cx as f32 - 0.5,
                bottom: size.cy as f32 - 0.5,
            },
            radiusX: r,
            radiusY: r,
        })?
    };
    Ok((g, r))
}

/// Ancho máximo de cada nodo (ver `View::text_w`). En una celda solo se acota
/// lo que va directo o en una columna: en una fila, cada texto comparte el
/// ancho con sus vecinos.
fn text_widths(widget: &Widget, full: f32, gap: f32, scale: f32) -> Vec<f32> {
    fn cap(widget: &Widget, i: usize, w: f32, out: &mut [f32]) {
        match &widget.nodes[i] {
            Node::Column(kids) => kids.iter().for_each(|&k| cap(widget, k, w, out)),
            Node::Scroll { .. } => out[i] = w,
            Node::Row(_) => {}
            _ => out[i] = w,
        }
    }
    let mut out = vec![full; widget.nodes.len()];
    // Un hijo va siempre detrás de su padre en el vector.
    for (i, node) in widget.nodes.iter().enumerate() {
        match node {
            Node::Grid { columns, kids, .. } => {
                let cell = (out[i].floor() / *columns as f32).floor();
                let w = if *columns > 1 { cell - gap } else { cell };
                for &k in kids {
                    cap(widget, k, w.max(1.0), &mut out);
                }
            }
            // La primera deja la barra en el margen; las demás, a su derecha.
            Node::Scroll { h, kids } => {
                let w = match h {
                    Some(_) => out[i] - SCROLL_ROOM * scale,
                    None => out[i],
                };
                for &k in kids {
                    cap(widget, k, w.max(1.0), &mut out);
                }
            }
            Node::Free { kids, spots } => {
                for (&k, s) in kids.iter().zip(spots) {
                    // Hasta el borde derecho, si no dice cuánto.
                    let rest = match s.x {
                        Pos::At(x) => (widget.w - x) * scale,
                        _ => full,
                    };
                    let w = s.w.map_or(rest.min(full), |w| w * scale);
                    cap(widget, k, w.max(1.0), &mut out);
                }
            }
            _ => {}
        }
    }
    out
}

/// La columna con `scroll` en la que está cada nodo (no hay una dentro de
/// otra).
fn scroll_parents(widget: &Widget) -> Vec<Option<usize>> {
    let mut out = vec![None; widget.nodes.len()];
    // Un hijo va siempre detrás de su padre en el vector.
    for (i, node) in widget.nodes.iter().enumerate() {
        let (up, kids) = match node {
            Node::Scroll { kids, .. } => (Some(i), kids),
            Node::Column(kids)
            | Node::Row(kids)
            | Node::Grid { kids, .. }
            | Node::Free { kids, .. } => (out[i], kids),
            _ => continue,
        };
        kids.iter().for_each(|&k| out[k] = up);
    }
    out
}

/// Qué líneas de una nota se ven en `h` píxeles tras recorrer `at`, sin
/// partir ninguna: de dónde a dónde. `ends`: dónde acaba cada una.
fn note_window(ends: &[f32], h: f32, at: f32) -> (f32, f32) {
    let start = |i: usize| if i == 0 { 0.0 } else { ends[i - 1] };
    let first = (0..ends.len())
        .rev()
        .find(|&i| start(i) <= at + 0.5)
        .unwrap_or(0);
    let from = start(first);
    let to = ends[first.min(ends.len())..]
        .iter()
        .rev()
        .find(|&&e| e - from <= h + 0.5);
    (from, to.copied().unwrap_or(from + h))
}

/// Lo que se puede recorrer una nota: hasta que se ve su última línea.
fn note_over(ends: &[f32], h: f32) -> f32 {
    let all = ends.last().copied().unwrap_or(0.0);
    if all <= h + 0.5 {
        return 0.0;
    }
    let fits = |&&s: &&f32| all - s <= h + 0.5;
    ends.iter()
        .find(fits)
        .copied()
        // Una sola línea más alta que la nota.
        .filter(|&s| s < all)
        .unwrap_or_else(|| ends.iter().rev().nth(1).copied().unwrap_or(0.0))
}

pub struct View {
    c: Canvas,
    /// Fondo de escritorio desenfocado bajo la ventana, ya con la forma del
    /// panel (BGRA premultiplicado, del tamaño de la ventana), o `None` para
    /// el panel translúcido sin fondo o de color liso. Se compone debajo de lo que dibuja
    /// Direct2D: pintar bitmaps con Direct2D por software cargaba ~1,7 MB.
    glass: Option<Vec<u32>>,
    panel: ID2D1RoundedRectangleGeometry,
    /// Radio de las esquinas del panel, en píxeles.
    radius: f32,
    /// Aspecto del panel.
    face: Face,
    /// El pincel de su degradado, si lo tiene.
    fade: Option<ID2D1Brush>,
    /// Ancho máximo de cada nodo: el del panel, el de su celda en una
    /// cuadrícula o el de su sitio en `free`. Es el ancho de lo que lo ocupa
    /// todo; un texto que no cabe acaba en «…».
    text_w: Vec<f32>,
    frames: Vec<Frame>,
    /// Cajas del layout anterior, para saber qué se movió (se reutiliza).
    old_frames: Vec<Frame>,
    /// Búfer UTF-16 reutilizado al crear layouts de texto.
    wide: Vec<u16>,
    /// El formato de los textos con tamaño propio, por nodo; los demás usan
    /// el de su estilo, compartido.
    fonts: Vec<Option<IDWriteTextFormat>>,
    /// Textos y etiquetas de anillo, por nodo.
    texts: Vec<Option<TextCache>>,
    /// Valor (0–100) de barras y anillos, por nodo. NaN = sin dibujar aún.
    values: Vec<f32>,
    /// Color de cada nodo (`color`), ya resuelto con su condición.
    inks: Vec<Ink>,
    /// Imagen de cada nodo `image`, ya al tamaño final, y de qué archivo y a
    /// qué tamaño se leyó (para no leerla otra vez si no cambia).
    images: Vec<Option<Image>>,
    image_keys: Vec<Option<ImageKey>>,
    /// Los demás fotogramas de las imágenes animadas, por nodo.
    anims: Vec<Option<Anim>>,
    /// Lo que hay debajo de cada una, ya compuesto (ver [`Self::advance`]).
    unders: Vec<Option<Under>>,
    /// Mes de cada nodo `calendar`, o `None` si aún no hay fecha.
    cals: Vec<Option<Month>>,
    /// Últimos valores de cada `sparkline`, del más antiguo al más nuevo.
    series: Vec<VecDeque<f32>>,
    /// Lo recorrido con la rueda, por nodo (notas y columnas con `scroll`).
    scrolled: Vec<f32>,
    /// La columna con `scroll` en la que está cada nodo.
    inside: Vec<Option<usize>>,
    /// Qué botones se pueden pulsar ahora (por nodo).
    enabled: Vec<bool>,
    /// Botón bajo el ratón.
    hover: Option<usize>,
    /// Botón que se está pulsando y dónde empezó el clic.
    pressed: Option<(usize, i32, i32)>,
}

/// Un trozo de la ventana, con el panel y el fondo, pero sin la imagen
/// animada que va encima.
struct Under {
    rect: D2D_RECT_F,
    px: Vec<u32>,
}

/// De dónde sale una imagen ya leída: archivo, caja en píxeles y recorte.
type ImageKey = (PathBuf, u32, u32, Option<Crop>);

/// Lo que dibuja un `calendar`: el mes, el día de hoy y la semana del
/// formato regional.
#[derive(Debug, PartialEq)]
struct Month {
    /// Columna del día 1 (0 = la primera de la semana).
    offset: u8,
    days: u8,
    today: u8,
    /// Nombres de los días, ya en el orden de las columnas.
    names: [String; 7],
}

impl Month {
    fn new(year: u16, month: u8, today: u8) -> Self {
        let (first, names) = crate::time::week_names();
        Self {
            offset: (crate::time::weekday(year, month, 1) + 7 - first) % 7,
            days: crate::time::days_in_month(year, month),
            today,
            names: std::array::from_fn(|c| names[(usize::from(first) + c) % 7].clone()),
        }
    }

    /// Semanas que ocupa (4 a 6).
    fn weeks(&self) -> u8 {
        (self.offset + self.days).div_ceil(7)
    }
}

impl View {
    pub fn new(
        gfx: &Gfx,
        hwnd: HWND,
        widget: &Widget,
        size: SIZE,
        pos: POINT,
        backdrop: Option<&Backdrop>,
        face: Face,
    ) -> Result<Self> {
        let Surface::Glass = widget.surface;
        let (panel, radius) = panel_geometry(gfx, size)?;
        let c = Canvas::new(gfx, hwnd, size, pos)?;
        let n = widget.nodes.len();
        let max_text_w = (size.cx as f32 - 2.0 * PADDING * gfx.scale).max(1.0);
        let fonts = widget
            .nodes
            .iter()
            .map(|n| match n {
                Node::Text {
                    style, size, font, ..
                } if size.is_some() || font.is_some() => {
                    let s = &STYLES[*style as usize];
                    let family = font.map_or(s.family, |f| FAMILIES[f]);
                    let size = size.unwrap_or(s.size) * gfx.scale;
                    text_format(&gfx.dw, family, s.weight, size).map(Some)
                }
                _ => Ok(None),
            })
            .collect::<Result<_>>()?;
        let mut view = Self {
            fonts,
            c,
            glass: None,
            panel,
            radius,
            face,
            fade: None,
            text_w: text_widths(widget, max_text_w, gfx.px(CELL_GAP), gfx.scale),
            frames: vec![Frame::default(); n],
            old_frames: vec![Frame::default(); n],
            wide: Vec::new(),
            texts: (0..n).map(|_| None).collect(),
            values: vec![f32::NAN; n],
            inks: vec![Ink::Default; n],
            images: (0..n).map(|_| None).collect(),
            image_keys: vec![None; n],
            anims: (0..n).map(|_| None).collect(),
            unders: (0..n).map(|_| None).collect(),
            cals: (0..n).map(|_| None).collect(),
            series: (0..n).map(|_| VecDeque::new()).collect(),
            scrolled: vec![0.0; n],
            inside: scroll_parents(widget),
            enabled: vec![false; n],
            hover: None,
            pressed: None,
        };
        view.c.t.set_colors(face);
        view.fade = view.fade_brush();
        view.set_backdrop(backdrop);
        Ok(view)
    }

    /// Toma del mapa compartido la capa de fondo que queda bajo la ventana
    /// (se calcula una vez por posición). Sin mapa, el panel queda
    /// translúcido sin fondo. No repinta. `false` si no hay nada que repintar:
    /// ni tenía capa de fondo ni la tiene ahora.
    pub fn set_backdrop(&mut self, backdrop: Option<&Backdrop>) -> bool {
        let had = self.glass.is_some();
        let (w, h, r) = (self.c.size.cx as f32, self.c.size.cy as f32, self.radius);
        let o = panel_opacity(self.face.opacity);
        // Con el panel invisible o de color liso, el fondo desenfocado no
        // hace falta.
        let needed = o > 0.0 && self.face.solid.is_none();
        self.glass = backdrop.filter(|_| needed).and_then(|b| {
            b.under(self.c.pos, self.c.size, |x, y| {
                panel_cover(x, y, w, h, r) * o
            })
        });
        had || self.glass.is_some()
    }

    /// El degradado del panel, a la medida de la ventana. Sin él (o si no se
    /// puede crear), se pinta liso.
    fn fade_brush(&self) -> Option<ID2D1Brush> {
        let toward = self.face.fade?.toward;
        let mut ends = panel_ends(self.face)?;
        if toward == Toward::In {
            ends.reverse();
        }
        let stop = |position, rgb| D2D1_GRADIENT_STOP {
            position,
            color: hex(rgb, 1.0),
        };
        let (w, h) = (self.c.size.cx as f32, self.c.size.cy as f32);
        let center = Vector2 {
            x: w / 2.0,
            y: h / 2.0,
        };
        let rt = &self.c.t.rt;
        unsafe {
            let stops = rt
                .CreateGradientStopCollection(
                    &[stop(0.0, ends[0]), stop(1.0, ends[1])],
                    D2D1_GAMMA_2_2,
                    D2D1_EXTEND_MODE_CLAMP,
                )
                .ok()?;
            match toward {
                Toward::Side(x, y) => {
                    let (x, y) = (f32::from(x) * center.x, f32::from(y) * center.y);
                    let at = |s: f32| Vector2 {
                        x: center.x + x * s,
                        y: center.y + y * s,
                    };
                    let line = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: at(-1.0),
                        endPoint: at(1.0),
                    };
                    let brush = rt.CreateLinearGradientBrush(&line, None, &stops).ok()?;
                    brush.cast().ok()
                }
                // La elipse que pasa por las esquinas.
                Toward::Out | Toward::In => {
                    let ellipse = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                        center,
                        gradientOriginOffset: Vector2::default(),
                        radiusX: center.x * std::f32::consts::SQRT_2,
                        radiusY: center.y * std::f32::consts::SQRT_2,
                    };
                    let brush = rt.CreateRadialGradientBrush(&ellipse, None, &stops).ok()?;
                    brush.cast().ok()
                }
            }
        }
    }

    /// Toma el color de Harusaka actual (ver [`set_accent_rgb`]). No repinta.
    pub fn refresh_accent(&self) {
        self.c.t.set_colors(self.face);
    }

    /// Cambia el aspecto del panel y, si hace falta, su capa de fondo. No
    /// repinta. `false` si ya era ese.
    pub fn set_face(&mut self, face: Face, backdrop: Option<&Backdrop>) -> bool {
        if face == self.face {
            return false;
        }
        let before = std::mem::replace(&mut self.face, face);
        self.c.t.set_colors(face);
        self.fade = self.fade_brush();
        if face.opacity != before.opacity || face.solid.is_some() != before.solid.is_some() {
            self.set_backdrop(backdrop);
        }
        true
    }

    pub fn pos(&self) -> POINT {
        self.c.pos
    }

    pub fn size(&self) -> SIZE {
        self.c.size
    }

    /// La caja de cada nodo tras [`Self::update`], en píxeles: x, y, ancho y
    /// alto.
    pub fn boxes(&self) -> impl Iterator<Item = [f32; 4]> {
        self.frames.iter().map(|f| [f.x, f.y, f.w, f.h])
    }

    /// El alto que pide el contenido, con sus márgenes, en píxeles. Con las
    /// piezas colocadas a mano, el que tiene.
    pub fn content_height(&self, gfx: &Gfx, widget: &Widget) -> f32 {
        if matches!(widget.nodes[0], Node::Free { .. }) {
            return self.c.size.cy as f32;
        }
        self.frames[0].h + 2.0 * gfx.px(PADDING)
    }

    /// Algún nodo se sale del margen derecho, o un texto no cabe entero.
    pub fn overflows(&self, gfx: &Gfx, widget: &Widget) -> bool {
        // Colocadas a mano, las piezas pueden llegar al borde.
        let free = matches!(widget.nodes[0], Node::Free { .. });
        let (w, h) = (self.c.size.cx as f32, self.c.size.cy as f32);
        let right = if free { w } else { w - gfx.px(PADDING) };
        self.frames
            .iter()
            .any(|f| f.x + f.w > right + 1.0 || (free && f.y + f.h > h + 1.0))
            || self.texts.iter().flatten().any(|t| t.cut)
    }

    /// Una copia de lo dibujado: BGRA premultiplicado, de arriba abajo.
    pub fn pixels(&self) -> Vec<u32> {
        let n = self.c.size.cx as usize * self.c.size.cy as usize;
        unsafe {
            let _ = GdiFlush();
            // SAFETY: la DIB es de `size` píxeles de 32 bits y vive tanto
            // como la vista; nadie más la toca mientras tanto.
            std::slice::from_raw_parts(self.c.bits, n).to_vec()
        }
    }

    /// La ventana se movió: el panel toma el fondo de su nuevo sitio.
    pub fn moved(&mut self, pos: POINT, backdrop: Option<&Backdrop>) {
        self.c.pos = pos;
        self.set_backdrop(backdrop);
    }

    /// Cambia el texto de un nodo. Devuelve `true` si era distinto.
    pub fn set_text(&mut self, gfx: &Gfx, node: usize, style: Style, s: &str) -> Result<bool> {
        if self.texts[node]
            .as_ref()
            .is_some_and(|t| t.s == s && t.style == style)
        {
            return Ok(false);
        }
        self.wide.clear();
        self.wide.extend(s.encode_utf16());
        let max_w = self.text_w[node];
        let fmt = self.fonts[node]
            .as_ref()
            .unwrap_or(&gfx.formats[style as usize]);
        unsafe {
            let layout = gfx.dw.CreateTextLayout(&self.wide, fmt, max_w, f32::MAX)?;
            let mut m = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut m)?;
            let mut line = [DWRITE_LINE_METRICS::default()];
            let mut lines = 0;
            layout.GetLineMetrics(Some(&mut line), &mut lines)?;
            // La tinta se mide respecto a la caja de layout: se ajusta su alto
            // al real (el ancho ya es `max_w`, con alineación al inicio).
            layout.SetMaxHeight(m.height)?;
            let o = layout.GetOverhangMetrics()?;
            let ink = [-o.left, -o.top, max_w + o.right, m.height + o.bottom];
            self.texts[node] = Some(TextCache {
                ink,
                cut: line[0].isTrimmed.as_bool(),
                lines: Vec::new(),
                s: s.to_owned(),
                style,
                layout,
                w: m.widthIncludingTrailingWhitespace.min(max_w).ceil(),
                h: m.height.ceil(),
                base: line[0].baseline.round(),
            });
        }
        Ok(true)
    }

    /// Cambia el texto de una nota (o el de ayuda, si está vacía) en una caja
    /// del ancho del widget y `h` DIP de alto. Con más de una línea, la
    /// primera va en negrita, como un título. Lo que no cabe se recorre con
    /// la rueda.
    /// Devuelve `true` si era distinto.
    pub fn set_note(
        &mut self,
        gfx: &Gfx,
        node: usize,
        text: &str,
        placeholder: &str,
        h: f32,
    ) -> Result<bool> {
        let (s, style) = match text.trim_end() {
            "" => (placeholder, Style::Caption),
            t => (t, Style::Body),
        };
        if self.texts[node]
            .as_ref()
            .is_some_and(|t| t.s == s && t.style == style)
        {
            return Ok(false);
        }
        let (w, h) = (self.text_w[node].floor(), gfx.px(h).round());
        let wide: Vec<u16> = s.encode_utf16().collect();
        let mut lines = Vec::new();
        let layout = unsafe {
            // Con alto de sobra: DirectWrite descarta las líneas que no caben.
            let l = gfx.dw.CreateTextLayout(
                &wide,
                &gfx.formats[style as usize],
                w,
                f32::from(u16::MAX) * 16.0,
            )?;
            l.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
            // Sin «…»: una dirección larga sigue en la línea de abajo.
            l.SetTrimming(&DWRITE_TRIMMING::default(), None)?;
            if let Some(end) = wide.iter().position(|&c| c == u16::from(b'\n')) {
                let range = DWRITE_TEXT_RANGE {
                    startPosition: 0,
                    length: end as u32,
                };
                l.SetFontWeight(DWRITE_FONT_WEIGHT_SEMI_BOLD, range)?;
            }
            // Solo para saber cuántas líneas hay: con el búfer vacío da error.
            let mut count = 0;
            let _ = l.GetLineMetrics(None, &mut count);
            let mut all = vec![DWRITE_LINE_METRICS::default(); count as usize];
            l.GetLineMetrics(Some(&mut all), &mut count)?;
            let mut y = 0.0;
            lines.extend(all.iter().map(|m| {
                y += m.height;
                y
            }));
            l
        };
        self.texts[node] = Some(TextCache {
            // Una nota larga es lo normal.
            cut: false,
            lines,
            ink: [0.0, 0.0, w, h],
            s: s.to_owned(),
            style,
            layout,
            w,
            h,
            base: 0.0,
        });
        Ok(true)
    }

    /// Cambia el valor (0–100) de una barra o un anillo. Devuelve `true` si
    /// era distinto. Un valor no numérico se dibuja como 0.
    pub fn set_value(&mut self, node: usize, v: f32) -> bool {
        let v = clamp_pct(v);
        if self.values[node] == v {
            return false;
        }
        self.values[node] = v;
        true
    }

    /// Cambia la imagen de un nodo `image` (`None`: ninguna, p. ej. una ruta
    /// no válida). La lee y la reduce a su caja (`w × h` DIP) solo si cambió
    /// el archivo o la escala. Una imagen que no se puede leer deja el hueco
    /// vacío. Devuelve `true` si cambió.
    pub fn set_image(
        &mut self,
        gfx: &Gfx,
        node: usize,
        file: Option<&Path>,
        (w, h): (f32, f32),
        crop: Option<Crop>,
    ) -> bool {
        let (bw, bh) = (gfx.px(w).round() as u32, gfx.px(h).round() as u32);
        let crop = crop.map(|c| Crop {
            radius: gfx.px(c.radius),
            ..c
        });
        let key = file.map(|f| (f.to_path_buf(), bw, bh, crop));
        if self.image_keys[node] == key {
            return false;
        }
        // Primero se suelta la de antes: su memoria cuenta para la nueva.
        self.anims[node] = None;
        (self.images[node], self.anims[node]) = file
            .and_then(|f| crate::image::load(f, bw, bh, crop.as_ref()).ok())
            .map_or((None, None), |(img, anim)| (Some(img), anim));
        self.image_keys[node] = key;
        true
    }

    /// Tiene alguna imagen que se mueve.
    pub fn animated(&self) -> bool {
        self.anims.iter().any(Option::is_some)
    }

    /// Suelta los fotogramas: la ventana se va a cerrar.
    pub fn stop(&mut self) {
        self.anims.fill_with(|| None);
        self.unders.fill_with(|| None);
    }

    /// Dónde está cada imagen que se mueve, en píxeles de la ventana.
    pub fn moving(&self) -> impl Iterator<Item = RECT> + '_ {
        let boxes = self.anims.iter().zip(&self.frames);
        boxes.filter(|(a, _)| a.is_some()).map(|(_, f)| RECT {
            left: f.x as i32,
            top: f.y as i32,
            right: (f.x + f.w) as i32,
            bottom: (f.y + f.h) as i32,
        })
    }

    /// Avanza las imágenes animadas hasta `now`; en `changed`, los nodos que
    /// cambiaron. Devuelve cuándo toca el siguiente cambio.
    pub fn step(&mut self, now: u64, changed: &mut Vec<usize>) -> Option<u64> {
        let mut next: Option<u64> = None;
        for (i, (anim, img)) in self.anims.iter_mut().zip(&mut self.images).enumerate() {
            if let (Some(anim), Some(img)) = (anim, img) {
                let (moved, due) = anim.step(now, img);
                if moved {
                    changed.push(i);
                }
                next = Some(next.map_or(due, |n| n.min(due)));
            }
        }
        next
    }

    /// Repinta las imágenes animadas de `changed`, que ya tienen puesto su
    /// fotograma. Si nada más ocupa su sitio, no pasa por Direct2D: copia lo
    /// que hay debajo, que se guarda la primera vez, y pone el fotograma.
    pub fn advance(&mut self, gfx: &Gfx, widget: &Widget, changed: &[usize]) -> Result<()> {
        let mut slow = Vec::new();
        for &i in changed {
            let alone = |r: &D2D_RECT_F| {
                widget.nodes.iter().enumerate().all(|(k, n)| {
                    // Lo que contiene a los demás no pinta en su sitio.
                    k == i
                        || self
                            .node_rect(n, k, &self.frames[k])
                            .is_none_or(|o| !intersects(&o, r))
                })
            };
            let rect = self
                .node_rect(&widget.nodes[i], i, &self.frames[i])
                .filter(|_| self.band(i).is_none())
                .filter(alone);
            let Some(rect) = rect else {
                slow.push(i);
                continue;
            };
            if self.unders[i].is_none() {
                let img = self.images[i].take();
                let res = self.compose(gfx, widget, rect);
                self.images[i] = img;
                res?;
                let mut px = Vec::new();
                self.rows(rect, |row| px.extend_from_slice(row));
                self.unders[i] = Some(Under { rect, px });
            }
            if let Some(u) = &self.unders[i] {
                let w = (u.rect.right - u.rect.left) as usize;
                let mut from = u.px.chunks_exact(w.max(1));
                self.rows(u.rect, |row| {
                    if let Some(f) = from.next() {
                        row.copy_from_slice(f);
                    }
                });
            }
            self.draw_images(widget, &rect, false);
            self.c.present(Some(to_rect(rect)))?;
        }
        if slow.is_empty() {
            return Ok(());
        }
        self.update(gfx, widget, &slow, false)
    }

    /// Las filas de `r` (en píxeles enteros, dentro de la ventana) en la DIB.
    fn rows(&self, r: D2D_RECT_F, mut each: impl FnMut(&mut [u32])) {
        let w = self.c.size.cx as usize;
        let n = w * self.c.size.cy as usize;
        let dst = unsafe {
            let _ = GdiFlush();
            // SAFETY: la DIB es de `size` píxeles de 32 bits y vive tanto
            // como la vista; nadie más la toca mientras tanto.
            std::slice::from_raw_parts_mut(self.c.bits, n)
        };
        for y in r.top as usize..r.bottom as usize {
            each(&mut dst[y * w + r.left as usize..y * w + r.right as usize]);
        }
    }

    /// Cambia la fecha de un nodo `calendar` (año, mes y día; `None` sin
    /// fecha). Devuelve `true` si cambió lo que dibuja.
    pub fn set_calendar(&mut self, node: usize, date: Option<(u16, u8, u8)>) -> bool {
        let m = date
            .filter(|&(_, m, d)| (1..=12).contains(&m) && d >= 1)
            .map(|(y, m, d)| Month::new(y, m, d));
        if self.cals[node] == m {
            return false;
        }
        self.cals[node] = m;
        true
    }

    /// Añade el valor de una lectura (NaN: sin dato, corta la línea) a una
    /// `sparkline` que guarda `points`. Devuelve `true`: siempre cambia.
    pub fn push_point(&mut self, node: usize, v: f32, points: usize) -> bool {
        let s = &mut self.series[node];
        while s.len() >= points {
            s.pop_front();
        }
        s.push_back(v);
        true
    }

    /// Cambia la imagen del icono de un `button` de `size` DIP (ver
    /// [`Self::set_image`]).
    pub fn set_icon(&mut self, gfx: &Gfx, node: usize, file: Option<&Path>, size: f32) -> bool {
        let side = size * BUTTON_ICON;
        self.set_image(gfx, node, file, (side, side), None)
    }

    /// Cambia si un `button` se puede pulsar. Devuelve `true` si cambió.
    pub fn set_enabled(&mut self, node: usize, on: bool) -> bool {
        std::mem::replace(&mut self.enabled[node], on) != on
    }

    /// El botón que se puede pulsar, o la nota, en ese punto de la ventana.
    pub fn button_at(&self, widget: &Widget, x: i32, y: i32) -> Option<usize> {
        let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
        widget.nodes.iter().enumerate().position(|(i, n)| {
            let f = &self.frames[i];
            if self.band(i).is_some_and(|(t, b)| y < t || y > b) {
                return false;
            }
            if matches!(n, Node::Note { .. }) {
                return self.note_box(f).contains(x, y);
            }
            let r = f.w / 2.0;
            matches!(n, Node::Button { .. })
                && self.enabled[i]
                && (x - f.x - r).hypot(y - f.y - r) <= r
        })
    }

    /// Lo que se recorre con la rueda en ese punto de la ventana.
    pub fn scroll_at(&self, widget: &Widget, x: i32, y: i32) -> Option<usize> {
        let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
        widget.nodes.iter().enumerate().position(|(i, n)| {
            let f = &self.frames[i];
            f.over > 0.0
                && match n {
                    Node::Note { .. } => self.note_box(f).contains(x, y),
                    // La primera es el widget entero, con sus márgenes.
                    Node::Scroll { h: None, .. } => true,
                    Node::Scroll { .. } => Area([f.x, f.y, f.x + f.w, f.y + f.h]).contains(x, y),
                    _ => false,
                }
        })
    }

    /// Recorre `dy` píxeles (hacia abajo) una nota o una columna. No repinta:
    /// devuelve `true` si se movió.
    pub fn scroll_by(&mut self, node: usize, dy: f32) -> bool {
        let to = (self.scrolled[node] + dy).clamp(0.0, self.frames[node].over);
        std::mem::replace(&mut self.scrolled[node], to) != to
    }

    /// Deja la primera columna recorrida hasta `at` (o hasta donde llegue) y
    /// devuelve cuánto quedó. 0 si no se recorre.
    pub fn scroll_first(&mut self, gfx: &Gfx, widget: &Widget, at: f32) -> Result<f32> {
        if self.frames[0].over > 0.0 && self.scroll_by(0, at) {
            self.update(gfx, widget, &[0], false)?;
        }
        Ok(self.scrolled[0])
    }

    /// La franja (arriba y abajo) a la que se recorta un nodo: la de su
    /// columna con `scroll`.
    fn band(&self, i: usize) -> Option<(f32, f32)> {
        self.inside[i].map(|s| (self.frames[s].y, self.frames[s].y + self.frames[s].h))
    }

    /// La nota y su resalte, en píxeles.
    fn note_box(&self, f: &Frame) -> Area {
        let p = (NOTE_PAD * self.radius / RADIUS).round();
        Area([f.x - p, f.y - p, f.x + f.w + p, f.y + f.h + p])
    }

    pub fn hover(&self) -> Option<usize> {
        self.hover
    }

    pub fn pressed(&self) -> Option<(usize, i32, i32)> {
        self.pressed
    }

    /// Cambia el botón bajo el ratón y el que se pulsa. No repinta: devuelve
    /// los nodos que cambian de aspecto.
    pub fn set_pointer(
        &mut self,
        hover: Option<usize>,
        pressed: Option<(usize, i32, i32)>,
    ) -> Vec<usize> {
        let before = (self.hover, self.pressed.map(|p| p.0));
        self.hover = hover;
        self.pressed = pressed;
        if before == (hover, pressed.map(|p| p.0)) {
            return Vec::new();
        }
        [before.0, before.1, hover, pressed.map(|p| p.0)]
            .into_iter()
            .flatten()
            .collect()
    }

    /// Cambia el color de un nodo. Devuelve `true` si era distinto.
    pub fn set_ink(&mut self, node: usize, ink: Ink) -> bool {
        if self.inks[node] == ink {
            return false;
        }
        self.inks[node] = ink;
        true
    }

    /// Pincel del texto de un nodo: el de su estilo, o el de su `color`.
    fn text_brush(&self, ink: Ink, style: Style) -> &ID2D1SolidColorBrush {
        let t = &self.c.t;
        match ink {
            Ink::Default => &t.brushes[style as usize],
            Ink::Accent => &t.accent,
            Ink::Good => &t.status[0],
            Ink::Warn => &t.status[1],
            Ink::Bad => &t.status[2],
            Ink::Muted => &t.brushes[Style::Caption as usize],
        }
    }

    /// Tinte de una imagen con `color` (`0xRRGGBB` y opacidad), o `None`:
    /// sin `color`, la imagen sale con sus colores (salvo un icono blanco en
    /// el panel claro, que toma el color del texto).
    fn image_tint(&self, ink: Ink, img: &Image) -> Option<(u32, f32)> {
        let rgb = |c: D2D1_COLOR_F| (to_rgb(c), c.a);
        let t = theme(self.face);
        Some(match ink {
            Ink::Default if self.face.light && crate::image::is_white(img) => {
                rgb(t.text[Style::Body as usize])
            }
            Ink::Default => return None,
            Ink::Accent => (accent_on(self.face), 1.0),
            Ink::Good => rgb(t.status[0]),
            Ink::Warn => rgb(t.status[1]),
            Ink::Bad => rgb(t.status[2]),
            Ink::Muted => rgb(t.text[Style::Caption as usize]),
        })
    }

    /// Pincel del relleno de una barra o un anillo: el color de Harusaka,
    /// o el de su `color`.
    fn shape_brush(&self, ink: Ink) -> &ID2D1SolidColorBrush {
        match ink {
            Ink::Default | Ink::Accent => &self.c.t.accent,
            other => self.text_brush(other, Style::Body),
        }
    }

    /// Recalcula el layout, y repinta y presenta solo lo que cambió: los
    /// nodos de `changed` y los que se hayan movido. Con `full`, todo.
    pub fn update(
        &mut self,
        gfx: &Gfx,
        widget: &Widget,
        changed: &[usize],
        full: bool,
    ) -> Result<()> {
        std::mem::swap(&mut self.frames, &mut self.old_frames);
        self.frames.fill(Frame::default());
        self.measure(gfx, widget, 0);
        let root = self.frames[0];
        let pad = gfx.px(PADDING);
        // Arriba a la izquierda en horizontal; centrado en vertical.
        let y = ((self.c.size.cy as f32 - root.h) / 2.0).round().max(pad);
        match &widget.nodes[0] {
            Node::Free { .. } => self.place(gfx, widget, 0, 0.0, 0.0),
            _ => self.place(gfx, widget, 0, pad, y),
        }

        let dirty = if full {
            None
        } else {
            let mut d: Option<D2D_RECT_F> = None;
            for (i, node) in widget.nodes.iter().enumerate() {
                let (o, n) = (&self.old_frames[i], &self.frames[i]);
                if o != n || changed.contains(&i) {
                    for f in [o, n] {
                        if let Some(r) = self.node_rect(node, i, f) {
                            d = Some(union(d, r));
                        }
                    }
                }
            }
            match d {
                Some(d) => Some(d),
                None => return Ok(()), // nada visible cambió
            }
        };
        for u in &mut self.unders {
            if u.as_ref()
                .is_some_and(|u| dirty.as_ref().is_none_or(|d| intersects(&u.rect, d)))
            {
                *u = None;
            }
        }
        self.paint(gfx, widget, dirty)
    }

    fn measure(&mut self, gfx: &Gfx, widget: &Widget, i: usize) {
        let f = match &widget.nodes[i] {
            Node::Text { .. } => match &self.texts[i] {
                Some(t) => Frame {
                    w: t.w,
                    h: t.h,
                    base: t.base,
                    has_base: true,
                    ink: t.ink,
                    ..Default::default()
                },
                None => Frame::default(),
            },
            Node::Input { .. } | Node::List { .. } => Frame::default(),
            Node::Note { h, .. } => {
                let h = gfx.px(*h).round();
                let ends = self.texts[i].as_ref().map_or(&[][..], |t| &t.lines);
                let over = note_over(ends, h);
                let at = self.scrolled[i].min(over);
                let ty = -note_window(ends, h, at).0;
                self.scrolled[i] = at;
                Frame {
                    w: self.text_w[i].floor(),
                    h,
                    ty,
                    over,
                    ..Default::default()
                }
            }
            Node::Sparkline { h, .. } => Frame {
                w: self.text_w[i].floor(),
                h: gfx.px(*h).round(),
                ..Default::default()
            },
            Node::Calendar { .. } => Frame {
                w: self.text_w[i].floor(),
                h: self.cals[i]
                    .as_ref()
                    .map_or(0.0, |m| gfx.px(CAL_ROW) * f32::from(1 + m.weeks())),
                ..Default::default()
            },
            // Filas de `columns` celdas iguales; cada fila, tan alta como su
            // hijo más alto.
            Node::Grid { columns, kids, .. } => {
                let mut h = 0.0f32;
                for (r, row) in kids.chunks(*columns).enumerate() {
                    let mut rh = 0.0f32;
                    for &k in row {
                        self.measure(gfx, widget, k);
                        rh = rh.max(self.frames[k].h);
                    }
                    if r > 0 {
                        h += gfx.px(GRID_GAP);
                    }
                    h += rh;
                }
                Frame {
                    w: self.text_w[i].floor(),
                    h,
                    ..Default::default()
                }
            }
            Node::Image { w, h, .. } => Frame {
                w: gfx.px(*w).round(),
                h: gfx.px(*h).round(),
                ..Default::default()
            },
            Node::Button { size, .. } => Frame {
                w: gfx.px(*size),
                h: gfx.px(*size),
                ..Default::default()
            },
            Node::Divider => Frame {
                w: self.text_w[i].floor(),
                h: gfx.px(1.0).round().max(1.0) + 2.0 * gfx.px(DIVIDER_PAD).round(),
                ..Default::default()
            },
            Node::Bar(_) => Frame {
                w: self.text_w[i].floor(),
                h: gfx.px(BAR_H) + 2.0 * gfx.px(BAR_PAD),
                ..Default::default()
            },
            Node::Ring { .. } => {
                let d = gfx.px(RING_D);
                let mut f = Frame {
                    w: d,
                    h: d,
                    ..Default::default()
                };
                if let Some(t) = &self.texts[i] {
                    f.tx = ((d - t.w) / 2.0).round();
                    let cap = CAP_H * STYLES[t.style as usize].size * gfx.scale;
                    f.ty = ((d + cap) / 2.0 - t.base).round();
                    let [l, top, r, b] = t.ink;
                    f.ink = [l + f.tx, top + f.ty, r + f.tx, b + f.ty];
                }
                f
            }
            Node::Column(kids) => {
                let gap = gfx.px(COLUMN_GAP);
                let mut f = Frame::default();
                for (n, &k) in kids.iter().enumerate() {
                    self.measure(gfx, widget, k);
                    let c = self.frames[k];
                    if n == 0 {
                        f.base = c.base;
                        f.has_base = c.has_base;
                    } else {
                        f.h += gap;
                    }
                    f.w = f.w.max(c.w);
                    f.h += c.h;
                }
                f
            }
            // Como una columna, pero solo se ve una parte.
            Node::Scroll { h, kids } => {
                let mut all = 0.0f32;
                for (n, &k) in kids.iter().enumerate() {
                    self.measure(gfx, widget, k);
                    all += self.frames[k].h + if n > 0 { gfx.px(COLUMN_GAP) } else { 0.0 };
                }
                let room = match h {
                    Some(h) => gfx.px(*h).round(),
                    None => (self.c.size.cy as f32 - 2.0 * gfx.px(PADDING)).max(1.0),
                };
                let over = (all - room).ceil().max(0.0);
                self.scrolled[i] = self.scrolled[i].min(over);
                Frame {
                    w: self.text_w[i].floor(),
                    h: all.min(room),
                    over,
                    ..Default::default()
                }
            }
            // Todo el widget: cada hijo va adonde dice su sitio.
            Node::Free { kids, .. } => {
                for &k in kids {
                    self.measure(gfx, widget, k);
                }
                Frame {
                    w: self.c.size.cx as f32,
                    h: self.c.size.cy as f32,
                    ..Default::default()
                }
            }
            // Fila: los hijos con texto comparten línea base; las barras y
            // los anillos se centran en vertical.
            Node::Row(kids) => {
                let gap = gfx.px(ROW_GAP);
                let (mut w, mut asc, mut desc, mut boxes) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
                let mut has_base = false;
                for (n, &k) in kids.iter().enumerate() {
                    self.measure(gfx, widget, k);
                    let c = self.frames[k];
                    if n > 0 {
                        w += gap;
                    }
                    w += c.w;
                    if c.has_base {
                        has_base = true;
                        asc = asc.max(c.base);
                        desc = desc.max(c.h - c.base);
                    } else {
                        boxes = boxes.max(c.h);
                    }
                }
                let h = (asc + desc).max(boxes);
                Frame {
                    w,
                    h,
                    base: ((h - asc - desc) / 2.0).round() + asc,
                    has_base,
                    ..Default::default()
                }
            }
        };
        self.frames[i] = f;
    }

    fn place(&mut self, gfx: &Gfx, widget: &Widget, i: usize, x: f32, y: f32) {
        self.frames[i].x = x;
        self.frames[i].y = y;
        match &widget.nodes[i] {
            Node::Text { .. }
            | Node::Note { .. }
            | Node::Bar(_)
            | Node::Divider
            | Node::Ring { .. }
            | Node::Image { .. }
            | Node::Button { .. }
            | Node::Calendar { .. }
            | Node::Sparkline { .. }
            | Node::Input { .. }
            | Node::List { .. } => {}
            // Cada hijo, centrado en su celda (o a su izquierda).
            Node::Grid {
                columns,
                start,
                kids,
            } => {
                let cell = (self.frames[i].w / *columns as f32).floor();
                let mut cy = y;
                for row in kids.chunks(*columns) {
                    let rh = row.iter().map(|&k| self.frames[k].h).fold(0.0, f32::max);
                    for (c, &k) in row.iter().enumerate() {
                        let f = self.frames[k];
                        let free = if *start { 0.0 } else { (cell - f.w) / 2.0 };
                        let cx = x + c as f32 * cell + free.round();
                        self.place(gfx, widget, k, cx, cy + ((rh - f.h) / 2.0).round());
                    }
                    cy += rh + gfx.px(GRID_GAP);
                }
            }
            Node::Free { kids, spots } => {
                let at = |pos: Pos, all: f32, own: f32| match pos {
                    Pos::Start => gfx.px(PADDING),
                    Pos::Center => ((all - own) / 2.0).round(),
                    Pos::End => all - gfx.px(PADDING) - own,
                    Pos::At(v) => gfx.px(v),
                };
                let all = self.frames[i];
                for (&k, s) in kids.iter().zip(spots) {
                    let f = self.frames[k];
                    let (kx, ky) = (at(s.x, all.w, f.w), at(s.y, all.h, f.h));
                    self.place(gfx, widget, k, kx, ky);
                }
            }
            Node::Column(kids) | Node::Scroll { kids, .. } => {
                let gap = gfx.px(COLUMN_GAP);
                let mut cy = y - self.scrolled[i].round();
                for &k in kids {
                    self.place(gfx, widget, k, x, cy);
                    cy += self.frames[k].h + gap;
                }
            }
            Node::Row(kids) => {
                let gap = gfx.px(ROW_GAP);
                let Frame { base, h, .. } = self.frames[i];
                let mut cx = x;
                for &k in kids {
                    let c = self.frames[k];
                    let cy = if c.has_base {
                        y + base - c.base
                    } else {
                        y + ((h - c.h) / 2.0).round()
                    };
                    self.place(gfx, widget, k, cx, cy);
                    cx += c.w + gap;
                }
            }
        }
    }

    /// Lo que pinta el nodo `i` con la caja `f`, en píxeles enteros y
    /// recortado a la ventana. `None` si no pinta nada (contenedores).
    fn node_rect(&self, node: &Node, i: usize, f: &Frame) -> Option<D2D_RECT_F> {
        let text = self.texts[i].is_some().then(|| {
            let [l, t, r, b] = f.ink;
            [f.x + l, f.y + t, f.x + r, f.y + b]
        });
        let shape = [f.x, f.y, f.x + f.w, f.y + f.h];
        let [l, t, r, b] = match node {
            Node::Text { .. } => text?,
            Node::Note { .. } => self.note_box(f).0,
            Node::Bar(_)
            | Node::Divider
            | Node::Image { .. }
            | Node::Button { .. }
            | Node::Calendar { .. }
            | Node::Sparkline { .. } => shape,
            Node::Ring { .. } => match text {
                Some(s) => [
                    s[0].min(shape[0]),
                    s[1].min(shape[1]),
                    s[2].max(shape[2]),
                    s[3].max(shape[3]),
                ],
                None => shape,
            },
            // `input` y `list` solo van en widgets de acción (ver `search`).
            // Lo que se movió dentro, y la barra (la primera la lleva en el
            // margen).
            Node::Scroll { .. } => [f.x, f.y, self.thumb_right(node, f), f.y + f.h],
            Node::Column(_)
            | Node::Row(_)
            | Node::Grid { .. }
            | Node::Free { .. }
            | Node::Input { .. }
            | Node::List { .. } => return None,
        };
        let (t, b) = match self.band(i) {
            Some((top, bottom)) if t >= bottom || b <= top => return None,
            Some((top, bottom)) => (t.max(top), b.min(bottom)),
            None => (t, b),
        };
        // Más 1 px de suavizado.
        Some(D2D_RECT_F {
            left: (l - 1.0).floor().max(0.0),
            top: (t - 1.0).floor().max(0.0),
            right: (r + 1.0).ceil().min(self.c.size.cx as f32),
            bottom: (b + 1.0).ceil().min(self.c.size.cy as f32),
        })
    }

    /// Hasta dónde llega la barra de lo que se recorre.
    fn thumb_right(&self, node: &Node, f: &Frame) -> f32 {
        let w = self.c.size.cx as f32;
        match node {
            Node::Note { .. } => (self.note_box(f).0[2] - 1.0).min(w),
            Node::Scroll { h: None, .. } => (w - (w - f.x - f.w) / 3.0).round(),
            _ => f.x + f.w,
        }
    }

    /// La barra: dónde se está y cuánto falta.
    fn draw_thumb(&self, gfx: &Gfx, node: &Node, i: usize, f: &Frame) {
        let len = (f.h * f.h / (f.h + f.over))
            .max(gfx.px(SCROLL_MIN))
            .min(f.h);
        let top = f.y + (f.h - len) * self.scrolled[i] / f.over;
        let (right, w) = (self.thumb_right(node, f), gfx.px(SCROLL_W));
        let bar = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: right - w,
                top,
                right,
                bottom: top + len,
            },
            radiusX: w / 2.0,
            radiusY: w / 2.0,
        };
        unsafe { self.c.t.rt.FillRoundedRectangle(&bar, &self.c.t.track) };
    }

    /// `dirty = None` repinta la ventana entera.
    fn paint(&self, gfx: &Gfx, widget: &Widget, dirty: Option<D2D_RECT_F>) -> Result<()> {
        let clip = dirty.unwrap_or(D2D_RECT_F {
            left: 0.0,
            top: 0.0,
            right: self.c.size.cx as f32,
            bottom: self.c.size.cy as f32,
        });
        self.compose(gfx, widget, clip)?;
        self.c.present(dirty.map(to_rect))
    }

    /// Dibuja en la DIB lo que cae en `clip`, sin enseñarlo.
    fn compose(&self, gfx: &Gfx, widget: &Widget, clip: D2D_RECT_F) -> Result<()> {
        let (tg, rt) = (&self.c.t, &self.c.t.rt);
        unsafe {
            rt.BeginDraw();
            rt.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_ALIASED);
            rt.Clear(None);
            // El tinte nunca baja a 0: un píxel con alfa 0 no recibe clics, y
            // el widget se tiene que poder arrastrar y abrir su menú también
            // sin panel. Con `MIN_HIT` no se ve.
            let o = panel_opacity(self.face.opacity);
            tg.edge.SetOpacity(o);
            if let Some(fade) = &self.fade {
                fade.SetOpacity(o.max(MIN_HIT));
                rt.FillGeometry(&self.panel, fade, None);
            } else {
                tg.bg.SetOpacity(o.max(MIN_HIT));
                rt.FillGeometry(&self.panel, &tg.bg, None);
            }
            rt.DrawGeometry(&self.panel, &tg.edge, 1.0, None);
            // Las imágenes van entre el panel y lo demás: un texto encima de
            // una foto se lee. Solo quien las tiene paga la pasada de más.
            if self.images_in(widget, &clip, false) {
                rt.PopAxisAlignedClip();
                rt.EndDraw(None, None)?;
                self.draw_images(widget, &clip, false);
                rt.BeginDraw();
                rt.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_ALIASED);
            }
            let mut res = Ok(());
            for (i, node) in widget.nodes.iter().enumerate() {
                let f = &self.frames[i];
                match self.node_rect(node, i, f) {
                    Some(r) if intersects(&r, &clip) => {}
                    _ => continue,
                }
                // Lo que se recorre se corta por arriba y por abajo.
                let band = match node {
                    Node::Note { .. } => self.texts[i].as_ref().map(|t| {
                        let (from, to) = note_window(&t.lines, f.h, -f.ty);
                        (f.y, f.y + to - from)
                    }),
                    _ => self.band(i),
                };
                if matches!(node, Node::Note { .. }) && self.hover == Some(i) {
                    self.draw_note_hover(gfx, f);
                }
                if f.over > 0.0 {
                    self.draw_thumb(gfx, node, i, f);
                }
                if let Some((top, bottom)) = band {
                    let cut = D2D_RECT_F {
                        top,
                        bottom,
                        left: 0.0,
                        right: self.c.size.cx as f32,
                    };
                    rt.PushAxisAlignedClip(&cut, D2D1_ANTIALIAS_MODE_ALIASED);
                }
                match node {
                    Node::Divider => {
                        let pad = gfx.px(DIVIDER_PAD).round();
                        let line = D2D_RECT_F {
                            left: f.x,
                            top: f.y + pad,
                            right: f.x + f.w,
                            bottom: f.y + f.h - pad,
                        };
                        rt.FillRectangle(&line, &tg.track);
                    }
                    Node::Bar(_) => {
                        self.draw_bar(gfx, f, self.values[i], self.shape_brush(self.inks[i]))
                    }
                    Node::Ring { .. } => {
                        if let Err(e) =
                            self.draw_ring(gfx, f, self.values[i], self.shape_brush(self.inks[i]))
                        {
                            res = Err(e);
                        }
                    }
                    Node::Sparkline {
                        points, percent, ..
                    } => {
                        if let Err(e) = self.draw_sparkline(
                            gfx,
                            f,
                            &self.series[i],
                            *points,
                            *percent,
                            self.shape_brush(self.inks[i]),
                        ) {
                            res = Err(e);
                        }
                    }
                    Node::Button { .. } => self.draw_button(i, f),
                    Node::Calendar { .. } => {
                        if let Some(m) = &self.cals[i]
                            && let Err(e) = self.draw_calendar(gfx, f, m, self.inks[i])
                        {
                            res = Err(e);
                        }
                    }
                    _ => {}
                }
                if let Some(t) = &self.texts[i] {
                    // La etiqueta de un anillo sigue con su estilo: `color`
                    // pinta el arco.
                    let ink = match node {
                        Node::Ring { .. } => Ink::Default,
                        _ => self.inks[i],
                    };
                    rt.DrawTextLayout(
                        Vector2 {
                            x: f.x + f.tx,
                            y: f.y + f.ty,
                        },
                        &t.layout,
                        self.text_brush(ink, t.style),
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                    );
                }
                if band.is_some() {
                    rt.PopAxisAlignedClip();
                }
            }
            rt.PopAxisAlignedClip();
            rt.EndDraw(None, None)?;
            res?;
        }
        let rect = to_rect(clip);
        // Direct2D dibuja directamente en la DIB. Encima, los iconos de los
        // botones, a mano; debajo, el fondo. Las dos cosas, solo en lo
        // repintado (fuera, la DIB conserva la composición anterior).
        self.draw_images(widget, &clip, true);
        let n = self.c.size.cx as usize * self.c.size.cy as usize;
        if let Some(glass) = &self.glass {
            unsafe {
                let _ = GdiFlush();
                // SAFETY: la DIB es de `size` píxeles de 32 bits y vive tanto
                // como la vista; nadie más la toca mientras tanto.
                let dst = std::slice::from_raw_parts_mut(self.c.bits, n);
                backdrop::compose_under(dst, glass, self.c.size.cx as usize, rect);
            }
        }
        Ok(())
    }

    /// Hay imágenes (`icons`: iconos de botones; si no, las de `image`) que
    /// tocan `clip`.
    fn images_in(&self, widget: &Widget, clip: &D2D_RECT_F, icons: bool) -> bool {
        (0..self.images.len()).any(|i| self.image_shows(widget, i, clip, icons))
    }

    fn image_shows(&self, widget: &Widget, i: usize, clip: &D2D_RECT_F, icons: bool) -> bool {
        let f = &self.frames[i];
        self.images[i].is_some()
            && matches!(widget.nodes[i], Node::Button { .. }) == icons
            && f.x + f.w > clip.left
            && f.x < clip.right
            && f.y + f.h > clip.top
            && f.y < clip.bottom
    }

    /// Compone a mano en la DIB, dentro de `clip` (en píxeles enteros), las
    /// imágenes o los iconos de los botones. Fuera de `BeginDraw`/`EndDraw`.
    fn draw_images(&self, widget: &Widget, clip: &D2D_RECT_F, icons: bool) {
        if !self.images_in(widget, clip, icons) {
            return;
        }
        let n = self.c.size.cx as usize * self.c.size.cy as usize;
        let clip_px = [clip.left, clip.top, clip.right, clip.bottom].map(|v| v as i32);
        let dst = unsafe {
            let _ = GdiFlush();
            // SAFETY: la DIB es de `size` píxeles de 32 bits y vive tanto
            // como la vista; nadie más la toca mientras tanto.
            std::slice::from_raw_parts_mut(self.c.bits, n)
        };
        for (i, img) in self.images.iter().enumerate() {
            let Some(img) = img else { continue };
            if !self.image_shows(widget, i, clip, icons) {
                continue;
            }
            // Centrada en su caja.
            let f = &self.frames[i];
            let mut cut = clip_px;
            if let Some((top, bottom)) = self.band(i) {
                cut[1] = cut[1].max(top as i32);
                cut[3] = cut[3].min(bottom as i32);
                if cut[1] >= cut[3] {
                    continue;
                }
            }
            let x = (f.x + (f.w - img.w as f32) / 2.0).round() as i32;
            let y = (f.y + (f.h - img.h as f32) / 2.0).round() as i32;
            let mut own = self
                .image_tint(self.inks[i], img)
                .map(|(rgb, a)| crate::image::tint(img, rgb, a));
            if icons && !self.enabled[i] {
                own = Some(crate::image::fade(
                    own.as_deref().unwrap_or(&img.px),
                    BUTTON_OFF,
                ));
            }
            crate::image::blend(
                dst,
                self.c.size.cx as usize,
                x,
                y,
                own.as_deref().unwrap_or(&img.px),
                img.w,
                cut,
            );
        }
    }

    /// La línea de los últimos valores, con el área de debajo rellena del
    /// mismo color, más tenue. El más nuevo, a la derecha.
    fn draw_sparkline(
        &self,
        gfx: &Gfx,
        f: &Frame,
        series: &VecDeque<f32>,
        points: usize,
        percent: bool,
        brush: &ID2D1SolidColorBrush,
    ) -> Result<()> {
        let stroke = gfx.px(SPARK_STROKE);
        let pad = (stroke / 2.0).ceil() + 1.0;
        let area = [f.x + pad, f.y + pad, f.x + f.w - pad, f.y + f.h - pad];
        let runs = spark_runs(series, points, percent, area);
        if runs.is_empty() {
            return Ok(());
        }
        let v = |(x, y): (f32, f32)| Vector2 { x, y };
        unsafe {
            let line = gfx.d2d.CreatePathGeometry()?;
            let fill = gfx.d2d.CreatePathGeometry()?;
            let (ls, fs) = (line.Open()?, fill.Open()?);
            for run in &runs {
                let (first, last) = (run[0], run[run.len() - 1]);
                ls.BeginFigure(v(first), D2D1_FIGURE_BEGIN_HOLLOW);
                fs.BeginFigure(v((first.0, area[3])), D2D1_FIGURE_BEGIN_FILLED);
                for &p in run {
                    fs.AddLine(v(p));
                }
                for &p in &run[1..] {
                    ls.AddLine(v(p));
                }
                fs.AddLine(v((last.0, area[3])));
                ls.EndFigure(D2D1_FIGURE_END_OPEN);
                fs.EndFigure(D2D1_FIGURE_END_CLOSED);
            }
            ls.Close()?;
            fs.Close()?;
            let rt = &self.c.t.rt;
            brush.SetOpacity(SPARK_FILL);
            rt.FillGeometry(&fill, brush, None);
            brush.SetOpacity(1.0);
            rt.DrawGeometry(&line, brush, stroke, &gfx.round);
        }
        Ok(())
    }

    /// Una fila con los días de la semana y debajo el mes, en 7 columnas;
    /// hoy, sobre un círculo del color de Harusaka (o el de su `color`).
    fn draw_calendar(&self, gfx: &Gfx, f: &Frame, m: &Month, ink: Ink) -> Result<()> {
        let rt = &self.c.t.rt;
        let (cw, rh) = (f.w / 7.0, gfx.px(CAL_ROW));
        let cell = |pos: usize| (f.x + (pos % 7) as f32 * cw, f.y + (pos / 7) as f32 * rh);
        let low = CAP_LOW * STYLES[Style::Body as usize].size * gfx.scale;
        let text = |s: &str, style: Style, (x, y): (f32, f32)| -> Result<()> {
            let wide: Vec<u16> = s.encode_utf16().collect();
            unsafe {
                let l = gfx
                    .dw
                    .CreateTextLayout(&wide, &gfx.formats[style as usize], cw, rh)?;
                l.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                l.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                rt.DrawTextLayout(
                    Vector2 { x, y: y - low },
                    &l,
                    self.text_brush(Ink::Default, style),
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                );
            }
            Ok(())
        };
        for (c, name) in m.names.iter().enumerate() {
            text(name, Style::Caption, cell(c))?;
        }
        for d in 1..=m.days {
            let at = cell(7 + usize::from(m.offset + d - 1));
            if d == m.today {
                let r = (cw.min(rh) / 2.0 - gfx.px(1.0)).max(1.0);
                let center = Vector2 {
                    x: at.0 + cw / 2.0,
                    y: at.1 + rh / 2.0,
                };
                unsafe {
                    rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: center,
                            radiusX: r,
                            radiusY: r,
                        },
                        self.shape_brush(ink),
                    );
                }
            }
            text(&d.to_string(), Style::Body, at)?;
        }
        Ok(())
    }

    /// Al pasar el ratón por la nota se aclara un poco: se puede pulsar.
    fn draw_note_hover(&self, gfx: &Gfx, f: &Frame) {
        let [left, top, right, bottom] = self.note_box(f).0;
        let r = NOTE_RADIUS * gfx.scale;
        let area = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left,
                top,
                right,
                bottom,
            },
            radiusX: r,
            radiusY: r,
        };
        let track = &self.c.t.track;
        unsafe {
            track.SetOpacity(0.45);
            self.c.t.rt.FillRoundedRectangle(&area, track);
            track.SetOpacity(1.0);
        }
    }

    /// El círculo de un botón: al pasar el ratón se aclara y, al pulsarlo,
    /// algo menos. En reposo, solo el icono (que se compone después).
    fn draw_button(&self, i: usize, f: &Frame) {
        if !self.enabled[i] || self.hover != Some(i) {
            return;
        }
        let o = match self.pressed {
            None => 1.0,
            Some((p, ..)) if p == i => 0.5,
            Some(_) => return,
        };
        let r = f.w / 2.0;
        let circle = D2D1_ELLIPSE {
            point: Vector2 {
                x: f.x + r,
                y: f.y + r,
            },
            radiusX: r,
            radiusY: r,
        };
        let track = &self.c.t.track;
        unsafe {
            track.SetOpacity(o);
            self.c.t.rt.FillEllipse(&circle, track);
            track.SetOpacity(1.0);
        }
    }

    fn draw_bar(&self, gfx: &Gfx, f: &Frame, v: f32, fill_brush: &ID2D1SolidColorBrush) {
        let h = gfx.px(BAR_H);
        let top = f.y + gfx.px(BAR_PAD);
        let pill = |w: f32| D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: f.x,
                top,
                right: f.x + w,
                bottom: top + h,
            },
            radiusX: h.min(w) / 2.0,
            radiusY: h / 2.0,
        };
        let fill = bar_fill(f.w, v);
        unsafe {
            self.c
                .t
                .rt
                .FillRoundedRectangle(&pill(f.w), &self.c.t.track);
            if fill > 0.0 {
                self.c.t.rt.FillRoundedRectangle(&pill(fill), fill_brush);
            }
        }
    }

    fn draw_ring(
        &self,
        gfx: &Gfx,
        f: &Frame,
        v: f32,
        fill_brush: &ID2D1SolidColorBrush,
    ) -> Result<()> {
        let stroke = gfx.px(RING_STROKE);
        let r = (f.w - stroke) / 2.0;
        let (cx, cy) = (f.x + f.w / 2.0, f.y + f.h / 2.0);
        let circle = D2D1_ELLIPSE {
            point: Vector2 { x: cx, y: cy },
            radiusX: r,
            radiusY: r,
        };
        unsafe {
            self.c
                .t
                .rt
                .DrawEllipse(&circle, &self.c.t.track, stroke, None);
            match ring_arc(v) {
                Arc::None => {}
                Arc::Full => self.c.t.rt.DrawEllipse(&circle, fill_brush, stroke, None),
                Arc::Part { sin, cos, large } => {
                    let path = gfx.d2d.CreatePathGeometry()?;
                    let sink = path.Open()?;
                    sink.BeginFigure(Vector2 { x: cx, y: cy - r }, D2D1_FIGURE_BEGIN_HOLLOW);
                    sink.AddArc(&D2D1_ARC_SEGMENT {
                        point: Vector2 {
                            x: cx + r * sin,
                            y: cy - r * cos,
                        },
                        size: D2D_SIZE_F {
                            width: r,
                            height: r,
                        },
                        rotationAngle: 0.0,
                        sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                        arcSize: if large {
                            D2D1_ARC_SIZE_LARGE
                        } else {
                            D2D1_ARC_SIZE_SMALL
                        },
                    });
                    sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    sink.Close()?;
                    self.c
                        .t
                        .rt
                        .DrawGeometry(&path, fill_brush, stroke, &gfx.round);
                }
            }
        }
        Ok(())
    }
}

/// Cobertura (0–1) del píxel (`x`, `y`) por el panel: el rectángulo
/// redondeado de radio `r` metido medio píxel hacia dentro en una ventana de
/// `w` × `h`, como la geometría que dibuja Direct2D. Suavizado de 1 px.
fn panel_cover(x: u32, y: u32, w: f32, h: f32, r: f32) -> f32 {
    let (hw, hh) = ((w - 1.0) / 2.0, (h - 1.0) / 2.0);
    let r = r.min(hw).min(hh).max(0.0);
    // Distancia con signo al borde (negativa dentro).
    let qx = (x as f32 + 0.5 - w / 2.0).abs() - (hw - r);
    let qy = (y as f32 + 0.5 - h / 2.0).abs() - (hh - r);
    let outside = qx.max(0.0).hypot(qy.max(0.0));
    let d = outside + qx.max(qy).min(0.0) - r;
    (0.5 - d).clamp(0.0, 1.0)
}

/// Acota un valor en ejecución a 0–100 (NaN, sin dato, cuenta como 0).
fn clamp_pct(v: f32) -> f32 {
    if v.is_nan() { 0.0 } else { v.clamp(0.0, 100.0) }
}

/// Ancho en píxeles enteros del relleno de una barra de ancho `w`.
fn bar_fill(w: f32, v: f32) -> f32 {
    (w * clamp_pct(v) / 100.0).round()
}

/// Arco de un anillo, que empieza arriba y avanza en sentido horario.
#[derive(Debug, PartialEq)]
enum Arc {
    None,
    Full,
    /// Punto final como seno y coseno del ángulo recorrido; `large` si pasa
    /// de media vuelta.
    Part {
        sin: f32,
        cos: f32,
        large: bool,
    },
}

fn ring_arc(v: f32) -> Arc {
    // Por debajo de una décima de punto el arco no se distingue de 0 o 100.
    if v.is_nan() || v < 0.1 {
        return Arc::None;
    }
    if v > 99.9 {
        return Arc::Full;
    }
    let a = v / 100.0 * std::f32::consts::TAU;
    Arc::Part {
        sin: a.sin(),
        cos: a.cos(),
        large: v > 50.0,
    }
}

fn union(a: Option<D2D_RECT_F>, b: D2D_RECT_F) -> D2D_RECT_F {
    match a {
        None => b,
        Some(a) => D2D_RECT_F {
            left: a.left.min(b.left),
            top: a.top.min(b.top),
            right: a.right.max(b.right),
            bottom: a.bottom.max(b.bottom),
        },
    }
}

fn to_rect(r: D2D_RECT_F) -> RECT {
    RECT {
        left: r.left as i32,
        top: r.top as i32,
        right: r.right as i32,
        bottom: r.bottom as i32,
    }
}

fn intersects(a: &D2D_RECT_F, b: &D2D_RECT_F) -> bool {
    a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Una nota se recorre por líneas enteras, hasta ver la última.
    #[test]
    fn note_scrolls_by_whole_lines() {
        let ends = [20.0, 40.0, 60.0, 80.0, 100.0];
        assert_eq!(note_over(&ends, 100.0), 0.0);
        assert_eq!(note_over(&[], 50.0), 0.0);
        // En 50 px caben dos líneas y media: se para con las dos últimas.
        assert_eq!(note_over(&ends, 50.0), 60.0);
        assert_eq!(note_window(&ends, 50.0, 0.0), (0.0, 40.0));
        assert_eq!(note_window(&ends, 50.0, 25.0), (20.0, 60.0));
        assert_eq!(note_window(&ends, 50.0, 60.0), (60.0, 100.0));
        // Líneas más altas que la nota: se ven cortadas, sin fallar.
        assert_eq!(note_over(&ends, 10.0), 80.0);
        assert_eq!(note_over(&[30.0], 10.0), 0.0);
        assert_eq!(note_window(&[30.0], 10.0, 0.0), (0.0, 10.0));
        assert_eq!(note_window(&[], 10.0, 0.0), (0.0, 10.0));
    }

    /// El ajuste `fondo` rebaja el panel y nunca el contenido; a 0, el panel
    /// guarda un alfa mínimo para seguir recibiendo clics.
    #[test]
    fn panel_opacity_keeps_content() {
        let src = include_str!("../examples/clock/widget.json");
        let widget = crate::widget::load(src).unwrap();
        let gfx = Gfx::new(1.0).unwrap();
        let size = SIZE { cx: 260, cy: 120 };
        let alpha = |opacity: u8| -> (u32, u32) {
            let face = Face {
                opacity,
                ..Face::default()
            };
            unsafe {
                let hwnd = CreateWindowExW(
                    WS_EX_LAYERED | WS_EX_TOOLWINDOW,
                    w!("STATIC"),
                    None,
                    WS_POPUP,
                    0,
                    0,
                    size.cx,
                    size.cy,
                    None,
                    None,
                    None,
                    None,
                )
                .unwrap();
                let mut view =
                    View::new(&gfx, hwnd, &widget, size, POINT::default(), None, face).unwrap();
                view.set_text(&gfx, 2, Style::Display, "88:88").unwrap();
                view.update(&gfx, &widget, &[], true).unwrap();
                let px = std::slice::from_raw_parts(view.c.bits, (size.cx * size.cy) as usize);
                // Un punto del panel lejos del texto, y el píxel más opaco
                // (el del texto, que es blanco).
                let panel = px[(size.cy / 2 * size.cx + 6) as usize] >> 24;
                let content = px.iter().map(|p| p >> 24).max().unwrap();
                drop(view);
                let _ = DestroyWindow(hwnd);
                (panel, content)
            }
        };
        // El panel: el 62 % del tinte por el ajuste. El texto, entero en los
        // tres (sobre el panel suma un poco de su alfa).
        for (o, panel) in [(100, 158), (50, 79), (0, 2)] {
            let (p, text) = alpha(o);
            assert_eq!(p, panel, "panel con {o}");
            assert!(text >= 240, "texto con {o}: {text}");
        }
        assert_eq!(panel_opacity(255), 1.0);
    }

    /// El calendario marca hoy con un círculo del color de Harusaka, y cabe
    /// en su widget de ejemplo con el mes más largo (6 semanas).
    #[test]
    fn calendar_marks_today() {
        let widget = crate::widget::load(include_str!("../examples/calendar/widget.json")).unwrap();
        let gfx = Gfx::new(1.0).unwrap();
        let size = SIZE { cx: 260, cy: 250 };
        unsafe {
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW,
                w!("STATIC"),
                None,
                WS_POPUP,
                0,
                0,
                size.cx,
                size.cy,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let mut view = View::new(
                &gfx,
                hwnd,
                &widget,
                size,
                POINT::default(),
                None,
                Face::default(),
            )
            .unwrap();
            let cal = widget
                .nodes
                .iter()
                .position(|n| matches!(n, Node::Calendar { .. }))
                .unwrap();
            // Agosto de 2026: empieza en sábado y ocupa 6 semanas si la
            // semana empieza en lunes (5 si empieza en domingo).
            assert!(view.set_calendar(cal, Some((2026, 8, 31))));
            assert!(!view.set_calendar(cal, Some((2026, 8, 31))), "sin cambios");
            view.update(&gfx, &widget, &[], true).unwrap();
            let f = view.frames[cal];
            assert!(f.y >= 0.0 && f.y + f.h <= size.cy as f32, "{f:?}");
            let px = std::slice::from_raw_parts(view.c.bits, (size.cx * size.cy) as usize);
            let accent = px
                .iter()
                .filter(|p| *p & 0xFF_FFFF == DEFAULT_ACCENT)
                .count();
            assert!(accent > 100, "{accent} píxeles del color de Harusaka");
            drop(view);
            let _ = DestroyWindow(hwnd);
        }
    }

    /// Los puntos de una gráfica: el último en el borde derecho, la escala
    /// fija (porcentajes) o hasta el mayor valor, y un NaN corta la línea.
    #[test]
    fn sparkline_points() {
        let s = |v: &[f32]| v.iter().copied().collect::<VecDeque<f32>>();
        let area = [0.0, 0.0, 100.0, 50.0];
        // 3 de 5 puntos: empiezan en el tercer hueco.
        let runs = spark_runs(&s(&[0.0, 50.0, 100.0]), 5, true, area);
        assert_eq!(runs, vec![vec![(50.0, 50.0), (75.0, 25.0), (100.0, 0.0)]]);
        // Sin porcentaje: de 0 al mayor (200).
        let runs = spark_runs(&s(&[100.0, 200.0]), 2, false, area);
        assert_eq!(runs, vec![vec![(0.0, 25.0), (100.0, 0.0)]]);
        // Un NaN corta; un punto suelto no se dibuja.
        let runs = spark_runs(&s(&[10.0, 20.0, f32::NAN, 30.0]), 4, true, area);
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].len(), 2);
        assert!(spark_runs(&s(&[]), 30, true, area).is_empty());
        // Fuera de escala se acota.
        let runs = spark_runs(&s(&[-5.0, 150.0]), 2, true, area);
        assert_eq!(runs, vec![vec![(0.0, 50.0), (100.0, 0.0)]]);
    }

    /// Un botón solo cuenta si se puede pulsar y dentro de su círculo; al
    /// pasar el ratón se aclara, y al salir queda como estaba.
    #[test]
    fn button_states() {
        let src = r#"{"format":1,"id":"dev.prueba.boton","name":"B","version":"1.0.0",
            "size":{"w":100,"h":80},"data":{"m":{"provider":"media"}},
            "ui":{"type":"row","children":[{"type":"button","icon":"assets/a.png","do":"media.next","size":40}]}}"#;
        let widget = crate::widget::load(src).unwrap();
        let gfx = Gfx::new(1.0).unwrap();
        let size = SIZE { cx: 100, cy: 80 };
        unsafe {
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW,
                w!("STATIC"),
                None,
                WS_POPUP,
                0,
                0,
                size.cx,
                size.cy,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let mut view = View::new(
                &gfx,
                hwnd,
                &widget,
                size,
                POINT::default(),
                None,
                Face::default(),
            )
            .unwrap();
            view.update(&gfx, &widget, &[], true).unwrap();
            // La caja: de (16, 20) a (56, 60).
            assert_eq!(view.button_at(&widget, 36, 40), None, "no se puede pulsar");
            assert!(view.set_enabled(1, true));
            assert!(!view.set_enabled(1, true));
            assert_eq!(view.button_at(&widget, 36, 40), Some(1));
            assert_eq!(view.button_at(&widget, 17, 21), None, "esquina");
            assert_eq!(view.button_at(&widget, 80, 40), None);

            let mut look = |hover, pressed| {
                let ch = view.set_pointer(hover, pressed);
                view.update(&gfx, &widget, &ch, false).unwrap();
                let px = std::slice::from_raw_parts(view.c.bits, (size.cx * size.cy) as usize);
                (ch.is_empty(), px[(40 * size.cx + 36) as usize] >> 24)
            };
            let (_, rest) = look(None, None);
            let (_, over) = look(Some(1), None);
            let (_, down) = look(Some(1), Some((1, 36, 40)));
            assert!(rest < down && down < over, "{rest} {down} {over}");
            assert_eq!(look(Some(1), Some((1, 36, 40))), (true, down));
            assert_eq!(look(None, None), (false, rest));
            drop(view);
            let _ = DestroyWindow(hwnd);
        }
    }

    /// El panel claro: el tinte claro, el texto oscuro, y el color de Harusaka
    /// siempre legible.
    #[test]
    fn light_panel() {
        let widget = crate::widget::load(include_str!("../examples/clock/widget.json")).unwrap();
        let gfx = Gfx::new(1.0).unwrap();
        let size = SIZE { cx: 260, cy: 120 };
        unsafe {
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW,
                w!("STATIC"),
                None,
                WS_POPUP,
                0,
                0,
                size.cx,
                size.cy,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let dark = Face::default();
            let light = Face {
                light: true,
                ..dark
            };
            let mut view =
                View::new(&gfx, hwnd, &widget, size, POINT::default(), None, dark).unwrap();
            view.set_text(&gfx, 2, Style::Display, "88:88").unwrap();
            // El tinte del panel, y cuántos píxeles tienen texto oscuro.
            let look = |view: &mut View| {
                view.update(&gfx, &widget, &[], true).unwrap();
                let px = std::slice::from_raw_parts(view.c.bits, (size.cx * size.cy) as usize);
                let dark = |p: &&u32| **p >> 24 > 240 && (**p & 0xFF) < 0x40;
                (
                    px[(size.cy / 2 * size.cx + 6) as usize] & 0xFF,
                    px.iter().filter(dark).count(),
                )
            };
            let before = look(&mut view);
            assert!(before.0 < 40 && before.1 == 0, "{before:?}");
            assert!(view.set_face(light, None));
            assert!(!view.set_face(light, None), "sin cambios");
            let (bg, text) = look(&mut view);
            assert!(bg > 180 && text > 300, "{bg} {text}");
            assert!(view.set_face(dark, None));
            assert_eq!(look(&mut view), before);
            // Un color liso tapa del todo y elige el texto que se lee.
            let mut solid = dark;
            solid.set_solid(0xF6D3DF, None);
            assert!(view.set_face(solid, None));
            let (bg, text) = look(&mut view);
            assert!(bg == 0xDF && text > 300, "{bg:x} {text}");
            let middle = (size.cy / 2 * size.cx + 6) as usize;
            assert_eq!(*view.c.bits.add(middle) >> 24, 255);
            // Un degradado empieza y acaba donde dice.
            for (toward, from, to) in [
                (Toward::Side(0, 1), (0.5, 0.03), (0.5, 0.97)),
                (Toward::Side(0, -1), (0.5, 0.97), (0.5, 0.03)),
                (Toward::Side(1, 0), (0.02, 0.5), (0.98, 0.5)),
                (Toward::Side(-1, 0), (0.98, 0.5), (0.02, 0.5)),
                (Toward::Side(1, 1), (0.04, 0.06), (0.96, 0.94)),
                (Toward::Side(-1, -1), (0.96, 0.94), (0.04, 0.06)),
                (Toward::Side(-1, 1), (0.96, 0.06), (0.04, 0.94)),
                (Toward::Side(1, -1), (0.04, 0.94), (0.96, 0.06)),
                (Toward::Out, (0.5, 0.5), (0.04, 0.06)),
                (Toward::In, (0.96, 0.94), (0.5, 0.5)),
            ] {
                let mut face = dark;
                face.set_solid(
                    0x102030,
                    Some(crate::desk::Fade {
                        to: 0x104070,
                        toward,
                    }),
                );
                assert!(view.set_face(face, None));
                // Solo el panel, sin el texto.
                let clip = D2D_RECT_F {
                    left: 0.0,
                    top: 0.0,
                    right: size.cx as f32,
                    bottom: size.cy as f32,
                };
                let texts = std::mem::take(&mut view.texts);
                view.texts = texts.iter().map(|_| None).collect();
                view.compose(&gfx, &widget, clip).unwrap();
                view.texts = texts;
                let blue = |(x, y): (f32, f32)| {
                    let at = (y * size.cy as f32) as i32 * size.cx + (x * size.cx as f32) as i32;
                    (*view.c.bits.add(at as usize) & 0xFF) as i32
                };
                let (a, b) = (blue(from), blue(to));
                assert!(
                    (a - 0x30).abs() < 8 && (b - 0x70).abs() < 8,
                    "{toward:?} {a} {b}"
                );
            }
            assert!(view.set_face(dark, None));
            assert_eq!(look(&mut view), before);
            drop(view);
            let _ = DestroyWindow(hwnd);
            assert_eq!(accent_on(dark), accent_rgb());
            assert!(luminance(accent_on(light)) <= 0.18);
        }
        assert!(luminance(0xFFFFFF) > 0.99 && luminance(0) == 0.0);
    }

    /// Sobre cualquier color liso se leen el texto, el texto tenue, el color
    /// de Harusaka y los colores con nombre.
    #[test]
    fn solid_panels_stay_legible() {
        let steps = [0u32, 0x33, 0x66, 0x80, 0x99, 0xCC, 0xFF];
        for r in steps {
            for g in steps {
                for b in steps {
                    let bg = r << 16 | g << 8 | b;
                    let mut face = Face::default();
                    face.set_solid(bg, None);
                    assert_eq!(panel_ends(face), Some([bg; 2]));
                    assert_legible(face);
                }
            }
        }
        // Donde ya se lee, el color de Harusaka no cambia.
        assert_eq!(legible(DEFAULT_ACCENT, [0x1B1D22; 3]), DEFAULT_ACCENT);
    }

    fn assert_legible(face: Face) {
        let ink = if face.light { INK_DARK } else { INK_LIGHT };
        let muted = muted_on(shades(face).unwrap());
        for bg in along(panel_ends(face).unwrap()) {
            assert!(contrast(ink, bg) >= 4.0, "{face:?} {bg:06X}");
            assert!(
                muted == ink || contrast(muted, bg) >= MIN_TEXT,
                "{face:?} {bg:06X}"
            );
            assert!(
                contrast(accent_on(face), bg) >= MIN_SHAPE,
                "{face:?} {bg:06X}"
            );
            for c in theme(face).status {
                assert!(contrast(to_rgb(c), bg) >= MIN_SHAPE, "{face:?} {bg:06X}");
            }
        }
    }

    /// Lo mismo en cualquier punto de cualquier degradado.
    #[test]
    fn fades_stay_legible() {
        let steps = [0u32, 0x55, 0x80, 0xAA, 0xFF];
        let all: Vec<u32> = (0..125usize)
            .map(|k| steps[k / 25] << 16 | steps[k / 5 % 5] << 8 | steps[k % 5])
            .collect();
        // Son 15.625: repartidos entre hilos.
        std::thread::scope(|t| {
            for part in all.chunks(16) {
                let all = &all;
                t.spawn(move || {
                    for (&a, &to) in part.iter().flat_map(|a| all.iter().map(move |b| (a, b))) {
                        let mut face = Face::default();
                        let toward = Toward::Out;
                        face.set_solid(a, Some(crate::desk::Fade { to, toward }));
                        assert_legible(face);
                    }
                });
            }
        });
        // Donde ya se lee, los colores no cambian; donde no, se acercan.
        assert_eq!(fade_ends(0x1F2A44, 0x4A2B57), [0x1F2A44, 0x4A2B57]);
        let [a, b] = fade_ends(0x000000, 0xFFFFFF);
        assert!(contrast(a, b) > 3.5, "{a:06X} {b:06X}");
        assert!([a, b] != [0x000000, 0xFFFFFF]);
        assert_eq!(fade_ends(0xFFFFFF, 0x000000), [b, a]);
    }

    /// Una nota larga se recorre hasta su última línea, siempre por líneas
    /// enteras, y un clic en ella cuenta como en un botón.
    #[test]
    fn long_notes_scroll() {
        let widget = crate::widget::load(include_str!("../examples/notes/widget.json")).unwrap();
        let note = widget
            .nodes
            .iter()
            .position(|n| matches!(n, Node::Note { .. }))
            .unwrap();
        for scale in [1.0, 1.5] {
            let gfx = Gfx::new(scale).unwrap();
            let size = SIZE {
                cx: (widget.w * scale) as i32,
                cy: (widget.h * scale) as i32,
            };
            unsafe {
                let hwnd = CreateWindowExW(
                    WS_EX_LAYERED | WS_EX_TOOLWINDOW,
                    w!("STATIC"),
                    None,
                    WS_POPUP,
                    0,
                    0,
                    size.cx,
                    size.cy,
                    None,
                    None,
                    None,
                    None,
                )
                .unwrap();
                let face = Face::default();
                let mut v =
                    View::new(&gfx, hwnd, &widget, size, POINT::default(), None, face).unwrap();
                let long = "Lista\n".to_owned() + &"palabras 🙂 y más ".repeat(400);
                for text in [
                    "",
                    long.as_str(),
                    "Pan",
                    &"x".repeat(9000),
                    &"\n".repeat(500),
                ] {
                    v.set_note(&gfx, note, text, "Ayuda", 166.0).unwrap();
                    assert!(!v.set_note(&gfx, note, text, "Ayuda", 166.0).unwrap());
                    v.update(&gfx, &widget, &[], true).unwrap();
                    let at = |v: &View| v.scroll_at(&widget, size.cx / 2, size.cy / 2);
                    assert_eq!(at(&v), (text.len() > 600).then_some(note));
                    let h = v.frames[note].h;
                    // Muesca a muesca, sin partir líneas, hasta el final.
                    let mut to = 0.0;
                    while v.scroll_by(note, 60.0) {
                        v.update(&gfx, &widget, &[note], false).unwrap();
                        let ends = &v.texts[note].as_ref().unwrap().lines;
                        let from = -v.frames[note].ty;
                        let seen = note_window(ends, h, from);
                        assert!(from == 0.0 || ends.contains(&from));
                        assert!(seen.1 - from <= h + 0.5 && seen.1 >= to);
                        to = seen.1;
                    }
                    let ends = &v.texts[note].as_ref().unwrap().lines;
                    assert_eq!(to > 0.0, text.len() > 600);
                    assert!(to == 0.0 || to == *ends.last().unwrap());
                    // Una nota más corta después no se queda recorrida.
                }
                v.update(&gfx, &widget, &[], true).unwrap();
                let f = v.frames[note];
                assert!(f.y + f.h <= size.cy as f32, "cabe en el widget: {f:?}");
                let mid = size.cx / 2;
                assert_eq!(v.button_at(&widget, mid, size.cy / 2), Some(note));
                assert_eq!(v.button_at(&widget, mid, 4), None);
                drop(v);
                let _ = DestroyWindow(hwnd);
            }
        }
    }

    /// Una barra con `color` se rellena con ese color, y sin él, con el
    /// color de Harusaka.
    #[test]
    fn named_colors() {
        let src = r#"{"format":1,"id":"dev.prueba.colores","name":"Colores","version":"1.0.0",
            "size":{"w":200,"h":40},"ui":{"type":"column","children":[{"type":"bar","value":100}]}}"#;
        let widget = crate::widget::load(src).unwrap();
        let gfx = Gfx::new(1.0).unwrap();
        let size = SIZE { cx: 200, cy: 40 };
        let fill = |ink: Ink| -> u32 {
            unsafe {
                let hwnd = CreateWindowExW(
                    WS_EX_LAYERED | WS_EX_TOOLWINDOW,
                    w!("STATIC"),
                    None,
                    WS_POPUP,
                    0,
                    0,
                    size.cx,
                    size.cy,
                    None,
                    None,
                    None,
                    None,
                )
                .unwrap();
                let mut view = View::new(
                    &gfx,
                    hwnd,
                    &widget,
                    size,
                    POINT::default(),
                    None,
                    Face::default(),
                )
                .unwrap();
                view.set_value(1, 100.0);
                view.set_ink(1, ink);
                view.update(&gfx, &widget, &[], true).unwrap();
                let px = std::slice::from_raw_parts(view.c.bits, (size.cx * size.cy) as usize);
                // El centro de la barra: la fila más opaca de la columna del medio.
                let mid = (0..size.cy as usize)
                    .map(|y| px[y * size.cx as usize + size.cx as usize / 2])
                    .max_by_key(|p| p >> 24)
                    .unwrap();
                drop(view);
                let _ = DestroyWindow(hwnd);
                mid & 0xFF_FFFF
            }
        };
        assert_eq!(fill(Ink::Default), DEFAULT_ACCENT);
        assert_eq!(fill(Ink::Accent), DEFAULT_ACCENT);
        assert_eq!(fill(Ink::Bad), 0xF2665E);
        assert_eq!(fill(Ink::Good), 0x4FC9A4);
        assert_eq!(fill(Ink::Warn), 0xE9B44C);
    }

    #[test]
    fn bar_widths() {
        assert_eq!(bar_fill(228.0, 0.0), 0.0);
        assert_eq!(bar_fill(228.0, 50.0), 114.0);
        assert_eq!(bar_fill(228.0, 100.0), 228.0);
        assert_eq!(bar_fill(228.0, 33.0), 75.0); // 75,24
        // Fuera de rango se acota.
        assert_eq!(bar_fill(228.0, 140.0), 228.0);
        assert_eq!(bar_fill(228.0, -5.0), 0.0);
    }

    #[test]
    fn ring_arcs() {
        assert_eq!(ring_arc(0.0), Arc::None);
        assert_eq!(ring_arc(f32::NAN), Arc::None);
        assert_eq!(ring_arc(100.0), Arc::Full);
        let close = |a: Arc, s: f32, c: f32, l: bool| match a {
            Arc::Part { sin, cos, large } => {
                (sin - s).abs() < 1e-5 && (cos - c).abs() < 1e-5 && large == l
            }
            _ => false,
        };
        // Un cuarto: a las 3; la mitad: abajo; tres cuartos: a las 9.
        assert!(close(ring_arc(25.0), 1.0, 0.0, false));
        assert!(close(ring_arc(50.0), 0.0, -1.0, false));
        assert!(close(ring_arc(75.0), -1.0, 0.0, true));
        assert!(matches!(ring_arc(50.1), Arc::Part { large: true, .. }));
    }

    #[test]
    fn panel_coverage() {
        let c = |x, y| panel_cover(x, y, 260.0, 120.0, 14.0);
        // Dentro, entero; en el borde de 1 px, a medias (el panel empieza
        // medio píxel hacia dentro); en la esquina redondeada, nada.
        assert_eq!(c(130, 60), 1.0);
        assert_eq!(c(1, 60), 1.0);
        assert_eq!(c(0, 60), 0.5);
        assert_eq!(c(259, 60), 0.5);
        assert_eq!(c(130, 0), 0.5);
        assert_eq!(c(0, 0), 0.0);
        assert_eq!(c(1, 1), 0.0);
        // A lo largo de la diagonal de la esquina, crece hacia dentro.
        assert!(c(3, 3) < c(4, 4) && c(4, 4) <= c(6, 6) && c(6, 6) == 1.0);
        // Simétrico.
        assert_eq!(c(3, 5), c(256, 114));
    }

    #[test]
    fn runtime_values_are_clamped() {
        assert_eq!(clamp_pct(42.0), 42.0);
        assert_eq!(clamp_pct(120.0), 100.0);
        assert_eq!(clamp_pct(-3.0), 0.0);
        assert_eq!(clamp_pct(f32::NAN), 0.0);
    }

    /// En una cuadrícula, el texto se acota a su celda; en una fila, no.
    #[test]
    fn grid_text_fits_its_cell() {
        let src = r#"{"format":1,"id":"a.b.c","name":"X","version":"1.0.0",
            "size":{"w":300,"h":100},"ui":{"type":"column","children":[
              {"type":"text","value":"a"},
              {"type":"grid","columns":3,"align":"start","children":[
                {"type":"text","value":"b"},
                {"type":"column","children":[{"type":"text","value":"c"}]},
                {"type":"row","children":[{"type":"text","value":"d"}]}]}]}}"#;
        let w = crate::widget::load(src).unwrap();
        let got: Vec<f32> = w
            .nodes
            .iter()
            .zip(text_widths(&w, 270.0, 8.0, 1.0))
            .filter(|(n, _)| matches!(n, Node::Text { .. }))
            .map(|(_, w)| w)
            .collect();
        assert_eq!(got, [270.0, 82.0, 82.0, 270.0]);

        // Colocadas a mano: hasta el borde, o lo que diga `w`.
        let src = r#"{"format":1,"id":"a.b.c","name":"X","version":"1.0.0",
            "size":{"w":300,"h":100},"ui":{"type":"free","children":[
              {"type":"text","value":"a","x":"center"},
              {"type":"text","value":"b","x":200},
              {"type":"bar","value":1,"x":5,"w":80}]}}"#;
        let w = crate::widget::load(src).unwrap();
        assert_eq!(text_widths(&w, 540.0, 8.0, 2.0)[1..], [540.0, 200.0, 160.0]);
    }
}
