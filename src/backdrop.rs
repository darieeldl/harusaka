//! Fondo del panel glass: el fondo de escritorio del monitor principal,
//! reducido y desenfocado.
//!
//! La imagen se decodifica con WIC directamente a un mapa pequeño (≈ 1/8 del
//! monitor en DIP), nunca a tamaño completo. El mapa se desenfoca con un
//! desenfoque de caja repetido y es lo único que se guarda: lo comparten
//! todos los widgets, y cada uno toma de él solo el recorte que tiene debajo.
//!
//! Solo se rehace cuando cambia el fondo o la disposición de monitores. Con
//! un modo de ajuste que no sea Rellenar ni Estirar, sin imagen o ante
//! cualquier error, no hay mapa y los widgets usan el panel oscuro de siempre.
//!
//! Cómo se sabe que cambió el fondo: Configuración (IDesktopWallpaper) no
//! difunde `WM_SETTINGCHANGE`; solo lo hace la API antigua
//! (`SystemParametersInfo`). Lo que sí ocurre siempre es que Windows reescribe
//! `HKCU\Control Panel\Desktop` (ruta y modo), unos 250 ms después. Por eso se
//! vigila esa clave con [`DesktopWatch`], un aviso del registro por evento:
//! sin sondeo.

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::CreateEventW;
use windows::Win32::UI::Shell::*;
use windows::core::*;

/// Píxeles de monitor (en DIP) por píxel del mapa.
const DIVISOR: f32 = 8.0;
/// Desenfoque de caja: radio en píxeles del mapa y pasadas. Tres pasadas de
/// radio 3 equivalen a una gaussiana de σ ≈ 3,5 px del mapa (≈ 28 DIP).
const BLUR_RADIUS: usize = 3;
const BLUR_PASSES: usize = 3;
/// Tamaño máximo del mapa por lado (protege ante monitores enormes).
const MAX_SIDE: u32 = 1024;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fit {
    Fill,
    Stretch,
}

/// Lo que define el mapa. Si no cambia, no se rehace.
#[derive(Clone, Debug, PartialEq)]
pub struct Wallpaper {
    path: HSTRING,
    fit: Fit,
    /// Color de fondo (0x00BBGGRR), visible bajo imágenes con transparencia.
    color: COLORREF,
    /// Monitor principal, en píxeles físicos.
    monitor: RECT,
    /// Fecha de modificación del archivo: el mismo nombre puede cambiar.
    stamp: Option<std::time::SystemTime>,
}

/// Mapa desenfocado del monitor principal: BGRA premultiplicado y opaco.
pub struct Backdrop {
    wallpaper: Wallpaper,
    w: u32,
    h: u32,
    px: Vec<u8>,
}

/// Recorte del mapa bajo un widget: rectángulo entero del mapa (con un píxel
/// de margen para la interpolación) y la transformación del recorte a los
/// píxeles del widget: `u = bx * kx + dx`, `v = by * ky + dy`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Crop {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    kx: f32,
    ky: f32,
    dx: f32,
    dy: f32,
}

/// Vuelve a leer el fondo de escritorio y rehace `current` solo si cambió
/// (imagen, modo, color, monitor o fecha del archivo). Devuelve `true` si el
/// mapa es otro. `scale` son los ppp / 96.
///
/// COM se abre solo durante la llamada. Dejarlo abierto todo el proceso
/// mantiene cargados WIC y sus búferes: unos 1,6 MB más de memoria privada
/// medidos, frente a ~0,2 MB así.
pub fn update(current: &mut Option<Backdrop>, scale: f32) -> bool {
    let _com = ComScope::new();
    let wp = query();
    if wp.as_ref() == current.as_ref().map(|b| &b.wallpaper) {
        return false;
    }
    // Se suelta el mapa viejo antes de crear el nuevo.
    *current = None;
    *current = wp.and_then(|wp| Backdrop::build(wp, scale));
    true
}

/// Aviso de cambios en `HKCU\Control Panel\Desktop`: su evento se activa
/// cuando Windows escribe un valor de la clave. Cada aviso sirve una vez;
/// hay que volver a armarlo con [`DesktopWatch::arm`].
pub struct DesktopWatch {
    key: HKEY,
    event: HANDLE,
}

impl DesktopWatch {
    /// Abre la clave y arma el primer aviso. `None` si algo falla: entonces
    /// solo quedan `WM_SETTINGCHANGE` y `WM_DISPLAYCHANGE`.
    pub fn new() -> Option<Self> {
        unsafe {
            let mut key = HKEY::default();
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                w!("Control Panel\\Desktop"),
                None,
                KEY_NOTIFY,
                &mut key,
            )
            .ok()
            .ok()?;
            let event = match CreateEventW(None, false, false, None) {
                Ok(e) => e,
                Err(_) => {
                    let _ = RegCloseKey(key);
                    return None;
                }
            };
            let watch = Self { key, event };
            watch.arm().then_some(watch)
        }
    }

    /// Evento que se activa con el próximo cambio (de reinicio automático).
    pub fn event(&self) -> HANDLE {
        self.event
    }

    /// Pide el próximo aviso. `false` si Windows lo rechaza.
    pub fn arm(&self) -> bool {
        unsafe {
            RegNotifyChangeKeyValue(
                self.key,
                false,
                REG_NOTIFY_CHANGE_LAST_SET,
                Some(self.event),
                true,
            )
            .is_ok()
        }
    }
}

impl Drop for DesktopWatch {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.key);
            let _ = CloseHandle(self.event);
        }
    }
}

/// COM inicializado en este hilo mientras vive el valor. Todos los objetos
/// COM se sueltan antes que él.
pub struct ComScope(bool);

impl ComScope {
    pub fn new() -> Self {
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
        Self(hr.is_ok())
    }
}

impl Drop for ComScope {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

/// Lee de Windows el fondo del monitor principal. `None` si no hay imagen,
/// si el modo no es Rellenar ni Estirar, o ante cualquier error.
fn query() -> Option<Wallpaper> {
    unsafe {
        let dw: IDesktopWallpaper = CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL).ok()?;
        let fit = match dw.GetPosition().ok()? {
            DWPOS_FILL => Fit::Fill,
            DWPOS_STRETCH => Fit::Stretch,
            _ => return None,
        };
        let color = dw.GetBackgroundColor().ok()?;
        let mut found = None;
        for i in 0..dw.GetMonitorDevicePathCount().ok()? {
            let Ok(id) = dw.GetMonitorDevicePathAt(i) else {
                continue;
            };
            // El principal es el que tiene su origen en (0, 0). Los monitores
            // desconectados no tienen rectángulo y se saltan.
            if found.is_none()
                && let Ok(r) = dw.GetMonitorRECT(PCWSTR(id.0))
                && r.left == 0
                && r.top == 0
                && r.right > 0
                && r.bottom > 0
                && let Ok(p) = dw.GetWallpaper(PCWSTR(id.0))
            {
                let path = HSTRING::from_wide(p.as_wide());
                CoTaskMemFree(Some(p.0 as *const _));
                found = Some((path, r));
            }
            CoTaskMemFree(Some(id.0 as *const _));
        }
        let (path, monitor) = found?;
        if path.is_empty() {
            return None;
        }
        let stamp = std::fs::metadata(path.to_os_string())
            .and_then(|m| m.modified())
            .ok();
        Some(Wallpaper {
            path,
            fit,
            color,
            monitor,
            stamp,
        })
    }
}

impl Backdrop {
    /// Decodifica, reduce y desenfoca el fondo. `scale` son los ppp / 96.
    fn build(wallpaper: Wallpaper, scale: f32) -> Option<Self> {
        let m = wallpaper.monitor;
        let (mw, mh) = ((m.right - m.left) as u32, (m.bottom - m.top) as u32);
        let side = |px: u32| ((px as f32 / (DIVISOR * scale)).ceil() as u32).clamp(1, MAX_SIDE);
        let (w, h) = (side(mw), side(mh));
        let mut px = decode(&wallpaper, (mw, mh), (w, h)).ok()?;
        box_blur(&mut px, w as usize, h as usize, BLUR_RADIUS, BLUR_PASSES);
        Some(Self {
            wallpaper,
            w,
            h,
            px,
        })
    }

    /// Capa de fondo de un widget en `pos` (pantalla) de tamaño `size`: el
    /// recorte del mapa que queda debajo, ampliado (bilineal) a los píxeles
    /// del widget y multiplicado por `cover(x, y)` (0–1, la forma del panel).
    /// BGRA premultiplicado, un `u32` por píxel. `None` si el widget no cae
    /// sobre el monitor principal.
    pub fn under(
        &self,
        pos: POINT,
        size: SIZE,
        cover: impl Fn(u32, u32) -> f32,
    ) -> Option<Vec<u32>> {
        let c = crop(self.wallpaper.monitor, (self.w, self.h), pos, size)?;
        let (w, h) = (size.cx as u32, size.cy as u32);
        let mut out = vec![0u32; w as usize * h as usize];
        for y in 0..h {
            // Centro del píxel del widget → coordenada continua del mapa.
            let my = c.y as f32 + (y as f32 + 0.5 - c.dy) / c.ky - 0.5;
            for x in 0..w {
                let k = cover(x, y);
                if k <= 0.0 {
                    continue;
                }
                let mx = c.x as f32 + (x as f32 + 0.5 - c.dx) / c.kx - 0.5;
                let [b, g, r] = self.sample(mx, my);
                let ch = |v: f32| (v * k).round() as u32;
                out[(y * w + x) as usize] = ch(b) | ch(g) << 8 | ch(r) << 16 | ch(255.0) << 24;
            }
        }
        Some(out)
    }

    /// Muestra bilineal (B, G, R) en coordenadas continuas del mapa, con los
    /// bordes extendidos.
    fn sample(&self, x: f32, y: f32) -> [f32; 3] {
        let (mw, mh) = (self.w as usize, self.h as usize);
        let x = x.clamp(0.0, (mw - 1) as f32);
        let y = y.clamp(0.0, (mh - 1) as f32);
        let (x0, y0) = (x as usize, y as usize);
        let (x1, y1) = ((x0 + 1).min(mw - 1), (y0 + 1).min(mh - 1));
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let p = |x: usize, y: usize, k: usize| self.px[(y * mw + x) * 4 + k] as f32;
        std::array::from_fn(|k| {
            let top = p(x0, y0, k) * (1.0 - fx) + p(x1, y0, k) * fx;
            let bottom = p(x0, y1, k) * (1.0 - fx) + p(x1, y1, k) * fx;
            top * (1.0 - fy) + bottom * fy
        })
    }
}

/// Compone `under` debajo de los píxeles ya dibujados de `dst` (ambos BGRA
/// premultiplicado, `w` píxeles por fila), solo en el rectángulo `r`:
/// `dst = dst + under × (1 − alfa de dst)`.
pub fn compose_under(dst: &mut [u32], under: &[u32], w: usize, r: RECT) {
    for y in r.top.max(0) as usize..r.bottom.max(0) as usize {
        let row = y * w;
        for x in r.left.max(0) as usize..(r.right.max(0) as usize).min(w) {
            let (d, u) = (dst[row + x], under[row + x]);
            let rest = 255 - (d >> 24);
            if rest == 0 || u == 0 {
                continue;
            }
            let mut out = 0;
            for shift in [0, 8, 16, 24] {
                let (dc, uc) = ((d >> shift) & 0xFF, (u >> shift) & 0xFF);
                out |= (dc + (uc * rest + 127) / 255).min(255) << shift;
            }
            dst[row + x] = out;
        }
    }
}

/// Qué parte de la imagen se ve y a qué tamaño hay que escalarla para que
/// esa parte llene el mapa: se escala la imagen entera a `sw` × `sh` y se
/// copia el rectángulo del mapa a partir de (`ox`, `oy`).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Placement {
    sw: u32,
    sh: u32,
    ox: u32,
    oy: u32,
}

/// `img`, `mon` y `map` son anchos y altos en píxeles.
fn placement(fit: Fit, img: (u32, u32), mon: (u32, u32), map: (u32, u32)) -> Option<Placement> {
    if [img.0, img.1, mon.0, mon.1, map.0, map.1].contains(&0) {
        return None;
    }
    let (iw, ih) = (img.0 as f64, img.1 as f64);
    // Parte visible de la imagen, en sus píxeles.
    let (vx, vy, vw, vh) = match fit {
        Fit::Stretch => (0.0, 0.0, iw, ih),
        // Rellenar: escala que cubre el monitor sin deformar, centrada.
        Fit::Fill => {
            let s = (mon.0 as f64 / iw).max(mon.1 as f64 / ih);
            let (vw, vh) = (mon.0 as f64 / s, mon.1 as f64 / s);
            ((iw - vw) / 2.0, (ih - vh) / 2.0, vw, vh)
        }
    };
    let (kx, ky) = (map.0 as f64 / vw, map.1 as f64 / vh);
    let sw = ((iw * kx).round() as u32).max(map.0);
    let sh = ((ih * ky).round() as u32).max(map.1);
    Some(Placement {
        sw,
        sh,
        ox: ((vx * kx).round() as u32).min(sw - map.0),
        oy: ((vy * ky).round() as u32).min(sh - map.1),
    })
}

fn crop(mon: RECT, map: (u32, u32), pos: POINT, size: SIZE) -> Option<Crop> {
    let (mw, mh) = (mon.right - mon.left, mon.bottom - mon.top);
    if mw <= 0 || mh <= 0 || size.cx <= 0 || size.cy <= 0 {
        return None;
    }
    // Píxeles del mapa por píxel de monitor.
    let (sx, sy) = (map.0 as f32 / mw as f32, map.1 as f32 / mh as f32);
    let fx = (pos.x - mon.left) as f32 * sx;
    let fy = (pos.y - mon.top) as f32 * sy;
    let fr = (pos.x + size.cx - mon.left) as f32 * sx;
    let fb = (pos.y + size.cy - mon.top) as f32 * sy;
    let span = |lo: f32, hi: f32, max: u32| {
        let a = ((lo.floor() - 1.0).max(0.0) as u32).min(max);
        let b = ((hi.ceil() + 1.0).max(0.0) as u32).min(max);
        (b > a).then_some((a, b))
    };
    let (x0, x1) = span(fx, fr, map.0)?;
    let (y0, y1) = span(fy, fb, map.1)?;
    Some(Crop {
        x: x0,
        y: y0,
        w: x1 - x0,
        h: y1 - y0,
        kx: 1.0 / sx,
        ky: 1.0 / sy,
        dx: x0 as f32 / sx + (mon.left - pos.x) as f32,
        dy: y0 as f32 / sy + (mon.top - pos.y) as f32,
    })
}

/// Decodifica el fondo ya reducido a `map` y compuesto sobre su color.
fn decode(wp: &Wallpaper, mon: (u32, u32), map: (u32, u32)) -> Result<Vec<u8>> {
    unsafe {
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let dec = wic.CreateDecoderFromFilename(
            &wp.path,
            None,
            GENERIC_READ,
            WICDecodeMetadataCacheOnDemand,
        )?;
        let frame = dec.GetFrame(0)?;
        let (mut iw, mut ih) = (0, 0);
        frame.GetSize(&mut iw, &mut ih)?;
        let p = placement(wp.fit, (iw, ih), mon, map).ok_or_else(|| Error::from(E_FAIL))?;
        // El escalador va directo sobre el decodificador: así WIC puede
        // decodificar ya reducido (p. ej. el JPEG, por bloques DCT) sin
        // tener nunca la imagen completa en memoria.
        let scaler = wic.CreateBitmapScaler()?;
        scaler.Initialize(&frame, p.sw, p.sh, WICBitmapInterpolationModeFant)?;
        let conv = wic.CreateFormatConverter()?;
        conv.Initialize(
            &scaler,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )?;
        let mut px = vec![0u8; map.0 as usize * map.1 as usize * 4];
        let rect = WICRect {
            X: p.ox as i32,
            Y: p.oy as i32,
            Width: map.0 as i32,
            Height: map.1 as i32,
        };
        conv.CopyPixels(&rect, map.0 * 4, &mut px)?;
        over_color(&mut px, wp.color);
        Ok(px)
    }
}

/// Compone píxeles BGRA premultiplicados sobre un color opaco (0x00BBGGRR).
fn over_color(px: &mut [u8], color: COLORREF) {
    let c = color.0;
    let bgr = [(c >> 16) as u8, (c >> 8) as u8, c as u8];
    for p in px.as_chunks_mut::<4>().0 {
        let rest = 255 - p[3] as u32;
        for k in 0..3 {
            p[k] = (p[k] as u32 + (bgr[k] as u32 * rest + 127) / 255).min(255) as u8;
        }
        p[3] = 255;
    }
}

/// Desenfoque de caja separable de radio `r`, repetido `passes` veces, sobre
/// BGRA de `w` × `h`. Los bordes se extienden (se repite el último píxel).
pub fn box_blur(px: &mut [u8], w: usize, h: usize, r: usize, passes: usize) {
    debug_assert_eq!(px.len(), w * h * 4);
    if w == 0 || h == 0 || r == 0 {
        return;
    }
    let mut tmp = vec![0u8; px.len()];
    for _ in 0..passes {
        for y in 0..h {
            blur_line(px, &mut tmp, y * w * 4, 4, w, r);
        }
        for x in 0..w {
            blur_line(&tmp, px, x * 4, w * 4, h, r);
        }
    }
}

/// Media móvil de `2r + 1` muestras a lo largo de una línea de `n` píxeles
/// que empieza en `start` con `step` bytes entre píxeles.
fn blur_line(src: &[u8], dst: &mut [u8], start: usize, step: usize, n: usize, r: usize) {
    let at =
        |i: isize, c: usize| src[start + (i.clamp(0, n as isize - 1) as usize) * step + c] as u32;
    let d = 2 * r as u32 + 1;
    let r = r as isize;
    for c in 0..4 {
        let mut sum: u32 = (-r..=r).map(|i| at(i, c)).sum();
        for i in 0..n as isize {
            dst[start + i as usize * step + c] = ((sum + d / 2) / d) as u8;
            sum = sum + at(i + r + 1, c) - at(i - r, c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MON: (u32, u32) = (1920, 1200);
    const MAP: (u32, u32) = (240, 150);

    #[test]
    fn stretch_uses_whole_image() {
        let p = placement(Fit::Stretch, (3000, 2000), MON, MAP).unwrap();
        assert_eq!(
            p,
            Placement {
                sw: 240,
                sh: 150,
                ox: 0,
                oy: 0
            }
        );
    }

    #[test]
    fn fill_crops_centered() {
        // Cuadrada en 16:10: sobra alto, se recorta arriba y abajo por igual.
        let p = placement(Fit::Fill, (1920, 1920), MON, MAP).unwrap();
        assert_eq!(
            p,
            Placement {
                sw: 240,
                sh: 240,
                ox: 0,
                oy: 45
            }
        );
        // Muy ancha: sobra ancho. Escala 1,2 → se ven 1600 × 1000 desde x = 1200.
        let p = placement(Fit::Fill, (4000, 1000), MON, MAP).unwrap();
        assert_eq!(
            p,
            Placement {
                sw: 600,
                sh: 150,
                ox: 180,
                oy: 0
            }
        );
        // Más pequeña que el monitor: se amplía igual.
        let p = placement(Fit::Fill, (960, 600), MON, MAP).unwrap();
        assert_eq!((p.sw, p.sh, p.ox, p.oy), (240, 150, 0, 0));
    }

    #[test]
    fn placement_rejects_empty() {
        assert_eq!(placement(Fit::Fill, (0, 100), MON, MAP), None);
        assert_eq!(placement(Fit::Stretch, (100, 100), MON, (0, 10)), None);
    }

    #[test]
    fn widget_crop() {
        let mon = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1200,
        };
        let c = crop(
            mon,
            MAP,
            POINT { x: 1636, y: 24 },
            SIZE { cx: 260, cy: 120 },
        )
        .unwrap();
        // 1636 / 8 = 204,5 → desde 203 (un píxel de margen); 1896 / 8 = 237 → hasta 238.
        assert_eq!((c.x, c.y, c.w, c.h), (203, 2, 35, 17));
        assert_eq!((c.kx, c.ky), (8.0, 8.0));
        // El píxel 0 del widget cae en 1,5 del recorte (204,5 del mapa).
        assert_eq!((c.dx, c.dy), (-12.0, -8.0));
        assert_eq!(1.5 * c.kx + c.dx, 0.0);
    }

    #[test]
    fn crop_clamps_to_monitor() {
        let mon = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1200,
        };
        // Pegado a la esquina inferior derecha: el margen no sale del mapa.
        let c = crop(
            mon,
            MAP,
            POINT { x: 1660, y: 1080 },
            SIZE { cx: 260, cy: 120 },
        )
        .unwrap();
        assert_eq!((c.x + c.w, c.y + c.h), MAP);
        // Fuera del monitor: no hay recorte.
        let off = crop(mon, MAP, POINT { x: 2000, y: 0 }, SIZE { cx: 100, cy: 100 });
        assert_eq!(off, None);
        // Monitor con origen desplazado.
        let mon2 = RECT {
            left: -1920,
            top: 0,
            right: 0,
            bottom: 1200,
        };
        let c = crop(mon2, MAP, POINT { x: -1920, y: 0 }, SIZE { cx: 80, cy: 80 }).unwrap();
        assert_eq!((c.x, c.y, c.dx, c.dy), (0, 0, 0.0, 0.0));
    }

    fn gray(w: usize, h: usize, f: impl Fn(usize, usize) -> u8) -> Vec<u8> {
        let mut px = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let v = f(x, y);
                px[(y * w + x) * 4..][..4].copy_from_slice(&[v, v, v, 255]);
            }
        }
        px
    }

    #[test]
    fn blur_keeps_flat_color() {
        let mut px = gray(16, 9, |_, _| 77);
        let orig = px.clone();
        box_blur(&mut px, 16, 9, 3, 3);
        assert_eq!(px, orig);
    }

    #[test]
    fn blur_spreads_symmetrically() {
        let (w, h) = (31, 31);
        let mut px = gray(w, h, |x, y| if (x, y) == (15, 15) { 255 } else { 0 });
        box_blur(&mut px, w, h, 3, 3);
        let v = |x: usize, y: usize| px[(y * w + x) * 4];
        // El punto se reparte: el centro baja, el entorno sube, y es simétrico.
        assert!(v(15, 15) < 255 && v(15, 15) > 0);
        assert!(v(18, 15) > 0);
        assert_eq!(v(12, 15), v(18, 15));
        assert_eq!(v(15, 12), v(15, 18));
        assert_eq!(v(12, 12), v(18, 18));
        // Decrece al alejarse, y lejos (más de 3 × 3 px) no llega nada.
        assert!(v(15, 15) >= v(16, 15) && v(16, 15) >= v(17, 15));
        assert_eq!(v(25, 15), 0);
        // El alfa no cambia.
        assert!(px.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
    }

    #[test]
    fn blur_extends_edges() {
        // Mitad negra, mitad blanca: los extremos no se oscurecen ni aclaran
        // por el borde, y la transición queda monótona.
        let (w, h) = (20, 4);
        let mut px = gray(w, h, |x, _| if x < 10 { 0 } else { 255 });
        box_blur(&mut px, w, h, 2, 3);
        let row: Vec<u8> = (0..w).map(|x| px[x * 4]).collect();
        assert_eq!((row[0], row[w - 1]), (0, 255));
        assert!(row.windows(2).all(|p| p[0] <= p[1]));
        assert!(row[9] > 0 && row[10] < 255);
    }

    #[test]
    fn composes_over_color() {
        // Transparente → el color; opaco → igual; medio → mezcla.
        let mut px = vec![0, 0, 0, 0, 10, 20, 30, 255, 0, 0, 64, 128];
        over_color(&mut px, COLORREF(0x00_FF_80_00)); // azul FF, verde 80, rojo 00
        assert_eq!(&px[0..4], &[255, 128, 0, 255]);
        assert_eq!(&px[4..8], &[10, 20, 30, 255]);
        assert_eq!(&px[8..12], &[127, 64, 64, 255]);
    }

    /// Mapa de 240 × 150 para un monitor de 1920 × 1200, con un degradado
    /// horizontal en azul (x) y vertical en verde (y).
    fn ramp_backdrop() -> Backdrop {
        let (w, h) = MAP;
        let mut px = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                px[i..i + 4].copy_from_slice(&[x as u8, y as u8, 0, 255]);
            }
        }
        Backdrop {
            wallpaper: Wallpaper {
                path: HSTRING::new(),
                fit: Fit::Fill,
                color: COLORREF(0),
                monitor: RECT {
                    left: 0,
                    top: 0,
                    right: 1920,
                    bottom: 1200,
                },
                stamp: None,
            },
            w,
            h,
            px,
        }
    }

    #[test]
    fn under_samples_what_is_below() {
        let b = ramp_backdrop();
        let pos = POINT { x: 800, y: 400 };
        let u = b
            .under(
                pos,
                SIZE { cx: 16, cy: 8 },
                |x, _| if x == 0 { 0.0 } else { 1.0 },
            )
            .unwrap();
        let px = |x: usize, y: usize| u[y * 16 + x];
        // Píxel (8, 4) del widget = (808,5; 404,5) en pantalla = (100,5…; 50,5…)
        // en el mapa con centros en ,5 → azul ≈ 100,6 → 101, verde ≈ 50.
        assert_eq!(px(8, 4) & 0xFF, 101);
        assert_eq!((px(8, 4) >> 8) & 0xFF, 50);
        assert_eq!(px(8, 4) >> 24, 255);
        // Sin cobertura, transparente.
        assert_eq!(px(0, 4), 0);
        // Crece hacia la derecha y hacia abajo.
        assert!(px(15, 4) & 0xFF > px(1, 4) & 0xFF);
        assert!((px(8, 7) >> 8) & 0xFF >= (px(8, 0) >> 8) & 0xFF);
        // Un widget fuera del monitor no tiene fondo.
        assert!(
            b.under(POINT { x: 5000, y: 0 }, SIZE { cx: 8, cy: 8 }, |_, _| 1.0)
                .is_none()
        );
    }

    #[test]
    fn composes_under_only_in_rect() {
        let under = vec![0xFF_40_80_C0u32; 4];
        // Transparente, opaco, medio (alfa 128) y sin tocar (fuera del rectángulo).
        let mut dst = vec![0, 0xFF_01_02_03, 0x80_10_10_10, 0];
        let r = RECT {
            left: 0,
            top: 0,
            right: 3,
            bottom: 1,
        };
        compose_under(&mut dst, &under, 4, r);
        assert_eq!(dst[0], 0xFF_40_80_C0);
        assert_eq!(dst[1], 0xFF_01_02_03);
        // 0x10 + 0x40 × 127/255 = 16 + 32; 16 + 64 = 80; 16 + 96 = 112; alfa 255.
        assert_eq!(dst[2], 0xFF_30_50_70);
        assert_eq!(dst[3], 0);
    }
}
