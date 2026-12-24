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

use std::path::Path;

/// Peso máximo del archivo.
pub const MAX_FILE: u64 = 1024 * 1024;
/// Lado máximo de la imagen, en píxeles.
pub const MAX_SIDE: u32 = 512;

/// Píxeles BGRA premultiplicados (`0xAARRGGBB`), de arriba abajo.
#[derive(Debug, PartialEq)]
pub struct Image {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u32>,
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
/// deformarla o, con `crop`, para que los llene y se recorte.
pub fn load(path: &Path, max_w: u32, max_h: u32, crop: Option<&Crop>) -> Result<Image, String> {
    let bytes = read(path)?;
    decode(&bytes, max_w, max_h, crop)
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
    Ok(r)
}

/// Decodifica un PNG y lo reduce (o amplía) para que quepa en
/// `max_w × max_h` sin deformarlo, o para que los llene (`crop`).
pub fn decode(bytes: &[u8], max_w: u32, max_h: u32, crop: Option<&Crop>) -> Result<Image, String> {
    let mut r = header(bytes)?;
    let size = r
        .output_buffer_size()
        .ok_or(crate::lang::t("image too large", "imagen demasiado grande"))?;
    let mut buf = vec![0u8; size];
    let info = r
        .next_frame(&mut buf)
        .map_err(|e| crate::tr!("it isn’t a valid PNG ({e})", "no es un PNG válido ({e})"))?;
    let (sw, sh) = (info.width as usize, info.height as usize);
    let channels = match info.color_type {
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        png::ColorType::Indexed => {
            return Err(crate::lang::t("palette not expanded", "paleta sin expandir").into());
        }
    };
    if sw == 0 || sh == 0 || info.line_size < sw * channels {
        return Err(crate::lang::t("empty image", "imagen vacía").into());
    }
    let stride = info.line_size;
    // Premultiplicado, en 0–1: así el borde de una figura no se oscurece al
    // reducirla.
    let pixel = |x: usize, y: usize| -> [f32; 4] {
        let p = &buf[y * stride + x * channels..][..channels];
        let (r, g, b, a) = match channels {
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
    };
    let (bw, bh) = (max_w.max(1) as usize, max_h.max(1) as usize);
    let (dw, dh, xs, ys) = match crop {
        None => {
            let scale = (bw as f32 / sw as f32).min(bh as f32 / sh as f32);
            let dw = ((sw as f32 * scale).round() as usize).clamp(1, bw);
            let dh = ((sh as f32 * scale).round() as usize).clamp(1, bh);
            (dw, dh, spans(sw, dw), spans(sh, dh))
        }
        Some(c) => {
            // Píxeles de origen por cada uno de destino.
            let step = (sw as f32 / bw as f32).min(sh as f32 / bh as f32) / c.zoom.max(1.0);
            (bw, bh, window(sw, bw, step, c.x), window(sh, bh, step, c.y))
        }
    };
    // Fila a fila: primero se suman las filas de origen de cada fila de
    // destino y después las columnas. Memoria: una fila, no la imagen.
    let mut row = vec![[0f32; 4]; sw];
    let mut px = Vec::with_capacity(dw * dh);
    for (dy, yspan) in ys.iter().enumerate() {
        row.iter_mut().for_each(|c| *c = [0.0; 4]);
        for &(sy, wy) in yspan {
            for (x, c) in row.iter_mut().enumerate() {
                let p = pixel(x, sy);
                for k in 0..4 {
                    c[k] += p[k] * wy;
                }
            }
        }
        for (dx, xspan) in xs.iter().enumerate() {
            let mut c = [0f32; 4];
            for &(sx, wx) in xspan {
                for k in 0..4 {
                    c[k] += row[sx][k] * wx;
                }
            }
            if let Some(crop) = crop {
                let k = crop.cover(dx, dy, dw, dh);
                c.iter_mut().for_each(|v| *v *= k);
            }
            px.push(pack(c));
        }
    }
    Ok(Image { w: dw, h: dh, px })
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
