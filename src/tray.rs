//! Icono de la bandeja del sistema y su menú.
//!
//! El icono se dibuja una sola vez al tamaño exacto que pide el sistema (sin
//! recursos ni archivos), y el menú se crea al abrirlo y se destruye al
//! cerrarlo. En reposo no hay temporizadores ni animaciones: la bandeja solo
//! despierta al proceso cuando el usuario interactúa con el icono.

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
/// Abre Studio en «Instalados».
pub const CMD_WIDGETS: u32 = 7;
/// «Quitar widget» → el widget `n` de la lista: `CMD_REMOVE + n`.
pub const CMD_REMOVE: u32 = 100;

/// Color del disco (rosa cerezo), visible sobre barras claras y oscuras.
const DISC: [f32; 3] = [232.0, 97.0, 140.0];

pub struct Tray {
    hwnd: HWND,
    icon: HICON,
}

impl Tray {
    pub fn new(hwnd: HWND, dpi: u32) -> Result<Self> {
        let size = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, dpi) }.max(16) as u32;
        let icon = make_icon(size)?;
        let tray = Self { hwnd, icon };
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
        let size = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, dpi) }.max(16) as u32;
        let Ok(icon) = make_icon(size) else {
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
                let text = HSTRING::from(format!("Descargar Harusaka {v}…"));
                let _ = AppendMenuW(menu, MF_STRING, CMD_UPDATE as usize, &text);
            }
            if widget_updates > 0 {
                let text = HSTRING::from(format!("Actualizar widgets ({widget_updates})…"));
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
                w!("Abrir Harusaka Studio"),
            )
            // En negrita: es lo principal del menú.
            .and_then(|_| SetMenuDefaultItem(menu, CMD_STUDIO, 0))
            .and_then(|_| AppendMenuW(menu, MF_SEPARATOR, 0, None))
            .and_then(|_| {
                AppendMenuW(
                    menu,
                    MF_STRING,
                    CMD_INSTALL as usize,
                    w!("Instalar widget…"),
                )
            })
            .and_then(|_| {
                let sub = remove?;
                let flags = if widgets.is_empty() {
                    MF_POPUP | MF_GRAYED
                } else {
                    MF_POPUP
                };
                AppendMenuW(menu, flags, sub.0 as usize, w!("Quitar widget"))
            })
            .and_then(|_| {
                AppendMenuW(
                    menu,
                    crate::app::lock_flag(locked),
                    CMD_LOCK as usize,
                    crate::app::LOCK_TEXT,
                )
            })
            .and_then(|_| AppendMenuW(menu, MF_STRING, CMD_RELOAD as usize, w!("Recargar widgets")))
            .and_then(|_| AppendMenuW(menu, MF_SEPARATOR, 0, None))
            .and_then(|_| AppendMenuW(menu, MF_STRING, CMD_EXIT as usize, w!("Salir")));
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

/// Crea un icono de `size`×`size` a partir de [`glyph`].
fn make_icon(size: u32) -> Result<HICON> {
    let px = glyph(size);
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

/// Píxeles del icono (0xAARRGGBB, alfa directo, de arriba abajo): un disco
/// con dos agujas blancas, suavizado por distancia. Escala a cualquier ppp.
pub fn glyph(size: u32) -> Vec<u32> {
    let n = size as f32;
    let c = n / 2.0;
    let r = n * 0.47;
    let hand_w = (n / 9.0).max(1.6);
    // Agujas: a las 12 y hacia las 4, desde el centro.
    let hands = [(0.0, -0.62 * r), (0.5 * r, 0.30 * r)];
    let cover = |d: f32| (d + 0.5).clamp(0.0, 1.0);
    let mut out = Vec::with_capacity((size * size) as usize);
    for y in 0..size {
        for x in 0..size {
            let (px, py) = (x as f32 + 0.5 - c, y as f32 + 0.5 - c);
            let disc = cover(r - (px * px + py * py).sqrt());
            let hand = hands
                .iter()
                .map(|&(hx, hy)| cover(hand_w / 2.0 - seg_dist(px, py, hx, hy)))
                .fold(0.0, f32::max);
            let ch = |i: usize| (DISC[i] + (255.0 - DISC[i]) * hand).round() as u32;
            let a = (disc * 255.0).round() as u32;
            out.push(a << 24 | ch(0) << 16 | ch(1) << 8 | ch(2));
        }
    }
    out
}

/// Distancia de `(px, py)` al segmento que va del origen a `(hx, hy)`.
fn seg_dist(px: f32, py: f32, hx: f32, hy: f32) -> f32 {
    let t = ((px * hx + py * hy) / (hx * hx + hy * hy)).clamp(0.0, 1.0);
    let (dx, dy) = (px - hx * t, py - hy * t);
    (dx * dx + dy * dy).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(px: &[u32], size: u32, x: u32, y: u32) -> u32 {
        px[(y * size + x) as usize]
    }

    #[test]
    fn glyph_shape() {
        for size in [16, 20, 24, 32, 48] {
            let px = glyph(size);
            assert_eq!(px.len(), (size * size) as usize);
            // Esquinas transparentes; centro opaco y blanco (cruce de agujas).
            for (x, y) in [(0, 0), (size - 1, 0), (0, size - 1), (size - 1, size - 1)] {
                assert_eq!(at(&px, size, x, y) >> 24, 0, "esquina {size}");
            }
            let mid = at(&px, size, size / 2, size / 2);
            assert_eq!(mid, 0xFFFF_FFFF, "centro {size}");
            // Lado izquierdo del disco: rosa opaco.
            let left = at(&px, size, size / 5, size / 2);
            assert_eq!(left, 0xFFE8_618C, "disco {size}");
        }
    }

    /// Escribe `assets/harusaka.ico` con el mismo dibujo que el icono de la
    /// bandeja (el de los ejecutables, el instalador y los `.hwidget`). No es
    /// una prueba: se ejecuta a mano tras cambiar el dibujo, con
    /// `cargo test --release write_icon -- --ignored`.
    #[test]
    #[ignore]
    fn write_icon() {
        // Tamaños que pide Windows (Explorador, menú Inicio, Configuración).
        // Sin 256: en BMP ocuparía 256 KB en cada ejecutable.
        let sizes = [16u32, 20, 24, 32, 40, 48, 64];
        let images: Vec<Vec<u8>> = sizes
            .iter()
            .map(|&s| {
                let px = glyph(s);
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
            let px = glyph(s);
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

    #[test]
    fn segment_distance() {
        assert_eq!(seg_dist(0.0, 0.0, 0.0, -5.0), 0.0);
        assert_eq!(seg_dist(3.0, -2.0, 0.0, -5.0), 3.0);
        assert_eq!(seg_dist(0.0, 4.0, 0.0, -5.0), 4.0);
        assert_eq!(seg_dist(0.0, -9.0, 0.0, -5.0), 4.0);
    }
}
