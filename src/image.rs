//! Imágenes de los widgets (`image`, ver `docs/hwidget-v1.md` §3): PNG de la
//! carpeta `assets/` del widget.
//!
//! - Las lee el crate `png` (biblioteca probada, Rust puro): vienen de
//!   terceros. Con límites antes de decodificar: 1 MB de archivo y 512 × 512
//!   píxeles, para que una imagen no dispare la memoria del residente.
//! - Se reducen al tamaño final nada más leerlas (media por área, con el alfa
//!   premultiplicado) y solo se guarda ese resultado: unos 9 KB para 48 × 48.
//! - Se componen a mano en la DIB de la ventana, como los iconos del buscador:
//!   pintar bitmaps con Direct2D por software cuesta ~1,7 MB (ver `CLAUDE.md`).
//! - Un PNG animado (APNG; Studio convierte los GIF) se guarda como fotogramas
//!   ya reducidos ([`Anim`]), con un tope de memoria por imagen y otro para
//!   todas: si no caben, se quitan fotogramas, y si no queda sitio, la imagen
//!   se queda quieta en el primero.

use std::cell::Cell;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

/// Peso máximo del archivo.
pub const MAX_FILE: u64 = 1024 * 1024;
/// Lado máximo de la imagen, en píxeles.
pub const MAX_SIDE: u32 = 512;
/// Lado y fotogramas máximos de un PNG animado: se leen todos al cargar.
pub const MAX_ANIM_SIDE: u32 = 256;
pub const MAX_FRAMES: u32 = 120;
/// Lo que dura un fotograma, como poco: 25 por segundo.
const MIN_FRAME_MS: u32 = 40;
/// Lo que dura uno que no lo dice, como en los navegadores.
const NO_DELAY_MS: u32 = 100;
/// Lo que ocupan los fotogramas de una imagen y los de todas, como mucho.
const ANIM_BYTES: usize = 8 * 1024 * 1024;
const ALL_ANIM_BYTES: usize = 12 * 1024 * 1024;

/// Leer los fotogramas de las imágenes animadas. Solo lo enciende el
/// residente, si el usuario no las quiere quietas; los procesos hijo dibujan
/// el primero.
pub static ANIMATE: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// Lo que ocupan ahora los fotogramas de todas las imágenes.
    static ANIM_USED: Cell<usize> = const { Cell::new(0) };
}

/// Píxeles BGRA premultiplicados (`0xAARRGGBB`), de arriba abajo.
#[derive(Debug, PartialEq)]
pub struct Image {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u32>,
}

impl Image {
    fn empty() -> Self {
        Self {
            w: 0,
            h: 0,
            px: Vec::new(),
        }
    }
}

/// Los fotogramas de una imagen animada. El que se ve está fuera, en su
/// [`Image`]: su hueco aquí está vacío.
#[derive(Debug)]
pub struct Anim {
    frames: Vec<Image>,
    ms: Vec<u32>,
    at: usize,
    /// Cuándo toca el siguiente (`GetTickCount64`); 0, aún sin empezar.
    due: u64,
    bytes: usize,
}

impl Anim {
    /// Separa el primer fotograma. `None` si solo hay uno: no se mueve.
    fn new(mut frames: Vec<Image>, ms: Vec<u32>) -> (Image, Option<Self>) {
        let first = std::mem::replace(&mut frames[0], Image::empty());
        if frames.len() < 2 {
            return (first, None);
        }
        let bytes = frames.len() * first.px.len() * 4;
        ANIM_USED.set(ANIM_USED.get() + bytes);
        let anim = Self {
            frames,
            ms,
            at: 0,
            due: 0,
            bytes,
        };
        (first, Some(anim))
    }

    /// Pone en `shown` el fotograma que toca en `now`. Devuelve si cambió y
    /// cuándo toca el siguiente.
    pub fn step(&mut self, now: u64, shown: &mut Image) -> (bool, u64) {
        if self.due == 0 {
            self.due = now + u64::from(self.ms[self.at]);
            return (false, self.due);
        }
        if now + crate::sched::SLACK_MS < self.due {
            return (false, self.due);
        }
        std::mem::swap(shown, &mut self.frames[self.at]);
        self.at = (self.at + 1) % self.frames.len();
        std::mem::swap(shown, &mut self.frames[self.at]);
        let ms = u64::from(self.ms[self.at]);
        self.due += ms;
        // Tras una pausa se sigue por donde iba, sin correr para alcanzarse.
        if self.due <= now {
            self.due = now + ms;
        }
        (true, self.due)
    }
}

impl Drop for Anim {
    fn drop(&mut self) {
        ANIM_USED.set(ANIM_USED.get().saturating_sub(self.bytes));
    }
}

/// La forma en que se recorta una imagen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    Square,
    Rounded,
    Circle,
    Flower,
    Hexagon,
}

/// Los nombres de las formas en el formato.
pub const SHAPES: [(&str, Shape); 5] = [
    ("square", Shape::Square),
    ("rounded", Shape::Rounded),
    ("circle", Shape::Circle),
    ("flower", Shape::Flower),
    ("hexagon", Shape::Hexagon),
];

/// Recorte: la imagen llena su caja y se corta con una forma.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Crop {
    pub shape: Shape,
    /// Qué parte se ve cuando sobra imagen: de 0 (izquierda, arriba) a 1.
    pub x: f32,
    pub y: f32,
    /// 1: lo justo para llenar la caja. Más, más cerca.
    pub zoom: f32,
    /// Radio de las esquinas de `Rounded`.
    pub radius: f32,
}

impl Crop {
    /// Si el punto (de 0 a `w`, de 0 a `h`) queda dentro de la forma.
    fn holds(&self, px: f32, py: f32, w: f32, h: f32) -> bool {
        // De −1 a 1, desde el centro; las formas son simétricas.
        let (u, v) = ((px / w * 2.0 - 1.0).abs(), (py / h * 2.0 - 1.0).abs());
        match self.shape {
            Shape::Square => true,
            Shape::Circle => u * u + v * v <= 1.0,
            Shape::Hexagon => v <= 1.0 - u / 2.0,
            // Cuatro pétalos redondos, como los del logo, y el centro lleno.
            Shape::Flower => {
                const AT: f32 = 0.42;
                const R: f32 = 1.0 - AT;
                (u <= AT && v <= AT) || (u - AT).powi(2) + (v - AT).powi(2) <= R * R
            }
            Shape::Rounded => {
                let r = self.radius.min(w / 2.0).min(h / 2.0);
                let dx = (r - px.min(w - px)).max(0.0);
                let dy = (r - py.min(h - py)).max(0.0);
                dx * dx + dy * dy <= r * r
            }
        }
    }

    /// Cuánto del píxel cae dentro (0–1), con 16 muestras: bordes suaves.
    fn cover(&self, x: usize, y: usize, w: usize, h: usize) -> f32 {
        const N: usize = 4;
        let at = |i: usize, k: usize| i as f32 + (k as f32 + 0.5) / N as f32;
        let inside = (0..N * N)
            .filter(|k| self.holds(at(x, k % N), at(y, k / N), w as f32, h as f32))
            .count();
        inside as f32 / (N * N) as f32
    }
}

/// Lee `path` y la reduce para que quepa en `max_w × max_h` píxeles sin
/// deformarla o, con `crop`, para que los llene y se recorte. Con [`ANIMATE`],
/// también los fotogramas de una animada.
pub fn load(
    path: &Path,
    max_w: u32,
    max_h: u32,
    crop: Option<&Crop>,
) -> Result<(Image, Option<Anim>), String> {
    let bytes = read(path)?;
    let room = if ANIMATE.load(Ordering::Relaxed) {
        ANIM_BYTES.min(ALL_ANIM_BYTES.saturating_sub(ANIM_USED.get()))
    } else {
        0
    };
    let (frames, ms) = decode(&bytes, max_w, max_h, crop, room)?;
    Ok(Anim::new(frames, ms))
}

/// Comprueba que `path` es un PNG que Harusaka puede usar, sin decodificarlo
/// entero (al cargar el widget: el error sale con el widget, no en blanco).
pub fn check(path: &Path) -> Result<(), String> {
    let bytes = read(path)?;
    header(&bytes).map(|_| ())
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    let meta = std::fs::metadata(path)
        .map_err(|_| crate::lang::t("it doesn’t exist", "no existe").to_string())?;
    if !meta.is_file() {
        return Err(crate::lang::t("it isn’t a file", "no es un archivo").into());
    }
    if meta.len() > MAX_FILE {
        return Err(crate::tr!(
            "it’s over {} KB",
            "pesa más de {} KB",
            MAX_FILE / 1024
        ));
    }
    std::fs::read(path).map_err(|e| e.to_string())
}

fn reader(bytes: &[u8]) -> Result<png::Reader<std::io::Cursor<&[u8]>>, String> {
    // Lo que puede reservar el decodificador: la imagen más grande admitida,
    // en RGBA de 16 bits, y algo de margen.
    let limits = png::Limits {
        bytes: (MAX_SIDE * MAX_SIDE * 8) as usize + 64 * 1024,
    };
    let mut dec = png::Decoder::new_with_limits(std::io::Cursor::new(bytes), limits);
    dec.set_transformations(png::Transformations::normalize_to_color8());
    dec.read_info()
        .map_err(|e| crate::tr!("it isn’t a valid PNG ({e})", "no es un PNG válido ({e})"))
}

fn header(bytes: &[u8]) -> Result<png::Reader<std::io::Cursor<&[u8]>>, String> {
    let r = reader(bytes)?;
    let (w, h) = (r.info().width, r.info().height);
    if w > MAX_SIDE || h > MAX_SIDE {
        return Err(crate::tr!(
            "it’s {w} × {h} pixels; the maximum is {MAX_SIDE} × {MAX_SIDE}",
            "mide {w} × {h} píxeles; como mucho {MAX_SIDE} × {MAX_SIDE}"
        ));
    }
    if let Some(a) = r.info().animation_control {
        if w > MAX_ANIM_SIDE || h > MAX_ANIM_SIDE {
            return Err(crate::tr!(
                "it’s animated and {w} × {h} pixels; the maximum is {MAX_ANIM_SIDE} × {MAX_ANIM_SIDE}",
                "es animada y mide {w} × {h} píxeles; como mucho {MAX_ANIM_SIDE} × {MAX_ANIM_SIDE}"
            ));
        }
        if a.num_frames > MAX_FRAMES {
            return Err(crate::tr!(
                "it has {} frames; the maximum is {MAX_FRAMES}",
                "tiene {} fotogramas; como mucho {MAX_FRAMES}",
                a.num_frames
            ));
        }
    }
    Ok(r)
}

/// Un color BGRA premultiplicado, en 0–1: así el borde de una figura no se
/// oscurece al reducirla.
type Color = [f32; 4];

/// Decodifica un PNG y lo reduce (o amplía) para que quepa en
/// `max_w × max_h` sin deformarlo, o para que los llene (`crop`). Si es
/// animado, devuelve los fotogramas que caben en `room` bytes y lo que dura
/// cada uno; siempre hay al menos uno.
fn decode(
    bytes: &[u8],
    max_w: u32,
    max_h: u32,
    crop: Option<&Crop>,
    room: usize,
) -> Result<(Vec<Image>, Vec<u32>), String> {
    let mut r = header(bytes)?;
    let (sw, sh) = (r.info().width as usize, r.info().height as usize);
    let size = r
        .output_buffer_size()
        .ok_or(crate::lang::t("image too large", "imagen demasiado grande"))?;
    let mut buf = vec![0u8; size];
    let info = next(&mut r, &mut buf)?;
    if sw == 0 || sh == 0 {
        return Err(crate::lang::t("empty image", "imagen vacía").into());
    }
    let fit = Fit::new((sw, sh), (max_w, max_h), crop);
    let keep = room / (fit.w * fit.h * 4);
    // Sin `fcTL` antes, la primera imagen no es parte de la animación: es la
    // que se enseña a quien no las admite.
    if r.info().animation_control.is_none() || keep < 2 {
        return Ok((vec![fit.reduce(|x, y| info.at(&buf, x, y))], vec![0]));
    }
    let mut kept = Kept {
        images: Vec::new(),
        ms: Vec::new(),
        step: MIN_FRAME_MS,
        max: keep,
        now: 0,
        next: 0,
    };
    let mut canvas = vec![[0f32; 4]; sw * sh];
    let mut before = Vec::new();
    let mut info = info;
    if r.info().frame_control.is_none() {
        info = next(&mut r, &mut buf)?;
    }
    while let Some(fc) = r.info().frame_control {
        let (x0, y0) = (fc.x_offset as usize, fc.y_offset as usize);
        // El crate ya lo comprueba; aquí, para no salirse nunca del lienzo.
        if x0 + info.w > sw || y0 + info.h > sh {
            break;
        }
        // Los píxeles del lienzo que ocupa este fotograma.
        let each = |canvas: &mut [Color], f: &mut dyn FnMut(&mut Color, usize, usize)| {
            for y in 0..info.h {
                for x in 0..info.w {
                    f(&mut canvas[(y0 + y) * sw + x0 + x], x, y);
                }
            }
        };
        if fc.dispose_op == png::DisposeOp::Previous {
            before.clear();
            each(&mut canvas, &mut |c, _, _| before.push(*c));
        }
        let over = fc.blend_op == png::BlendOp::Over;
        each(&mut canvas, &mut |c, x, y| {
            let p = info.at(&buf, x, y);
            let k = if over { 1.0 - p[3] } else { 0.0 };
            for (c, p) in c.iter_mut().zip(p) {
                *c = p + *c * k;
            }
        });
        let den = match fc.delay_den {
            0 => 100,
            d => u32::from(d),
        };
        // Como los navegadores: sin duración o casi, 100 ms.
        let ms = match u32::from(fc.delay_num) * 1000 / den {
            0..=10 => NO_DELAY_MS,
            ms => ms,
        };
        if kept.wants(ms) {
            kept.push(fit.reduce(|x, y| canvas[y * sw + x]), ms);
        }
        match fc.dispose_op {
            png::DisposeOp::None => {}
            png::DisposeOp::Background => each(&mut canvas, &mut |c, _, _| *c = [0.0; 4]),
            png::DisposeOp::Previous => {
                each(&mut canvas, &mut |c, x, y| *c = before[y * info.w + x])
            }
        }
        // El final, o un archivo cortado: vale lo leído hasta aquí.
        match next(&mut r, &mut buf) {
            Ok(i) => info = i,
            Err(_) => break,
        }
    }
    if kept.images.is_empty() {
        return Err(crate::lang::t("empty image", "imagen vacía").into());
    }
    Ok((kept.images, kept.ms))
}

/// Cómo quedó en el búfer una imagen decodificada.
#[derive(Clone, Copy)]
struct Raw {
    w: usize,
    h: usize,
    stride: usize,
    channels: usize,
}

impl Raw {
    fn at(&self, buf: &[u8], x: usize, y: usize) -> Color {
        let p = &buf[y * self.stride + x * self.channels..][..self.channels];
        let (r, g, b, a) = match self.channels {
            1 => (p[0], p[0], p[0], 255),
            2 => (p[0], p[0], p[0], p[1]),
            3 => (p[0], p[1], p[2], 255),
            _ => (p[0], p[1], p[2], p[3]),
        };
        let a = f32::from(a) / 255.0;
        [
            f32::from(b) / 255.0 * a,
            f32::from(g) / 255.0 * a,
            f32::from(r) / 255.0 * a,
            a,
        ]
    }
}

fn next(r: &mut png::Reader<std::io::Cursor<&[u8]>>, buf: &mut [u8]) -> Result<Raw, String> {
    let info = r
        .next_frame(buf)
        .map_err(|e| crate::tr!("it isn’t a valid PNG ({e})", "no es un PNG válido ({e})"))?;
    let raw = Raw {
        w: info.width as usize,
        h: info.height as usize,
        stride: info.line_size,
        channels: match info.color_type {
            png::ColorType::Grayscale => 1,
            png::ColorType::GrayscaleAlpha => 2,
            png::ColorType::Rgb => 3,
            png::ColorType::Rgba => 4,
            png::ColorType::Indexed => {
                return Err(crate::lang::t("palette not expanded", "paleta sin expandir").into());
            }
        },
    };
    if raw.stride < raw.w * raw.channels {
        return Err(crate::lang::t("empty image", "imagen vacía").into());
    }
    Ok(raw)
}

/// Los fotogramas que se guardan: ni más seguidos que `step` ni más de `max`.
struct Kept {
    images: Vec<Image>,
    ms: Vec<u32>,
    step: u32,
    max: usize,
    /// Lo que va de animación, y desde cuándo se guarda otro: así de 33 por
    /// segundo se pasa a 25, y no a 16.
    now: u32,
    next: u32,
}

impl Kept {
    /// Si el fotograma que dura `ms` se guarda. Si no, el anterior dura más.
    fn wants(&mut self, ms: u32) -> bool {
        let at = self.now;
        self.now = at.saturating_add(ms);
        if at < self.next
            && let Some(last) = self.ms.last_mut()
        {
            *last = last.saturating_add(ms);
            return false;
        }
        self.next = (self.next + self.step).max(at);
        true
    }

    /// Lo guarda. Sin sitio, antes quita uno de cada dos: así nunca se
    /// reserva más de lo que se va a usar, y dura lo mismo.
    fn push(&mut self, img: Image, ms: u32) {
        if self.images.len() >= self.max {
            let mut k = 0;
            self.images.retain(|_| {
                k += 1;
                k % 2 == 1
            });
            self.ms = self.ms.chunks(2).map(|c| c.iter().sum()).collect();
            self.step *= 2;
            self.next = (self.now - ms).saturating_add(self.step);
        }
        self.images.push(img);
        self.ms.push(ms);
    }
}

/// Cómo se reduce una imagen a su sitio: lo mismo para todos los fotogramas.
struct Fit {
    sw: usize,
    w: usize,
    h: usize,
    xs: Vec<Vec<(usize, f32)>>,
    ys: Vec<Vec<(usize, f32)>>,
    /// Con recorte, cuánto de cada píxel cae dentro de la forma.
    cover: Option<Vec<f32>>,
}

impl Fit {
    fn new((sw, sh): (usize, usize), (max_w, max_h): (u32, u32), crop: Option<&Crop>) -> Self {
        let (bw, bh) = (max_w.max(1) as usize, max_h.max(1) as usize);
        let Some(c) = crop else {
            let scale = (bw as f32 / sw as f32).min(bh as f32 / sh as f32);
            let w = ((sw as f32 * scale).round() as usize).clamp(1, bw);
            let h = ((sh as f32 * scale).round() as usize).clamp(1, bh);
            return Self {
                sw,
                w,
                h,
                xs: spans(sw, w),
                ys: spans(sh, h),
                cover: None,
            };
        };
        // Píxeles de origen por cada uno de destino.
        let step = (sw as f32 / bw as f32).min(sh as f32 / bh as f32) / c.zoom.max(1.0);
        let cover = (0..bw * bh).map(|i| c.cover(i % bw, i / bw, bw, bh));
        Self {
            sw,
            w: bw,
            h: bh,
            xs: window(sw, bw, step, c.x),
            ys: window(sh, bh, step, c.y),
            cover: Some(cover.collect()),
        }
    }

    /// Fila a fila: primero se suman las filas de origen de cada fila de
    /// destino y después las columnas. Memoria: una fila, no la imagen.
    fn reduce(&self, pixel: impl Fn(usize, usize) -> Color) -> Image {
        let mut row = vec![[0f32; 4]; self.sw];
        let mut px = Vec::with_capacity(self.w * self.h);
        for yspan in &self.ys {
            row.iter_mut().for_each(|c| *c = [0.0; 4]);
            for &(sy, wy) in yspan {
                for (x, c) in row.iter_mut().enumerate() {
                    let p = pixel(x, sy);
                    for k in 0..4 {
                        c[k] += p[k] * wy;
                    }
                }
            }
            for xspan in &self.xs {
                let mut c = [0f32; 4];
                for &(sx, wx) in xspan {
                    for k in 0..4 {
                        c[k] += row[sx][k] * wx;
                    }
                }
                if let Some(cover) = &self.cover {
                    let k = cover[px.len()];
                    c.iter_mut().for_each(|v| *v *= k);
                }
                px.push(pack(c));
            }
        }
        Image {
            w: self.w,
            h: self.h,
            px,
        }
    }
}

/// Para cada píxel de destino, los de origen que cubre y su peso (suman 1).
fn spans(src: usize, dst: usize) -> Vec<Vec<(usize, f32)>> {
    let scale = src as f32 / dst as f32;
    (0..dst)
        .map(|d| {
            let (a, b) = (d as f32 * scale, (d + 1) as f32 * scale);
            let mut v = Vec::new();
            let mut s = a.floor() as usize;
            while (s as f32) < b && s < src {
                let cover = b.min(s as f32 + 1.0) - a.max(s as f32);
                if cover > 0.0 {
                    v.push((s, cover / scale));
                }
                s += 1;
            }
            v
        })
        .collect()
}

/// Como [`spans`], pero solo con una parte del origen: la que empieza en `at`
/// (0–1 de lo que sobra) con `step` píxeles por cada uno de destino. Al
/// ampliar, mezcla los vecinos en vez de repetir píxeles.
fn window(src: usize, dst: usize, step: f32, at: f32) -> Vec<Vec<(usize, f32)>> {
    let from = (src as f32 - dst as f32 * step).max(0.0) * at.clamp(0.0, 1.0);
    let half = step.max(1.0) / 2.0;
    (0..dst)
        .map(|d| {
            let mid = from + (d as f32 + 0.5) * step;
            let a = (mid - half).max(0.0);
            let b = (mid + half).min(src as f32);
            let mut v: Vec<(usize, f32)> = (a as usize..src)
                .map(|s| (s, b.min(s as f32 + 1.0) - a.max(s as f32)))
                .take_while(|&(_, cover)| cover > 0.0)
                .collect();
            if v.is_empty() {
                v.push((src - 1, 1.0));
            }
            let sum: f32 = v.iter().map(|p| p.1).sum();
            v.iter_mut().for_each(|p| p.1 /= sum);
            v
        })
        .collect()
}

/// BGRA premultiplicado en 0–1 → `0xAARRGGBB`, sin que un color pase a su
/// alfa.
fn pack(c: [f32; 4]) -> u32 {
    let a = (c[3] * 255.0).round().clamp(0.0, 255.0) as u32;
    let ch = |v: f32| ((v * 255.0).round().clamp(0.0, 255.0) as u32).min(a);
    (a << 24) | (ch(c[2]) << 16) | (ch(c[1]) << 8) | ch(c[0])
}

/// Una imagen de un solo color claro (un icono blanco): sobre el panel claro
/// no se vería, y se tiñe del color del texto. No lo es una sin transparencia
/// (una foto muy clara).
pub fn is_white(img: &Image) -> bool {
    let mut clear = false;
    img.px.iter().all(|&p| {
        let a = p >> 24;
        clear |= a == 0;
        [16, 8, 0].iter().all(|s| ((p >> s) & 0xFF) * 10 >= a * 9)
    }) && clear
}

/// La imagen teñida de `rgb` (`0xRRGGBB`) con opacidad `alpha`: solo cuenta
/// su forma (el alfa). Así un icono de un color combina con el tema.
pub fn tint(img: &Image, rgb: u32, alpha: f32) -> Vec<u32> {
    img.px
        .iter()
        .map(|&p| {
            let a = (((p >> 24) as f32) * alpha).round().clamp(0.0, 255.0) as u32;
            let ch = |shift: u32| (((rgb >> shift) & 0xFF) * a + 127) / 255;
            (a << 24) | (ch(16) << 16) | (ch(8) << 8) | ch(0)
        })
        .collect()
}

/// Compone `src` (`w × h`, premultiplicado) sobre `dst` (la DIB, de `width`
/// de ancho) con la esquina en (`x`, `y`), solo dentro de `clip`
/// (`[izq., arriba, der., abajo)`): fuera de lo que se repinta, la DIB ya
/// tiene la imagen y componerla otra vez oscurecería sus bordes.
pub fn blend(dst: &mut [u32], width: usize, x: i32, y: i32, src: &[u32], w: usize, clip: [i32; 4]) {
    let height = (dst.len() / width.max(1)) as i32;
    let h = src.len() / w.max(1);
    let [cl, ct, cr, cb] = [
        clip[0].max(0),
        clip[1].max(0),
        clip[2].min(width as i32),
        clip[3].min(height),
    ];
    for row in 0..h as i32 {
        let ty = y + row;
        if ty < ct || ty >= cb {
            continue;
        }
        for col in 0..w as i32 {
            let tx = x + col;
            if tx < cl || tx >= cr {
                continue;
            }
            let s = src[row as usize * w + col as usize];
            let a = s >> 24;
            if a == 0 {
                continue;
            }
            let d = &mut dst[ty as usize * width + tx as usize];
            if a == 255 {
                *d = s;
                continue;
            }
            let inv = 255 - a;
            let mut out = 0u32;
            for shift in [0, 8, 16, 24] {
                let sc = (s >> shift) & 0xFF;
                let dc = (*d >> shift) & 0xFF;
                out |= (sc + (dc * inv + 127) / 255).min(255) << shift;
            }
            *d = out;
        }
    }
}

/// Los píxeles de la imagen con opacidad `alpha` (un botón que ahora no se
/// puede pulsar).
pub fn fade(px: &[u32], alpha: f32) -> Vec<u32> {
    let k = (alpha.clamp(0.0, 1.0) * 255.0).round() as u32;
    px.iter()
        .map(|&p| {
            [0, 8, 16, 24].iter().fold(0, |out, &s| {
                out | ((((p >> s) & 0xFF) * k + 127) / 255) << s
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// La imagen, o el primer fotograma.
    fn decode(b: &[u8], w: u32, h: u32, crop: Option<&Crop>) -> Result<Image, String> {
        super::decode(b, w, h, crop, 0).map(|mut r| r.0.remove(0))
    }

    /// Un PNG animado de 8 × 8 con un color y una duración por fotograma.
    fn apng(frames: &[([u8; 4], u16)]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, 8, 8);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_animated(frames.len() as u32, 0).unwrap();
        let mut wr = enc.write_header().unwrap();
        for (color, ms) in frames {
            wr.set_frame_delay(*ms, 1000).unwrap();
            wr.write_image_data(&color.repeat(64)).unwrap();
        }
        wr.finish().unwrap();
        out
    }

    const RED: [u8; 4] = [255, 0, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];

    #[test]
    fn plays_an_animation() {
        let bytes = apng(&[(RED, 200), (BLUE, 300)]);
        let (frames, ms) = super::decode(&bytes, 8, 8, None, ANIM_BYTES).unwrap();
        assert_eq!(ms, [200, 300]);
        let used = ANIM_USED.get();
        let (mut shown, anim) = Anim::new(frames, ms);
        let mut anim = anim.unwrap();
        assert_eq!(ANIM_USED.get() - used, 2 * 64 * 4);
        assert_eq!(anim.step(1000, &mut shown), (false, 1200));
        assert_eq!(shown.px[0], 0xFFFF_0000);
        assert_eq!(anim.step(1100, &mut shown), (false, 1200));
        assert_eq!(anim.step(1200, &mut shown), (true, 1500));
        assert_eq!(shown.px[0], 0xFF00_00FF);
        // Tras una pausa larga avanza uno, no todos los que pasaron.
        assert_eq!(anim.step(9000, &mut shown), (true, 9200));
        assert_eq!(shown.px[0], 0xFFFF_0000);
        drop(anim);
        assert_eq!(ANIM_USED.get(), used);
        // Sin sitio, o en un proceso hijo: el primero, quieto.
        let (frames, ms) = super::decode(&bytes, 8, 8, None, 0).unwrap();
        assert!(Anim::new(frames, ms).1.is_none());
    }

    #[test]
    fn limits_frames() {
        // 30 fotogramas de 30 ms: 25 por segundo, y dura lo mismo.
        let fast = apng(&[(RED, 30); 30]);
        let (frames, ms) = super::decode(&fast, 8, 8, None, ANIM_BYTES).unwrap();
        assert_eq!((frames.len(), ms.iter().sum::<u32>()), (22, 900));
        // Sin sitio para todos: menos, y dura lo mismo.
        let long = apng(&[(RED, 100); 50]);
        let (frames, ms) = super::decode(&long, 8, 8, None, 8 * 64 * 4).unwrap();
        assert!((4..=8).contains(&frames.len()), "{}", frames.len());
        assert_eq!(ms.iter().sum::<u32>(), 5000);
        // Sin duración: 100 ms, como en los navegadores.
        let zero = apng(&[(RED, 0), (BLUE, 0)]);
        let ms = super::decode(&zero, 8, 8, None, ANIM_BYTES).unwrap().1;
        assert_eq!(ms, [100, 100]);
        // Demasiados, o cortado a la mitad.
        let many = apng(&[(RED, 100); MAX_FRAMES as usize + 1]);
        assert!(header(&many).is_err());
        let cut = &fast[..fast.len() * 2 / 3];
        assert!(
            !super::decode(cut, 8, 8, None, ANIM_BYTES)
                .unwrap()
                .0
                .is_empty()
        );
    }

    #[test]
    fn composes_partial_frames() {
        // Fondo rojo; un cuadro azul de 4 × 4 que luego se quita; y otro a la
        // derecha, transparente a medias, encima de lo que había.
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, 8, 8);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_animated(3, 0).unwrap();
        let mut wr = enc.write_header().unwrap();
        wr.set_frame_delay(1, 10).unwrap();
        wr.write_image_data(&RED.repeat(64)).unwrap();
        wr.set_frame_dimension(4, 4).unwrap();
        wr.set_dispose_op(png::DisposeOp::Previous).unwrap();
        wr.write_image_data(&BLUE.repeat(16)).unwrap();
        wr.set_frame_position(4, 0).unwrap();
        wr.set_blend_op(png::BlendOp::Over).unwrap();
        wr.write_image_data(&[0, 0, 255, 0].repeat(16)).unwrap();
        wr.finish().unwrap();
        let (f, _) = super::decode(&out, 8, 8, None, ANIM_BYTES).unwrap();
        assert_eq!(f.len(), 3);
        assert_eq!((f[1].px[0], f[1].px[4]), (0xFF00_00FF, 0xFFFF_0000));
        assert!(f[2].px.iter().all(|&p| p == 0xFFFF_0000));
    }

    /// Un PNG RGBA de `w × h` con `f(x, y)` como color.
    fn png(w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut wr = enc.write_header().unwrap();
        let mut data = Vec::new();
        for y in 0..h {
            for x in 0..w {
                data.extend_from_slice(&f(x, y));
            }
        }
        wr.write_image_data(&data).unwrap();
        drop(wr);
        out
    }

    #[test]
    fn decodes_and_fits() {
        // Rojo opaco de 64 × 32 en una caja de 16 × 16: 16 × 8, sin deformar.
        let img = decode(&png(64, 32, |_, _| [255, 0, 0, 255]), 16, 16, None).unwrap();
        assert_eq!((img.w, img.h), (16, 8));
        assert!(img.px.iter().all(|&p| p == 0xFFFF_0000));
        // Ampliar también vale (2 × 2 en una caja de 8).
        let img = decode(&png(2, 2, |_, _| [0, 0, 255, 255]), 8, 8, None).unwrap();
        assert_eq!((img.w, img.h), (8, 8));
        assert!(img.px.iter().all(|&p| p == 0xFF00_00FF));
    }

    #[test]
    fn reduces_with_premultiplied_alpha() {
        // Mitad blanco opaco, mitad transparente con color negro: al reducir
        // a 1 píxel queda blanco al 50 %, no gris.
        let bytes = png(2, 1, |x, _| if x == 0 { [255; 4] } else { [0, 0, 0, 0] });
        let img = decode(&bytes, 1, 1, None).unwrap();
        let p = img.px[0];
        let a = p >> 24;
        assert!((127..=128).contains(&a), "{p:08x}");
        assert_eq!((p >> 16) & 0xFF, a, "el color, entero sobre su alfa");
    }

    #[test]
    fn crops_to_a_shape() {
        // Izquierda roja, derecha azul, el doble de ancha que alta.
        let bytes = png(80, 40, |x, _| {
            if x < 40 {
                [255, 0, 0, 255]
            } else {
                [0, 0, 255, 255]
            }
        });
        let crop = |shape, x, zoom| Crop {
            shape,
            x,
            y: 0.5,
            zoom,
            radius: 6.0,
        };
        let cut = |c: Crop| decode(&bytes, 20, 20, Some(&c)).unwrap();
        // Llena la caja: solo se ve un lado, el que se pide.
        let left = cut(crop(Shape::Square, 0.0, 1.0));
        assert_eq!((left.w, left.h), (20, 20));
        assert!(left.px.iter().all(|&p| p == 0xFFFF_0000));
        let right = cut(crop(Shape::Square, 1.0, 4.0));
        assert!(right.px.iter().all(|&p| p == 0xFF00_00FF));
        // El centro siempre se ve; las esquinas, solo en el cuadrado.
        for (_, shape) in SHAPES {
            let img = cut(crop(shape, 0.0, 1.0));
            assert_eq!(img.px[10 * 20 + 10], 0xFFFF_0000, "{shape:?}");
            let corner = img.px[0] >> 24;
            assert_eq!(corner == 255, shape == Shape::Square, "{shape:?}");
            // Simétrica, y con los colores sin pasarse de su alfa.
            for y in 0..20 {
                for x in 0..20 {
                    let p = img.px[y * 20 + x];
                    assert_eq!(p, img.px[y * 20 + 19 - x], "{shape:?}");
                    assert_eq!(p, img.px[(19 - y) * 20 + x], "{shape:?}");
                    assert!((p >> 16) & 0xFF <= p >> 24);
                }
            }
        }
        // Una imagen de un píxel, muy ampliada, no falla.
        let dot = png(1, 1, |_, _| [0, 255, 0, 255]);
        let c = crop(Shape::Square, 1.0, 4.0);
        let img = decode(&dot, 9, 33, Some(&c)).unwrap();
        assert!(img.px.iter().all(|&p| p == 0xFF00_FF00));
    }

    #[test]
    fn rejects_bad_images() {
        assert!(
            decode(b"no es un png", 8, 8, None)
                .unwrap_err()
                .contains("PNG")
        );
        let big = png(MAX_SIDE + 1, 1, |_, _| [0; 4]);
        assert!(decode(&big, 8, 8, None).unwrap_err().contains("como mucho"));
        let dir = std::env::temp_dir().join(format!("harusaka-img-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(
            check(&dir.join("falta.png"))
                .unwrap_err()
                .contains("no existe")
        );
        let ok = dir.join("ok.png");
        std::fs::write(&ok, png(4, 4, |_, _| [9; 4])).unwrap();
        assert!(check(&ok).is_ok());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn tints_and_blends() {
        let img = Image {
            w: 2,
            h: 1,
            px: vec![0xFFFF_FFFF, 0x8080_8080],
        };
        assert!(!is_white(&img), "sin transparencia: puede ser una foto");
        let icon = |px| Image { w: 2, h: 1, px };
        assert!(is_white(&icon(vec![0xFFFF_FFFF, 0])));
        assert!(!is_white(&icon(vec![0xFFFF_0000, 0])));
        // Teñido de rojo: la forma se queda, el color cambia.
        let t = tint(&img, 0xFF0000, 1.0);
        assert_eq!(t, vec![0xFFFF_0000, 0x8080_0000]);
        // A media opacidad, los cuatro canales a la mitad (premultiplicado).
        assert_eq!(fade(&t, 0.0), vec![0, 0]);
        assert_eq!(fade(&t, 1.0), t);
        assert_eq!(fade(&[0xFFFF_0000], 0.5), vec![0x8080_0000]);
        // Sobre negro opaco, solo dentro del recorte.
        let mut dst = vec![0xFF00_0000u32; 4];
        blend(&mut dst, 4, 0, 0, &t, 2, [1, 0, 4, 1]);
        assert_eq!(dst[0], 0xFF00_0000, "fuera del recorte, sin tocar");
        assert_eq!(dst[1], 0xFF80_0000);
        assert_eq!(dst[2], 0xFF00_0000, "la imagen acaba en x = 1");
    }
}
