//! Fondo del panel glass: el fondo de escritorio del monitor principal,
//! reducido y desenfocado.
//!
//! Con un fondo animado (Wallpaper Engine, Lively…) no se lee la imagen de
//! Windows, que no es lo que se ve, sino una captura de la pantalla: ver la
//! sección «Fondos animados» más abajo.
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
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmFlush, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::CreateEventW;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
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
    source: Source,
    /// Monitor principal, en píxeles físicos.
    monitor: RECT,
    w: u32,
    h: u32,
    px: Vec<u8>,
}

/// De dónde sale el mapa.
#[derive(Clone, Debug, PartialEq)]
enum Source {
    /// La imagen de fondo de Windows.
    Image(Wallpaper),
    /// Una captura de lo que se ve detrás de los widgets, con un fondo animado
    /// (Wallpaper Engine, Lively…), del que Windows no sabe nada.
    Live(std::time::Instant),
    /// La última captura de una sesión anterior, leída del disco al arrancar
    /// (ver [`save_capture`]): mejor que el panel liso hasta la primera
    /// captura, que la sustituye en cuanto se pueda.
    Saved,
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

/// Resultado de [`update`].
#[derive(Clone, Copy, Debug, Default)]
pub struct Update {
    /// El mapa es otro: hay que repintar los paneles.
    pub changed: bool,
    /// Hay un fondo animado: conviene volver a intentarlo más tarde (ver
    /// [`LIVE_RETRY_MS`]).
    pub live: bool,
}

/// Con un fondo animado, cada cuánto se intenta capturar y a partir de qué
/// edad se rehace la captura.
pub const LIVE_RETRY_MS: u32 = 60_000;
const LIVE_MAX_AGE: std::time::Duration = std::time::Duration::from_secs(60);
/// Al mostrarse el escritorio se captura otra vez, salvo que la última
/// captura sea así de reciente (el aviso puede llegar repetido).
const LIVE_MIN_AGE: std::time::Duration = std::time::Duration::from_secs(2);

/// Pone al día `current` con lo que hay detrás de los widgets. `scale` son
/// los ppp / 96.
///
/// - Con la imagen de fondo de Windows, la vuelve a leer y rehace el mapa
///   solo si cambió (imagen, modo, color, monitor o fecha del archivo). COM
///   se abre solo durante la llamada: dejarlo abierto todo el proceso
///   mantiene cargados WIC y sus búferes (unos 1,6 MB más de memoria privada
///   medidos, frente a ~0,2 MB así).
/// - Con un fondo animado, Windows no sabe qué se ve: se captura la pantalla
///   (ver [`capture`]) si nada tapa los widgets y no hay captura, tiene más
///   de un minuto o `desktop_shown` (el usuario acaba de mostrar el
///   escritorio: lo que hay detrás puede ser otro fondo). `ours` son las ventanas propias, que se excluyen de la
///   captura; `None` si ahora no se puede capturar (al cargar, antes de que
///   existan).
pub fn update(
    current: &mut Option<Backdrop>,
    scale: f32,
    ours: Option<&[HWND]>,
    desktop_shown: bool,
) -> Update {
    if live_wallpaper() {
        let stale = match current.as_ref().map(|b| &b.source) {
            Some(Source::Live(at)) => {
                let limit = if desktop_shown {
                    LIVE_MIN_AGE
                } else {
                    LIVE_MAX_AGE
                };
                at.elapsed() >= limit
            }
            _ => true,
        };
        let mut changed = false;
        if stale && let Some(b) = ours.and_then(|o| capture(scale, o)) {
            save_capture(&b);
            *current = Some(b);
            changed = true;
        } else if matches!(current.as_ref().map(|b| &b.source), Some(Source::Image(_))) {
            // La imagen de Windows no es lo que se ve: mejor la última
            // captura guardada, o el panel liso, hasta que haya una nueva.
            *current = load_capture(scale);
            changed = true;
        } else if current.is_none()
            && let Some(b) = load_capture(scale)
        {
            // Al arrancar: la de la sesión anterior.
            *current = Some(b);
            changed = true;
        }
        return Update {
            changed,
            live: true,
        };
    }
    let _com = ComScope::new();
    let wp = query();
    let same = match (current.as_ref().map(|b| &b.source), wp.as_ref()) {
        (Some(Source::Image(a)), Some(b)) => a == b,
        (None, None) => true,
        _ => false,
    };
    if same {
        return Update::default();
    }
    // Se suelta el mapa viejo antes de crear el nuevo.
    *current = None;
    *current = wp.and_then(|wp| Backdrop::build(wp, scale));
    Update {
        changed: true,
        live: false,
    }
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

/// El fondo del monitor principal en pequeño y sin desenfocar, BGRA opaco, con
/// su ancho y su alto. Con un fondo animado, la última captura (que sí lo
/// está). Solo para los procesos hijo de `share`. Pide COM en marcha.
pub fn small(w: u32) -> Option<(Vec<u8>, u32, u32)> {
    if live_wallpaper() {
        let b = load_capture(system_scale())?;
        return Some((b.px, b.w, b.h));
    }
    let wp = query()?;
    let (mw, mh) = (
        (wp.monitor.right - wp.monitor.left) as u32,
        (wp.monitor.bottom - wp.monitor.top) as u32,
    );
    let h = (w * mh / mw.max(1)).clamp(1, MAX_SIDE);
    Some((decode(&wp, (mw, mh), (w, h)).ok()?, w, h))
}

/// La escala del sistema, para un proceso hijo.
fn system_scale() -> f32 {
    unsafe { windows::Win32::UI::HiDpi::GetDpiForSystem() as f32 / 96.0 }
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
            monitor: wallpaper.monitor,
            source: Source::Image(wallpaper),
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
        let c = crop(self.monitor, (self.w, self.h), pos, size)?;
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

// --- Fondos animados ---------------------------------------------------------
//
// Wallpaper Engine, Lively y similares dibujan un vídeo o una escena en una
// ventana suya metida detrás de los iconos del escritorio (en Windows 11
// 24H2, `Progman` → `WorkerW` → su ventana; antes, un `WorkerW` de primer
// nivel). Windows sigue teniendo su imagen de fondo, que no es lo que se ve.
//
// `PrintWindow` sobre esa ventana da negro (dibuja con la GPU). Lo que sí
// funciona es copiar la pantalla, reducida al tamaño del mapa, con las
// ventanas propias marcadas con `WDA_EXCLUDEFROMCAPTURE`: Windows las quita
// de la copia, pero no de la pantalla. La copia solo vale si ninguna otra
// ventana tapa los widgets (con el margen del desenfoque); si no, se espera
// al siguiente intento.

/// Hay una ventana de otro proceso dentro de la del escritorio: un fondo
/// animado.
pub fn live_wallpaper() -> bool {
    unsafe {
        let Ok(progman) = FindWindowW(w!("Progman"), None) else {
            return false;
        };
        let mut shell = 0u32;
        GetWindowThreadProcessId(progman, Some(&mut shell));
        let mut found = (shell, false);
        let arg = LPARAM(&mut found as *mut (u32, bool) as isize);
        let _ = EnumChildWindows(Some(progman), Some(foreign_child), arg);
        if !found.1 {
            let _ = EnumWindows(Some(foreign_worker), arg);
        }
        found.1
    }
}

/// Para `EnumChildWindows`: ¿ventana visible de otro proceso que el shell?
extern "system" fn foreign_child(h: HWND, arg: LPARAM) -> BOOL {
    unsafe {
        let found = &mut *(arg.0 as *mut (u32, bool));
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, Some(&mut pid));
        if pid != found.0 && IsWindowVisible(h).as_bool() {
            found.1 = true;
            return FALSE;
        }
        TRUE
    }
}

/// Para `EnumWindows`: mira dentro de cada `WorkerW` de primer nivel.
extern "system" fn foreign_worker(h: HWND, arg: LPARAM) -> BOOL {
    unsafe {
        if class_is(h, "WorkerW") {
            let _ = EnumChildWindows(Some(h), Some(foreign_child), arg);
            if (*(arg.0 as *const (u32, bool))).1 {
                return FALSE;
            }
        }
        TRUE
    }
}

fn class_is(h: HWND, name: &str) -> bool {
    let mut buf = [0u16; 32];
    let n = unsafe { GetClassNameW(h, &mut buf) };
    n > 0 && String::from_utf16_lossy(&buf[..n as usize]) == name
}

/// Monitor principal y su área de trabajo, en píxeles físicos.
fn primary() -> Option<(RECT, RECT)> {
    unsafe {
        let mon = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        GetMonitorInfoW(mon, &mut info)
            .as_bool()
            .then_some((info.rcMonitor, info.rcWork))
    }
}

/// Captura lo que se ve en el monitor principal sin las ventanas `ours`,
/// reducida y desenfocada. `None` si algo tapa un widget o si falla.
fn capture(scale: f32, ours: &[HWND]) -> Option<Backdrop> {
    let (monitor, work) = primary()?;
    // Lo que el desenfoque mezcla alrededor de cada widget.
    let margin = (BLUR_RADIUS * BLUR_PASSES) as f32 * DIVISOR * scale;
    let visible: Vec<HWND> = ours
        .iter()
        .copied()
        .filter(|&h| unsafe { IsWindowVisible(h).as_bool() })
        .collect();
    let fg = unsafe { GetForegroundWindow() };
    if visible
        .iter()
        .any(|&h| covered(h, ours, margin as i32, work, monitor, fg))
    {
        return None;
    }
    let (mw, mh) = (monitor.right - monitor.left, monitor.bottom - monitor.top);
    let side = |px: i32| ((px as f32 / (DIVISOR * scale)).ceil() as u32).clamp(1, MAX_SIDE);
    let (w, h) = (side(mw), side(mh));
    unsafe {
        // Se marcan todas; si alguna no se deja, no se captura.
        let marked: Vec<HWND> = visible
            .iter()
            .copied()
            .take_while(|&h| SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE).is_ok())
            .collect();
        let px = if marked.len() == visible.len() {
            // Que el compositor aplique la marca antes de copiar.
            let _ = DwmFlush();
            grab(monitor, w, h)
        } else {
            None
        };
        for h in marked {
            let _ = SetWindowDisplayAffinity(h, WDA_NONE);
        }
        let mut px = px?;
        box_blur(&mut px, w as usize, h as usize, BLUR_RADIUS, BLUR_PASSES);
        Some(Backdrop {
            source: Source::Live(std::time::Instant::now()),
            monitor,
            w,
            h,
            px,
        })
    }
}

// --- Última captura en disco ----------------------------------------------
//
// Al arrancar con un fondo animado, lo normal es que haya ventanas encima de
// los widgets y no se pueda capturar: el panel saldría liso hasta que se vea
// el escritorio. Por eso se guarda el mapa de la última captura (ya reducido
// y desenfocado: unos 130 KB a 1920 × 1080 y 100 %) en
// `%LOCALAPPDATA%\Harusaka\captura-glass.bin`, y se usa al arrancar si es del
// mismo monitor y tamaño.
//
// Formato: `HGL1`, el monitor (cuatro i32), ancho y alto del mapa (u32) y los
// píxeles BGRA (ancho × alto × 4 bytes), todo en little endian.

const SAVED_MAGIC: &[u8; 4] = b"HGL1";
const SAVED_HEAD: usize = 4 + 4 * 4 + 2 * 4;
/// Como mucho una escritura cada tanto (la primera captura de la sesión
/// siempre se guarda): con el escritorio a la vista se captura cada minuto.
const SAVE_EVERY: std::time::Duration = std::time::Duration::from_secs(10 * 60);

thread_local! {
    static LAST_SAVE: std::cell::Cell<Option<std::time::Instant>> =
        const { std::cell::Cell::new(None) };
}

fn saved_path() -> Option<std::path::PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    Some(
        std::path::PathBuf::from(base)
            .join("Harusaka")
            .join("captura-glass.bin"),
    )
}

/// Guarda `b` en disco, si toca (ver [`SAVE_EVERY`]). Un error solo hace
/// que al próximo arranque el panel salga liso, como antes.
fn save_capture(b: &Backdrop) {
    let due = LAST_SAVE.get().is_none_or(|t| t.elapsed() >= SAVE_EVERY);
    let Some(path) = saved_path().filter(|_| due) else {
        return;
    };
    LAST_SAVE.set(Some(std::time::Instant::now()));
    let write = || -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        // Aparte y con cambio de nombre: nunca un archivo a medias.
        let tmp = path.with_extension("bin.tmp");
        std::fs::write(&tmp, b.to_bytes())?;
        std::fs::rename(&tmp, &path)
    };
    let _ = write();
}

/// La captura guardada, si es del monitor principal actual y del tamaño de
/// mapa que toca a esta escala.
fn load_capture(scale: f32) -> Option<Backdrop> {
    let path = saved_path()?;
    let max = SAVED_HEAD as u64 + u64::from(MAX_SIDE) * u64::from(MAX_SIDE) * 4;
    if std::fs::metadata(&path).ok()?.len() > max {
        return None;
    }
    let bytes = std::fs::read(&path).ok()?;
    let (monitor, _) = primary()?;
    let (mw, mh) = (monitor.right - monitor.left, monitor.bottom - monitor.top);
    let side = |px: i32| ((px as f32 / (DIVISOR * scale)).ceil() as u32).clamp(1, MAX_SIDE);
    Backdrop::from_bytes(&bytes, monitor, side(mw), side(mh))
}

impl Backdrop {
    fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(SAVED_HEAD + self.px.len());
        out.extend_from_slice(SAVED_MAGIC);
        let m = self.monitor;
        for v in [m.left, m.top, m.right, m.bottom] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(&self.w.to_le_bytes());
        out.extend_from_slice(&self.h.to_le_bytes());
        out.extend_from_slice(&self.px);
        out
    }

    /// Lee lo que escribió [`Backdrop::to_bytes`], solo si es del monitor
    /// `monitor` y de `w × h`; si no (otro monitor, otra escala, archivo
    /// cortado o ajeno), `None`. Los píxeles se dejan opacos.
    fn from_bytes(bytes: &[u8], monitor: RECT, w: u32, h: u32) -> Option<Self> {
        let (head, px) = bytes.split_at_checked(SAVED_HEAD)?;
        let int = |k: usize| i32::from_le_bytes(head[k..k + 4].try_into().unwrap());
        let saved_monitor = RECT {
            left: int(4),
            top: int(8),
            right: int(12),
            bottom: int(16),
        };
        let (sw, sh) = (int(20) as u32, int(24) as u32);
        if &head[..4] != SAVED_MAGIC
            || saved_monitor != monitor
            || (sw, sh) != (w, h)
            || px.len() != w as usize * h as usize * 4
        {
            return None;
        }
        let mut px = px.to_vec();
        for p in px.as_chunks_mut::<4>().0 {
            p[3] = 255;
        }
        Some(Self {
            source: Source::Saved,
            monitor,
            w,
            h,
            px,
        })
    }
}

/// ¿Se ve la parte `part` (en píxeles de la ventana) del widget? No, si algo
/// ajeno a `ours` la tapa, aunque sea un poco.
pub fn shows(widget: HWND, ours: &[HWND], part: RECT) -> bool {
    unsafe {
        let mut r = RECT::default();
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !IsWindowVisible(widget).as_bool()
            || GetWindowRect(widget, &mut r).is_err()
            || !GetMonitorInfoW(
                MonitorFromWindow(widget, MONITOR_DEFAULTTONEAREST),
                &mut info,
            )
            .as_bool()
        {
            return false;
        }
        let area = RECT {
            left: r.left + part.left,
            top: r.top + part.top,
            right: r.left + part.right,
            bottom: r.top + part.bottom,
        };
        !under_other(widget, ours, &area, info.rcMonitor, GetForegroundWindow())
    }
}

/// ¿Alguna ventana ajena, por encima de `widget`, tapa su rectángulo
/// ampliado en `margin` (recortado al área de trabajo)?
fn covered(widget: HWND, ours: &[HWND], margin: i32, work: RECT, monitor: RECT, fg: HWND) -> bool {
    unsafe {
        let mut r = RECT::default();
        if GetWindowRect(widget, &mut r).is_err() {
            return true;
        }
        let area = RECT {
            left: (r.left - margin).max(work.left),
            top: (r.top - margin).max(work.top),
            right: (r.right + margin).min(work.right),
            bottom: (r.bottom + margin).min(work.bottom),
        };
        under_other(widget, ours, &area, monitor, fg)
    }
}

/// ¿Alguna ventana ajena, por encima de `widget`, tapa `area` (en pantalla)?
fn under_other(widget: HWND, ours: &[HWND], area: &RECT, monitor: RECT, fg: HWND) -> bool {
    unsafe {
        let mut next = GetWindow(widget, GW_HWNDPREV);
        // Límite por si el orden cambia mientras se recorre.
        for _ in 0..10_000 {
            let Ok(h) = next else {
                return false;
            };
            if !ours.contains(&h) && hides(h, area, monitor, fg) {
                return true;
            }
            next = GetWindow(h, GW_HWNDPREV);
        }
        true
    }
}

/// ¿La ventana `h` se ve encima de `area`? No cuentan las invisibles,
/// minimizadas u ocultas por el sistema (escritorios virtuales, apps de la
/// Store suspendidas), las que dejan pasar el ratón (superposiciones como
/// las de los juegos) ni las del propio escritorio. Tampoco las «siempre
/// encima» que ocupan el monitor entero sin ser la ventana activa: son
/// superposiciones transparentes (algunas apps hechas con Tauri o Electron
/// tienen una siempre abierta). Un juego o un vídeo a pantalla completa sí
/// cuenta, porque es la ventana activa.
fn hides(h: HWND, area: &RECT, monitor: RECT, fg: HWND) -> bool {
    unsafe {
        if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() {
            return false;
        }
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(
            h,
            DWMWA_CLOAKED,
            (&mut cloaked as *mut u32).cast(),
            size_of::<u32>() as u32,
        );
        if cloaked != 0 {
            return false;
        }
        let ex = GetWindowLongW(h, GWL_EXSTYLE) as u32;
        if ex & WS_EX_TRANSPARENT.0 != 0 || class_is(h, "Progman") || class_is(h, "WorkerW") {
            return false;
        }
        let mut r = RECT::default();
        if GetWindowRect(h, &mut r).is_err() {
            return false;
        }
        let whole = r.left <= monitor.left
            && r.top <= monitor.top
            && r.right >= monitor.right
            && r.bottom >= monitor.bottom;
        if whole && ex & WS_EX_TOPMOST.0 != 0 && h != fg {
            return false;
        }
        r.left < area.right && area.left < r.right && r.top < area.bottom && area.top < r.bottom
    }
}

/// Copia la pantalla `monitor` reducida a `w × h` (BGRA, opaco).
unsafe fn grab(monitor: RECT, w: u32, h: u32) -> Option<Vec<u8>> {
    unsafe {
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w as i32,
                biHeight: -(h as i32), // de arriba abajo
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let dib = CreateDIBSection(Some(mem), &bmi, DIB_RGB_COLORS, &mut bits, None, 0);
        let mut out = None;
        if let Ok(dib) = dib {
            let old = SelectObject(mem, dib.into());
            // Media de cada bloque, no un píxel suelto: sin parpadeos.
            SetStretchBltMode(mem, HALFTONE);
            let _ = SetBrushOrgEx(mem, 0, 0, None);
            let ok = StretchBlt(
                mem,
                0,
                0,
                w as i32,
                h as i32,
                Some(screen),
                monitor.left,
                monitor.top,
                monitor.right - monitor.left,
                monitor.bottom - monitor.top,
                SRCCOPY,
            );
            if ok.as_bool() {
                let n = (w * h * 4) as usize;
                let mut px = std::slice::from_raw_parts(bits as *const u8, n).to_vec();
                for a in px.iter_mut().skip(3).step_by(4) {
                    *a = 255;
                }
                out = Some(px);
            }
            SelectObject(mem, old);
            let _ = DeleteObject(dib.into());
        }
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MON: (u32, u32) = (1920, 1200);
    const MAP: (u32, u32) = (240, 150);

    #[test]
    fn saved_capture_round_trip() {
        let monitor = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        let (w, h) = (4u32, 3u32);
        let px: Vec<u8> = (0..w * h * 4).map(|i| (i * 7) as u8).collect();
        let b = Backdrop {
            source: Source::Live(std::time::Instant::now()),
            monitor,
            w,
            h,
            px: px.clone(),
        };
        let bytes = b.to_bytes();
        let back = Backdrop::from_bytes(&bytes, monitor, w, h).unwrap();
        assert_eq!(back.source, Source::Saved);
        assert_eq!((back.w, back.h, back.monitor), (w, h, monitor));
        // Mismos colores; el alfa, opaco.
        for (a, b) in back.px.chunks(4).zip(px.chunks(4)) {
            assert_eq!(&a[..3], &b[..3]);
            assert_eq!(a[3], 255);
        }
        // Otro monitor, otra escala (otro tamaño de mapa), cortado o ajeno.
        let other = RECT {
            right: 2560,
            bottom: 1440,
            ..monitor
        };
        assert!(Backdrop::from_bytes(&bytes, other, w, h).is_none());
        assert!(Backdrop::from_bytes(&bytes, monitor, w + 1, h).is_none());
        assert!(Backdrop::from_bytes(&bytes[..bytes.len() - 1], monitor, w, h).is_none());
        assert!(Backdrop::from_bytes(&bytes[..10], monitor, w, h).is_none());
        let mut alien = bytes.clone();
        alien[0] = b'X';
        assert!(Backdrop::from_bytes(&alien, monitor, w, h).is_none());
    }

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
            source: Source::Live(std::time::Instant::now()),
            monitor: RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1200,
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
