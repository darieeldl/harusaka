//! Icono de la bandeja del sistema y su menú.
//!
//! El icono (el logo, ver [`glyph`]) se dibuja al tamaño exacto que pide el
//! sistema (sin recursos ni archivos), al arrancar, al cambiar la escala y al
//! pasar Windows de modo claro a oscuro o al revés. El menú se crea al
//! abrirlo y se destruye al cerrarlo. En reposo no hay temporizadores ni
//! animaciones: la bandeja solo despierta al proceso cuando el usuario
//! interactúa con el icono.

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::HiDpi::GetSystemMetricsForDpi;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

/// Mensaje con el que la bandeja avisa a la ventana anfitriona.
pub const CALLBACK_MSG: u32 = WM_APP + 1;
const ICON_ID: u32 = 1;

pub const CMD_RELOAD: u32 = 1;
pub const CMD_EXIT: u32 = 2;
pub const CMD_INSTALL: u32 = 3;
pub const CMD_LOCK: u32 = 4;
pub const CMD_STUDIO: u32 = 5;
/// «Descargar Harusaka x.y.z…» (hay una versión nueva, ver `update`).
pub const CMD_UPDATE: u32 = 6;
/// «Actualizar widgets (n)…»: hay widgets con versión nueva en el catálogo.
/// Abre Studio en los widgets con versión nueva.
pub const CMD_WIDGETS: u32 = 7;
/// «Quitar widget» → el widget `n` de la lista: `CMD_REMOVE + n`.
pub const CMD_REMOVE: u32 = 100;

/// Colores de los pétalos (arriba, derecha, abajo, izquierda), como en
/// `assets/logo/harusaka.svg`.
const PETALS: [u32; 4] = [0xE0709A, 0xC94A7C, 0xF09AB9, 0xF7C1D5];
/// Los mismos, más profundos, para la barra de tareas clara (ver
/// `assets/logo/harusaka-claro.svg`): el pétalo claro se perdía en ella.
const PETALS_LIGHT: [u32; 4] = [0xC24F7E, 0x9C2F5B, 0xD2648F, 0xDE86A8];

pub struct Tray {
    hwnd: HWND,
    icon: HICON,
    size: u32,
    light: bool,
}

impl Tray {
    pub fn new(hwnd: HWND, dpi: u32) -> Result<Self> {
        let size = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, dpi) }.max(16) as u32;
        let light = light_taskbar();
        let icon = make_icon(size, light)?;
        let tray = Self {
            hwnd,
            icon,
            size,
            light,
        };
        // Si el Explorador aún no está listo, el icono se añadirá al recibir
        // `TaskbarCreated`; no es un error fatal.
        tray.add();
        Ok(tray)
    }

    fn data(&self) -> NOTIFYICONDATAW {
        let mut d = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: ICON_ID,
            ..Default::default()
        };
        d.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        d
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    /// Cambió la escala: rehace el icono a su tamaño nuevo (nítido).
    pub fn set_dpi(&mut self, dpi: u32) {
        self.size = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, dpi) }.max(16) as u32;
        self.redraw();
    }

    /// Windows avisó de un cambio de tema: si la barra de tareas pasó de
    /// clara a oscura o al revés, rehace el icono con sus colores.
    pub fn theme_changed(&mut self) {
        let light = light_taskbar();
        if light != self.light {
            self.light = light;
            self.redraw();
        }
    }

    fn redraw(&mut self) {
        let Ok(icon) = make_icon(self.size, self.light) else {
            return;
        };
        let mut d = self.data();
        d.uFlags = NIF_ICON;
        d.hIcon = icon;
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &d);
            let _ = DestroyIcon(std::mem::replace(&mut self.icon, icon));
        }
    }

    /// Añade el icono. También se usa cuando el Explorador se reinicia.
    pub fn add(&self) -> bool {
        let mut d = self.data();
        d.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        d.uCallbackMessage = CALLBACK_MSG;
        d.hIcon = self.icon;
        let tip: Vec<u16> = "Harusaka".encode_utf16().collect();
        d.szTip[..tip.len()].copy_from_slice(&tip);
        unsafe {
            Shell_NotifyIconW(NIM_ADD, &d).as_bool()
                && Shell_NotifyIconW(NIM_SETVERSION, &d).as_bool()
        }
    }

    /// Aviso de Windows junto al icono (una notificación en Windows 11, que ya
    /// lleva el icono y el nombre de Harusaka). No suena y respeta el modo «No molestar». El clic
    /// llega como `NIN_BALLOONUSERCLICK`.
    pub fn notify(&self, title: &str, text: &str) {
        let mut d = self.data();
        d.uFlags = NIF_INFO;
        d.dwInfoFlags = NIIF_NONE | NIIF_NOSOUND | NIIF_RESPECT_QUIET_TIME;
        let put = |dst: &mut [u16], s: &str| {
            let room = dst.len() - 1;
            for (d, c) in dst.iter_mut().zip(s.encode_utf16().take(room)) {
                *d = c;
            }
        };
        put(&mut d.szInfoTitle, title);
        put(&mut d.szInfo, text);
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &d);
        }
    }

    /// Muestra el menú en `(x, y)` y devuelve la orden elegida (0 si ninguna).
    /// `widgets` son los nombres del submenú «Quitar widget»; `locked`, si
    /// las posiciones están bloqueadas; `newer`, una versión nueva de
    /// Harusaka, si la hay, y `widget_updates`, cuántos widgets tienen una
    /// versión nueva en el catálogo. Las novedades van arriba, sin avisar
    /// solas: se ven al abrir el menú.
    pub fn menu(
        &self,
        x: i32,
        y: i32,
        widgets: &[String],
        locked: bool,
        newer: Option<&str>,
        widget_updates: usize,
    ) -> u32 {
        unsafe {
            let Ok(menu) = CreatePopupMenu() else {
                return 0;
            };
            if let Some(v) = newer {
                let text = HSTRING::from(crate::tr!(
                    "Download Harusaka {v}…",
                    "Descargar Harusaka {v}…"
                ));
                let _ = AppendMenuW(menu, MF_STRING, CMD_UPDATE as usize, &text);
            }
            if widget_updates > 0 {
                let text = HSTRING::from(crate::tr!(
                    "Update widgets ({widget_updates})…",
                    "Actualizar widgets ({widget_updates})…"
                ));
                let _ = AppendMenuW(menu, MF_STRING, CMD_WIDGETS as usize, &text);
            }
            if newer.is_some() || widget_updates > 0 {
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
            }
            // El submenú se destruye con el menú que lo contiene.
            let remove = CreatePopupMenu().and_then(|sub| {
                for (n, name) in widgets.iter().enumerate() {
                    let text = HSTRING::from(crate::app::menu_text(name));
                    AppendMenuW(sub, MF_STRING, CMD_REMOVE as usize + n, &text)?;
                }
                Ok(sub)
            });
            let ok = AppendMenuW(
                menu,
                MF_STRING,
                CMD_STUDIO as usize,
                crate::lang::t(w!("Open Harusaka Studio"), w!("Abrir Harusaka Studio")),
            )
            // En negrita: es lo principal del menú.
            .and_then(|_| SetMenuDefaultItem(menu, CMD_STUDIO, 0))
            .and_then(|_| AppendMenuW(menu, MF_SEPARATOR, 0, None))
            .and_then(|_| {
                AppendMenuW(
                    menu,
                    MF_STRING,
                    CMD_INSTALL as usize,
                    crate::lang::t(w!("Install widget…"), w!("Instalar widget…")),
                )
            })
            .and_then(|_| {
                let sub = remove?;
                let flags = if widgets.is_empty() {
                    MF_POPUP | MF_GRAYED
                } else {
                    MF_POPUP
                };
                AppendMenuW(
                    menu,
                    flags,
                    sub.0 as usize,
                    crate::lang::t(w!("Remove widget"), w!("Quitar widget")),
                )
            })
            .and_then(|_| {
                AppendMenuW(
                    menu,
                    crate::app::lock_flag(locked),
                    CMD_LOCK as usize,
                    crate::app::lock_text(),
                )
            })
            .and_then(|_| {
                AppendMenuW(
                    menu,
                    MF_STRING,
                    CMD_RELOAD as usize,
                    crate::lang::t(w!("Reload widgets"), w!("Recargar widgets")),
                )
            })
            .and_then(|_| AppendMenuW(menu, MF_SEPARATOR, 0, None))
            .and_then(|_| {
                AppendMenuW(
                    menu,
                    MF_STRING,
                    CMD_EXIT as usize,
                    crate::lang::t(w!("Exit"), w!("Salir")),
                )
            });
            let mut cmd = 0;
            if ok.is_ok() {
                // Sin esto el menú no se cierra al hacer clic fuera.
                let _ = SetForegroundWindow(self.hwnd);
                cmd = TrackPopupMenuEx(
                    menu,
                    (TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN).0,
                    x,
                    y,
                    self.hwnd,
                    None,
                )
                .0 as u32;
                let _ = PostMessageW(Some(self.hwnd), WM_NULL, WPARAM(0), LPARAM(0));
            }
            let _ = DestroyMenu(menu);
            cmd
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &self.data());
            let _ = DestroyIcon(self.icon);
        }
    }
}

/// ¿La barra de tareas está en modo claro? (`SystemUsesLightTheme`, el tema
/// de Windows, no el de las aplicaciones). Sin el valor, oscura: la de
/// Windows 11 por defecto.
fn light_taskbar() -> bool {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    let mut v = 0u32;
    let mut len = size_of::<u32>() as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("SystemUsesLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut v as *mut u32).cast()),
            Some(&mut len),
        )
    };
    r.is_ok() && v != 0
}

/// Crea un icono de `size`×`size` a partir de [`glyph`].
fn make_icon(size: u32, light: bool) -> Result<HICON> {
    let px = glyph(size, light);
    let s = size as i32;
    unsafe {
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: s,
                biHeight: -s,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let color = CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0)?;
        std::ptr::copy_nonoverlapping(px.as_ptr(), bits.cast::<u32>(), px.len());
        // Máscara monocroma a cero: con color de 32 bpp manda el alfa.
        let stride = size.div_ceil(16) as usize * 2;
        let zeros = vec![0u8; stride * size as usize];
        let mask = CreateBitmap(s, s, 1, 1, Some(zeros.as_ptr().cast()));
        let info = ICONINFO {
            fIcon: true.into(),
            hbmMask: mask,
            hbmColor: color,
            ..Default::default()
        };
        let icon = CreateIconIndirect(&info);
        let _ = DeleteObject(color.into());
        let _ = DeleteObject(mask.into());
        icon
    }
}

/// Píxeles del logo (0xAARRGGBB, alfa directo, de arriba abajo): cuatro
/// pétalos, cuadrados redondeados girados 45°, como en
/// `assets/logo/harusaka.svg`. Hasta 24 px se usa la variante de
/// `harusaka-pequeno.svg`, con el hueco entre pétalos más ancho (si no, se
/// difumina). `light`: los colores para la barra de tareas clara. Escala a
/// cualquier ppp; cada píxel promedia 4 × 4 muestras.
pub fn glyph(size: u32, light: bool) -> Vec<u32> {
    // Mitad del lado del dibujo (`viewBox`) y el pétalo de arriba antes de
    // girar: de `lo` a `hi` en x e y.
    let (half, lo, hi) = if size <= 24 {
        (47.0, -32.0, -4.0)
    } else {
        (45.0, -30.0, -2.0)
    };
    let colors = if light { PETALS_LIGHT } else { PETALS };
    const N: u32 = 4;
    let step = 2.0 * half / size as f32;
    let k = std::f32::consts::FRAC_1_SQRT_2;
    let mut out = Vec::with_capacity((size * size) as usize);
    for y in 0..size {
        for x in 0..size {
            let mut hits = [0u32; 4];
            for sy in 0..N {
                for sx in 0..N {
                    let u = (x as f32 + (sx as f32 + 0.5) / N as f32) * step - half;
                    let v = (y as f32 + (sy as f32 + 0.5) / N as f32) * step - half;
                    // Deshace el giro de 45° del grupo (en pantalla, y hacia
                    // abajo: `rotate(45)` de SVG).
                    let (gx, gy) = (k * (u + v), k * (v - u));
                    if let Some(i) = petal(gx, gy, lo, hi) {
                        hits[i] += 1;
                    }
                }
            }
            let total: u32 = hits.iter().sum();
            if total == 0 {
                out.push(0);
                continue;
            }
            // El color, del pétalo (o pétalos, en el borde) que cubre el
            // píxel; el alfa, de cuánto lo cubre.
            let ch = |shift: u32| {
                let sum: u32 = (0..4).map(|i| hits[i] * (colors[i] >> shift & 0xFF)).sum();
                (sum + total / 2) / total
            };
            let a = (total * 255 + N * N / 2) / (N * N);
            out.push(a << 24 | ch(16) << 16 | ch(8) << 8 | ch(0));
        }
    }
    out
}

/// En qué pétalo cae el punto `(x, y)` (sin el giro del grupo): 0 arriba, 1
/// derecha, 2 abajo, 3 izquierda, como `rotate(90 · i)` en el SVG.
fn petal(x: f32, y: f32, lo: f32, hi: f32) -> Option<usize> {
    // Cada pétalo es el de arriba girado 90° · i: se deshace el giro.
    let mut p = (x, y);
    for i in 0..4 {
        if in_petal(p.0, p.1, lo, hi) {
            return Some(i);
        }
        // Girar −90° (y hacia abajo): (x, y) → (y, −x).
        p = (p.1, -p.0);
    }
    None
}

/// El pétalo de arriba: un cuadrado de `lo` a `hi` con las esquinas
/// redondeadas (9) salvo la de fuera, la más alejada del centro (3).
fn in_petal(x: f32, y: f32, lo: f32, hi: f32) -> bool {
    if x < lo || x > hi || y < lo || y > hi {
        return false;
    }
    let corner = |cx: f32, cy: f32, r: f32| {
        let (dx, dy) = (x - cx, y - cy);
        dx * dx + dy * dy <= r * r
    };
    let (big, small) = (9.0, 3.0);
    if x < lo + small && y < lo + small {
        return corner(lo + small, lo + small, small);
    }
    if x > hi - big && y < lo + big {
        return corner(hi - big, lo + big, big);
    }
    if x < lo + big && y > hi - big {
        return corner(lo + big, hi - big, big);
    }
    if x > hi - big && y > hi - big {
        return corner(hi - big, hi - big, big);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(px: &[u32], size: u32, x: u32, y: u32) -> u32 {
        px[(y * size + x) as usize]
    }

    #[test]
    fn glyph_shape() {
        for light in [false, true] {
            let colors = if light { PETALS_LIGHT } else { PETALS };
            for size in [16, 20, 24, 32, 48, 256] {
                let px = glyph(size, light);
                assert_eq!(px.len(), (size * size) as usize);
                // Esquinas y centro transparentes (el hueco entre pétalos).
                for (x, y) in [
                    (0, 0),
                    (size - 1, 0),
                    (0, size - 1),
                    (size - 1, size - 1),
                    (size / 2, size / 2),
                ] {
                    assert_eq!(at(&px, size, x, y) >> 24, 0, "hueco {size} ({x}, {y})");
                }
                // Cada pétalo, opaco y de su color: arriba, derecha, abajo,
                // izquierda.
                let (near, far) = (size * 22 / 100, size - 1 - size * 22 / 100);
                let spots = [
                    (size / 2, near),
                    (far, size / 2),
                    (size / 2, far),
                    (near, size / 2),
                ];
                for (i, (x, y)) in spots.into_iter().enumerate() {
                    assert_eq!(
                        at(&px, size, x, y),
                        0xFF00_0000 | colors[i],
                        "pétalo {i}, {size} px, claro {light}"
                    );
                }
            }
        }
    }

    #[test]
    fn petals_do_not_overlap() {
        let mut n = 0;
        for y in -45..45 {
            for x in -45..45 {
                let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
                if petal(x, y, -30.0, -2.0).is_some() {
                    n += 1;
                }
            }
        }
        // Cuatro cuadrados de 28 × 28 menos lo que quitan las esquinas.
        assert!(n > 4 * 28 * 28 * 9 / 10 && n < 4 * 28 * 28, "{n}");
    }

    /// Escribe `assets/harusaka.ico` con el mismo dibujo que el icono de la
    /// bandeja (el de los ejecutables, el instalador y los `.hwidget`) y las
    /// imágenes del instalador. No es una prueba: se ejecuta a mano tras
    /// cambiar el dibujo, con `cargo test --release write_icon -- --ignored`.
    #[test]
    #[ignore]
    fn write_icon() {
        // Tamaños que pide Windows (Explorador, menú Inicio, Configuración),
        // en BMP; 256, para los iconos grandes del Explorador, en PNG (en BMP
        // ocuparía 256 KB en cada ejecutable).
        let sizes = [16u32, 20, 24, 32, 40, 48, 64, 256];
        let images: Vec<Vec<u8>> = sizes
            .iter()
            .map(|&s| {
                let px = glyph(s, false);
                if s == 256 {
                    return png(&px, s);
                }
                let mut b = Vec::new();
                // BITMAPINFOHEADER, con el doble de alto (color + máscara).
                for v in [40u32, s, s * 2] {
                    b.extend(v.to_le_bytes());
                }
                b.extend(1u16.to_le_bytes());
                b.extend(32u16.to_le_bytes());
                b.extend([0u8; 24]);
                // Color de abajo arriba, BGRA (0xAARRGGBB en little endian).
                for y in (0..s).rev() {
                    for x in 0..s {
                        b.extend(px[(y * s + x) as usize].to_le_bytes());
                    }
                }
                // Máscara AND a cero (manda el alfa), filas de 4 bytes.
                b.extend(vec![0u8; (s.div_ceil(32) * 4 * s) as usize]);
                b
            })
            .collect();
        let mut ico = Vec::new();
        ico.extend(
            [0u16, 1, sizes.len() as u16]
                .iter()
                .flat_map(|v| v.to_le_bytes()),
        );
        let mut offset = 6 + 16 * sizes.len() as u32;
        for (&s, img) in sizes.iter().zip(&images) {
            // 256 se escribe como 0.
            ico.extend([s as u8, s as u8, 0, 0]);
            ico.extend(1u16.to_le_bytes());
            ico.extend(32u16.to_le_bytes());
            ico.extend((img.len() as u32).to_le_bytes());
            ico.extend(offset.to_le_bytes());
            offset += img.len() as u32;
        }
        for img in &images {
            ico.extend(img);
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let path = root.join("assets/harusaka.ico");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, ico).unwrap();

        // La imagen pequeña del instalador (Inno Setup, `WizardSmallImageFile`):
        // BMP de 32 bits con alfa, a 100 % y 200 %.
        for s in [55u32, 110] {
            let px = glyph(s, false);
            let data = s * s * 4;
            let mut b = Vec::new();
            b.extend(b"BM");
            b.extend((14 + 40 + data).to_le_bytes());
            b.extend(0u32.to_le_bytes());
            b.extend(54u32.to_le_bytes());
            for v in [40u32, s, s] {
                b.extend(v.to_le_bytes());
            }
            b.extend(1u16.to_le_bytes());
            b.extend(32u16.to_le_bytes());
            b.extend(0u32.to_le_bytes());
            b.extend(data.to_le_bytes());
            b.extend([0u8; 16]);
            for y in (0..s).rev() {
                for x in 0..s {
                    b.extend(px[(y * s + x) as usize].to_le_bytes());
                }
            }
            std::fs::write(root.join(format!("installer/wizard-small-{s}.bmp")), b).unwrap();
        }
    }

    /// Un PNG RGBA de 8 bits sin filtros, comprimido con `flate2` (ya es
    /// dependencia del instalador de paquetes). Solo para `write_icon`.
    fn png(px: &[u32], size: u32) -> Vec<u8> {
        use std::io::Write;
        let mut raw = Vec::with_capacity((size * (size * 4 + 1)) as usize);
        for y in 0..size {
            raw.push(0); // sin filtro
            for x in 0..size {
                let p = px[(y * size + x) as usize];
                raw.extend([(p >> 16) as u8, (p >> 8) as u8, p as u8, (p >> 24) as u8]);
            }
        }
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
        z.write_all(&raw).unwrap();
        let idat = z.finish().unwrap();
        let mut ihdr = Vec::new();
        ihdr.extend(size.to_be_bytes());
        ihdr.extend(size.to_be_bytes());
        ihdr.extend([8, 6, 0, 0, 0]); // 8 bits, RGBA
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        for (kind, data) in [(b"IHDR", &ihdr), (b"IDAT", &idat), (b"IEND", &Vec::new())] {
            out.extend((data.len() as u32).to_be_bytes());
            let mut crc = flate2::Crc::new();
            crc.update(kind);
            crc.update(data);
            out.extend(kind);
            out.extend(data);
            out.extend(crc.sum().to_be_bytes());
        }
        out
    }
}
