//! Notas rápidas: el texto de cada copia de un widget con `note` y la ventana
//! para escribirlo.
//!
//! Cada nota es un archivo de texto normal, `nota-<número>.txt`, en la carpeta
//! de widgets, junto a `escritorio.json` (que dice qué copia tiene cuál). No
//! sale del equipo: ningún componente ni proveedor da su texto a un widget.
//!
//! El editor es una ventana del residente con el campo de texto de Windows
//! (`EDIT`): trae ya deshacer, seleccionar, el portapapeles, los métodos de
//! entrada y la accesibilidad. Solo existe mientras se escribe. Guarda
//! `SAVE_MS` después de la última tecla, y al cerrarse.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, SetFocus, VK_CONTROL, VK_ESCAPE, VK_SHIFT, VK_TAB,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

use crate::desk::Face;
use crate::view;

pub const NOTE_CLASS: PCWSTR = w!("HarusakaNote");
/// Aviso a la anfitriona: se guardó la nota `wParam`.
pub const MSG: u32 = WM_APP + 11;

/// Tamaño de una nota: lo que deja escribir el editor (unidades UTF-16) y lo
/// que se lee de un archivo que cambió otro programa.
const MAX_CHARS: usize = 10_000;
const MAX_BYTES: u64 = 64 * 1024;
/// Espera tras la última tecla antes de guardar.
const SAVE_MS: u32 = 800;
const SAVE_TIMER: usize = 1;
/// Tamaño de la ventana, margen y alto de la línea de abajo (DIP).
const W: f32 = 380.0;
const H: f32 = 300.0;
const PAD: f32 = 16.0;
const FOOT: f32 = 36.0;
/// Constantes de `EDIT` y de los mensajes que no están en las características
/// del crate `windows` que se usan: no merecen otra (como en `place`).
const EM_SETSEL: u32 = 0xB1;
const EM_LINESCROLL: u32 = 0xB6;
const EM_SCROLLCARET: u32 = 0xB7;
const EM_LIMITTEXT: u32 = 0xC5;
const EM_SETMARGINS: u32 = 0xD3;

// --- Los archivos --------------------------------------------------------------

pub fn path(dir: &Path, id: u32) -> PathBuf {
    dir.join(format!("nota-{id}.txt"))
}

/// El texto de una nota, con `\n` al final de cada línea. Vacío si no hay
/// archivo todavía.
pub fn read(path: &Path) -> std::result::Result<String, String> {
    match std::fs::metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(String::new()),
        Err(e) => return Err(e.to_string()),
        Ok(m) if m.len() > MAX_BYTES => {
            return Err(crate::tr!(
                "it’s over {} KB",
                "pesa más de {} KB",
                MAX_BYTES / 1024
            ));
        }
        Ok(_) => {}
    }
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let text = String::from_utf8(bytes)
        .map_err(|_| crate::lang::t("it isn’t UTF-8 text", "no es texto UTF-8"))?;
    let text = plain(text.strip_prefix('\u{feff}').unwrap_or(&text));
    if text.encode_utf16().count() > MAX_CHARS {
        return Err(crate::tr!(
            "it has more than {MAX_CHARS} characters",
            "tiene más de {MAX_CHARS} caracteres"
        ));
    }
    Ok(text)
}

/// Guarda una nota: primero a un temporal y luego se renombra, para que un
/// corte a mitad no la deje a medias. Vacía, se borra su archivo.
fn write(path: &Path, text: &str) -> std::io::Result<()> {
    if text.trim().is_empty() {
        return remove(path);
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

pub fn remove(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Finales de línea `\n` y sin caracteres nulos (cortarían el texto en `EDIT`).
fn plain(s: &str) -> String {
    s.replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\0', "")
}

/// Los números de las notas que hay en `dir`, de menor a mayor.
fn ids(dir: &Path) -> Vec<u32> {
    let mut out: Vec<u32> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let n = name.strip_prefix("nota-")?.strip_suffix(".txt")?;
            // Solo como los escribe Harusaka («nota-07.txt» no lo es).
            n.parse()
                .ok()
                .filter(|i: &u32| *i > 0 && i.to_string() == n)
        })
        .collect();
    out.sort_unstable();
    out
}

/// Un número para una nota nueva: el primero que no usa ninguna copia ni
/// ningún archivo.
pub fn fresh(dir: &Path, used: &[u32]) -> u32 {
    first_free(used, &ids(dir))
}

fn first_free(used: &[u32], files: &[u32]) -> u32 {
    (1..)
        .find(|n| !used.contains(n) && !files.contains(n))
        .unwrap_or(u32::MAX)
}

/// El número para una copia que no tiene (un widget recién instalado): el de
/// una nota guardada que no es de nadie, para que quitar el widget y volver a
/// instalarlo no pierda lo escrito, o uno nuevo.
pub fn adopt(dir: &Path, used: &[u32]) -> u32 {
    let files = ids(dir);
    files
        .iter()
        .copied()
        .find(|n| !used.contains(n))
        .unwrap_or_else(|| first_free(used, &files))
}

// --- El editor -------------------------------------------------------------------

/// Lo que hace falta para abrir el editor.
pub struct Open {
    pub host: HWND,
    pub dir: PathBuf,
    /// Todas las notas, en el orden del escritorio, cada una con el aspecto de
    /// su panel, y la que se abre. Con Ctrl+Tab se pasa a la siguiente.
    pub all: Vec<(u32, Face)>,
    pub at: usize,
    /// Dónde está el widget, si se abrió con un clic en él: la ventana sale
    /// encima. Con el atajo, en el centro.
    pub over: Option<RECT>,
    pub scale: f32,
}

impl Open {
    /// El número y el aspecto de la nota que se está viendo.
    fn current(&self) -> (u32, Face) {
        self.all[self.at]
    }
}

struct Editor {
    o: Open,
    hwnd: HWND,
    edit: HWND,
    /// Procedimiento de ventana de `EDIT`, que [`edit_proc`] completa.
    edit_proc: isize,
    font: HFONT,
    small: HFONT,
    brush: HBRUSH,
    /// Lo que hay en el archivo.
    saved: String,
    /// El último error al guardar: se ve abajo y la ventana no se cierra sola.
    error: Option<String>,
}

thread_local! {
    static EDITOR: RefCell<Option<Editor>> = const { RefCell::new(None) };
}

impl Drop for Editor {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(self.font.into());
            let _ = DeleteObject(self.small.into());
            let _ = DeleteObject(self.brush.into());
        }
    }
}

/// Fondo, texto y texto tenue del editor, como el panel pero opacos.
fn colors(face: Face) -> [COLORREF; 3] {
    // De un degradado, el color de en medio: aquí se escribe.
    if let Some(bg) = view::shades(face) {
        return [bg[1], view::text_on(bg[1]), view::muted_on(bg)].map(colorref);
    }
    // COLORREF es 0x00BBGGRR.
    if face.light {
        [COLORREF(0xFAF7F7), COLORREF(0x221D1B), COLORREF(0x6B6462)]
    } else {
        [COLORREF(0x211B19), COLORREF(0xF5F5F5), COLORREF(0xA8A19E)]
    }
}

/// Un color 0xRRGGBB como `COLORREF` (0x00BBGGRR).
fn colorref(rgb: u32) -> COLORREF {
    COLORREF((rgb & 0xFF) << 16 | (rgb & 0xFF00) | rgb >> 16)
}

/// El borde de la ventana, del color de Harusaka (lo dibuja Windows).
unsafe fn set_border(hwnd: HWND, face: Face) {
    let border = colorref(view::accent_on(face));
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            &border as *const _ as _,
            size_of_val(&border) as u32,
        );
    }
}

/// Registra la clase de la ventana. Se llama una vez, al arrancar.
pub fn register(instance: HINSTANCE) -> Result<()> {
    unsafe {
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(proc),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: NOTE_CLASS,
            ..Default::default()
        };
        if RegisterClassExW(&wc) == 0 {
            return Err(Error::from_thread());
        }
    }
    Ok(())
}

pub fn is_open() -> bool {
    EDITOR.with(|e| e.try_borrow().is_ok_and(|e| e.is_some()))
}

/// Dónde va una ventana de `w × h`: encima del widget (`over`) o centrada, un
/// poco por encima de la mitad; siempre entera dentro de `work`.
fn spot(over: Option<RECT>, work: RECT, w: i32, h: i32) -> (i32, i32, i32, i32) {
    let (mut w, mut h) = (w, h);
    let (x, y) = match over {
        Some(r) => {
            w = w.max(r.right - r.left);
            h = h.max(r.bottom - r.top);
            (r.left, r.top)
        }
        None => (
            work.left + (work.right - work.left - w) / 2,
            work.top + (work.bottom - work.top - h) / 3,
        ),
    };
    w = w.min(work.right - work.left);
    h = h.min(work.bottom - work.top);
    (
        x.min(work.right - w).max(work.left),
        y.min(work.bottom - h).max(work.top),
        w,
        h,
    )
}

/// Abre el editor (cierra antes el que hubiera). Se llama sin préstamos de la
/// `App`: crear y activar ventanas vuelve a entrar en sus procedimientos.
pub fn open(o: Open) -> std::result::Result<(), String> {
    if !close() {
        return Ok(()); // la abierta no se pudo guardar: sigue a la vista
    }
    let Some(&(id, _)) = o.all.get(o.at) else {
        return Ok(());
    };
    let file = path(&o.dir, id);
    // Si no se puede leer, no se abre: guardar encima perdería lo que hay.
    let text = read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    unsafe { create(o, text) }.map_err(|e| e.to_string())
}

unsafe fn create(o: Open, text: String) -> Result<()> {
    unsafe {
        let mut at = POINT::default();
        match o.over {
            Some(r) => {
                at = POINT {
                    x: (r.left + r.right) / 2,
                    y: (r.top + r.bottom) / 2,
                }
            }
            None => {
                let _ = GetCursorPos(&mut at);
            }
        }
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let _ = GetMonitorInfoW(MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST), &mut mi);
        let px = |dip: f32| (dip * o.scale).round() as i32;
        let (x, y, w, h) = spot(o.over, mi.rcWork, px(W), px(H));
        let instance = GetModuleHandleW(None)?;
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            NOTE_CLASS,
            crate::lang::t(w!("Note"), w!("Nota")),
            WS_POPUP | WS_CLIPCHILDREN,
            x,
            y,
            w,
            h,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        let (pad, foot) = (px(PAD), px(FOOT));
        let edit = match CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("EDIT"),
            None,
            WS_CHILD
                | WS_VISIBLE
                | WINDOW_STYLE((ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN) as u32),
            pad,
            pad,
            w - 2 * pad,
            h - pad - foot,
            Some(hwnd),
            None,
            Some(instance.into()),
            None,
        ) {
            Ok(e) => e,
            Err(e) => {
                let _ = DestroyWindow(hwnd);
                return Err(e);
            }
        };
        // Esquinas redondas (las dibuja Windows).
        let corner = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner as *const _ as _,
            size_of_val(&corner) as u32,
        );
        let (_, face) = o.current();
        set_border(hwnd, face);
        let font = |dip: f32| {
            CreateFontW(
                -px(dip),
                0,
                0,
                0,
                FW_NORMAL.0 as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                0,
                w!("Segoe UI Variable Text"),
            )
        };
        let (body, small) = (font(15.0), font(12.0));
        SendMessageW(edit, WM_SETFONT, Some(WPARAM(body.0 as usize)), None);
        // Sin los márgenes de `EDIT` (izquierdo y derecho): ya los pone la ventana.
        SendMessageW(edit, EM_SETMARGINS, Some(WPARAM(3)), Some(LPARAM(0)));
        SendMessageW(edit, EM_LIMITTEXT, Some(WPARAM(MAX_CHARS)), None);
        let brush = CreateSolidBrush(colors(face)[0]);
        #[allow(clippy::fn_to_numeric_cast)]
        let edit_proc = SetWindowLongPtrW(edit, GWLP_WNDPROC, edit_proc as *const () as isize);
        EDITOR.with(|e| {
            *e.borrow_mut() = Some(Editor {
                o,
                hwnd,
                edit,
                edit_proc,
                font: body,
                small,
                brush,
                saved: String::new(),
                error: None,
            })
        });
        show(edit, text);
        let _ = ShowWindow(hwnd, SW_SHOW);
        // Lo permite Windows: el proceso acaba de recibir el clic o el atajo.
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(edit));
        Ok(())
    }
}

/// Pone `text` (el del archivo) en el campo, con el cursor al final.
fn show(edit: HWND, text: String) {
    unsafe {
        let _ = SetWindowTextW(edit, &HSTRING::from(text.replace('\n', "\r\n")));
        SendMessageW(
            edit,
            EM_SETSEL,
            Some(WPARAM(i32::MAX as usize)),
            Some(LPARAM(i32::MAX as isize)),
        );
        SendMessageW(edit, EM_SCROLLCARET, None, None);
    }
    EDITOR.with(|e| {
        if let Some(e) = e.borrow_mut().as_mut() {
            e.saved = text;
        }
    });
}

/// Guarda lo escrito, si cambió, y avisa a la anfitriona para que lo repinte.
/// `false` si no se pudo (se ve abajo por qué).
fn save() -> bool {
    let Some((edit, hwnd)) = EDITOR.with(|e| e.borrow().as_ref().map(|e| (e.edit, e.hwnd))) else {
        return true;
    };
    // Fuera del préstamo: leer el campo le envía mensajes.
    let text = unsafe {
        let _ = KillTimer(Some(hwnd), SAVE_TIMER);
        let mut buf = vec![0u16; GetWindowTextLengthW(edit).max(0) as usize + 1];
        let n = GetWindowTextW(edit, &mut buf).max(0) as usize;
        plain(&String::from_utf16_lossy(&buf[..n]))
    };
    let ok = EDITOR.with(|e| {
        let mut e = e.borrow_mut();
        let Some(e) = e.as_mut() else {
            return true;
        };
        if text == e.saved && e.error.is_none() {
            return true;
        }
        let (id, _) = e.o.current();
        match write(&path(&e.o.dir, id), &text) {
            Ok(()) => {
                e.saved = text;
                e.error = None;
                unsafe {
                    let _ = PostMessageW(Some(e.o.host), MSG, WPARAM(id as usize), LPARAM(0));
                }
                true
            }
            Err(err) => {
                e.error = Some(crate::tr!(
                    "Couldn’t save: {err}",
                    "No se pudo guardar: {err}"
                ));
                false
            }
        }
    });
    unsafe {
        let _ = InvalidateRect(Some(hwnd), None, true);
    }
    ok
}

/// Guarda y cierra el editor, si está abierto. Si no se pudo guardar, se queda
/// abierto (con el motivo a la vista) y devuelve `false`.
pub fn close() -> bool {
    let ok = save();
    if ok {
        discard();
    }
    ok
}

/// Esc: guarda y cierra. Si ya se había avisado de que no se puede guardar y
/// sigue sin poderse, cierra igual: si no, no habría forma de cerrarla.
fn escape() {
    let warned = EDITOR.with(|e| e.borrow().as_ref().is_some_and(|e| e.error.is_some()));
    if !close() && warned {
        discard();
    }
}

/// Cierra el editor sin guardar.
fn discard() {
    // Fuera del préstamo: `DestroyWindow` vuelve a entrar en `proc`, que ya no
    // encuentra ningún editor.
    let e = EDITOR.with(|e| e.borrow_mut().take());
    if let Some(e) = &e {
        unsafe {
            let _ = DestroyWindow(e.hwnd);
        }
    }
}

/// Pasa a la nota siguiente (o a la anterior), si hay más de una.
fn step(back: bool) {
    let more = EDITOR.with(|e| e.borrow().as_ref().is_some_and(|e| e.o.all.len() > 1));
    if !more || !save() {
        return;
    }
    let next = EDITOR.with(|e| {
        let mut e = e.borrow_mut();
        let e = e.as_mut()?;
        let n = e.o.all.len();
        let at = (e.o.at + if back { n - 1 } else { 1 }) % n;
        match read(&path(&e.o.dir, e.o.all[at].0)) {
            Ok(text) => {
                let before = e.o.current().1;
                e.o.at = at;
                // Cada nota, con los colores de su widget.
                let face = e.o.current().1;
                if face != before {
                    unsafe {
                        let _ = DeleteObject(e.brush.into());
                        e.brush = CreateSolidBrush(colors(face)[0]);
                        set_border(e.hwnd, face);
                    }
                }
                Some((e.edit, text))
            }
            // Sin cambiar de nota: guardar encima perdería lo que hay.
            Err(_) => None,
        }
    });
    if let Some((edit, text)) = next {
        show(edit, text);
        unsafe {
            if let Ok(hwnd) = GetParent(edit) {
                // `show` escribe en el campo y eso arma el guardado: sobra.
                let _ = KillTimer(Some(hwnd), SAVE_TIMER);
                let _ = InvalidateRect(Some(hwnd), None, true);
                // El margen del campo también cambia de color.
                let _ = InvalidateRect(Some(edit), None, true);
            }
        }
    }
}

/// La línea de abajo.
fn foot(at: usize, count: usize, error: Option<&str>) -> String {
    match error {
        Some(e) => crate::tr!(
            "Esc: close without saving · {e}",
            "Esc: cerrar sin guardar · {e}"
        ),
        None if count > 1 => crate::tr!(
            "Note {} of {count} · Ctrl+Tab: next · Esc: close",
            "Nota {} de {count} · Ctrl+Tab: otra · Esc: cerrar",
            at + 1
        ),
        None => crate::lang::t(
            "Saves by itself · Esc to close",
            "Se guarda sola · Esc para cerrar",
        )
        .to_owned(),
    }
}

unsafe fn paint(hwnd: HWND) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(hwnd, &mut ps);
        EDITOR.with(|e| {
            let e = e.borrow();
            let Some(e) = e.as_ref() else {
                return;
            };
            let mut r = RECT::default();
            let _ = GetClientRect(hwnd, &mut r);
            FillRect(dc, &r, e.brush);
            let px = |dip: f32| (dip * e.o.scale).round() as i32;
            r.left += px(PAD);
            r.right -= px(PAD);
            r.top = r.bottom - px(FOOT);
            let old = SelectObject(dc, e.small.into());
            SetBkMode(dc, TRANSPARENT);
            let [_, text, muted] = colors(e.o.current().1);
            SetTextColor(dc, if e.error.is_some() { text } else { muted });
            let mut wide: Vec<u16> = foot(e.o.at, e.o.all.len(), e.error.as_deref())
                .encode_utf16()
                .collect();
            DrawTextW(
                dc,
                &mut wide,
                &mut r,
                DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
            SelectObject(dc, old);
        });
        let _ = EndPaint(hwnd, &ps);
    }
}

extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_PAINT => {
                paint(hwnd);
                LRESULT(0)
            }
            WM_ERASEBKGND => LRESULT(1),
            WM_CTLCOLOREDIT => {
                let look = EDITOR.with(|e| {
                    let e = e.try_borrow().ok()?;
                    e.as_ref().map(|e| (colors(e.o.current().1), e.brush))
                });
                let Some(([bg, text, _], brush)) = look else {
                    return DefWindowProcW(hwnd, msg, wp, lp);
                };
                let dc = HDC(wp.0 as _);
                SetTextColor(dc, text);
                SetBkColor(dc, bg);
                LRESULT(brush.0 as isize)
            }
            WM_COMMAND if (wp.0 >> 16) as u32 & 0xFFFF == EN_CHANGE => {
                SetTimer(Some(hwnd), SAVE_TIMER, SAVE_MS, None);
                LRESULT(0)
            }
            WM_TIMER if wp.0 == SAVE_TIMER => {
                save();
                LRESULT(0)
            }
            // Al volver a la ventana (se quedó abierta por un error al
            // guardar), el teclado va al campo.
            WM_SETFOCUS => {
                let edit = EDITOR.with(|e| e.try_borrow().ok()?.as_ref().map(|e| e.edit));
                let _ = SetFocus(edit);
                LRESULT(0)
            }
            WM_ACTIVATE if wp.0 & 0xFFFF == WA_INACTIVE as usize => {
                close();
                LRESULT(0)
            }
            WM_CLOSE => {
                close();
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

/// Teclas que `EDIT` no trae (Esc y Ctrl+Tab) y la rueda del ratón, que sin
/// barra de desplazamiento no mueve el texto.
extern "system" fn edit_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let old = EDITOR.with(|e| {
        e.try_borrow()
            .ok()
            .and_then(|e| e.as_ref().map(|e| e.edit_proc))
    });
    let down = |vk: u16| unsafe { GetKeyState(i32::from(vk)) } < 0;
    unsafe {
        match msg {
            WM_KEYDOWN if wp.0 as u16 == VK_ESCAPE.0 => {
                escape();
                return LRESULT(0);
            }
            WM_KEYDOWN if wp.0 as u16 == VK_TAB.0 && down(VK_CONTROL.0) => {
                step(down(VK_SHIFT.0));
                return LRESULT(0);
            }
            // Lo que escribirían Esc y Ctrl+Tab.
            WM_CHAR if wp.0 == 0x1B || (wp.0 == 0x09 && down(VK_CONTROL.0)) => {
                return LRESULT(0);
            }
            WM_MOUSEWHEEL => {
                let lines = -((wp.0 >> 16) as i16 as isize) * 3 / 120;
                SendMessageW(hwnd, EM_LINESCROLL, None, Some(LPARAM(lines)));
                return LRESULT(0);
            }
            _ => {}
        }
        match old {
            // SAFETY: es el procedimiento que devolvió `SetWindowLongPtrW`.
            Some(old) if old != 0 => CallWindowProcW(
                std::mem::transmute::<isize, WNDPROC>(old),
                hwnd,
                msg,
                wp,
                lp,
            ),
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("harusaka-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn files() {
        let dir = temp("notas");
        let file = path(&dir, 3);
        assert_eq!(read(&file).unwrap(), "");
        write(&file, "Compra\npan 🥖").unwrap();
        assert_eq!(read(&file).unwrap(), "Compra\npan 🥖");
        // Como la guardaría el Bloc de notas.
        std::fs::write(path(&dir, 5), "\u{feff}a\r\nb").unwrap();
        assert_eq!(read(&path(&dir, 5)).unwrap(), "a\nb");
        // Lo que no se puede leer es un error, no una nota vacía.
        std::fs::write(path(&dir, 6), [0xFF, 0xFE, 0x41]).unwrap();
        assert!(read(&path(&dir, 6)).is_err());
        std::fs::write(path(&dir, 7), "x".repeat(MAX_CHARS + 1)).unwrap();
        assert!(read(&path(&dir, 7)).is_err());
        std::fs::write(path(&dir, 8), "x".repeat(MAX_BYTES as usize + 1)).unwrap();
        assert!(read(&path(&dir, 8)).is_err());

        for other in ["nota-07.txt", "nota-0.txt", "nota-x.txt", "nota-9.tmp"] {
            std::fs::write(dir.join(other), "x").unwrap();
        }
        assert_eq!(ids(&dir), [3, 5, 6, 7, 8]);
        // Una nueva no pisa ninguna; una copia recién instalada recupera una
        // que no sea de nadie.
        assert_eq!(fresh(&dir, &[1]), 2);
        assert_eq!(adopt(&dir, &[3]), 5);
        assert_eq!(adopt(&dir, &[3, 5, 6, 7, 8]), 1);
        // Vacía, no deja archivo.
        write(&file, " \n").unwrap();
        assert!(!file.exists());
        write(&file, "").unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(adopt(&dir, &[]), 1);
    }

    #[test]
    fn spots() {
        let work = RECT {
            left: 0,
            top: 40,
            right: 1920,
            bottom: 1080,
        };
        assert_eq!(spot(None, work, 380, 300), (770, 286, 380, 300));
        // Encima del widget, sin salirse por la derecha ni por abajo.
        let r = |x, y, w, h| RECT {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        assert_eq!(
            spot(Some(r(100, 100, 260, 220)), work, 380, 300),
            (100, 100, 380, 300)
        );
        assert_eq!(
            spot(Some(r(1640, 850, 260, 220)), work, 380, 300),
            (1540, 780, 380, 300)
        );
        // Tan grande como el widget, si lo es más; nunca más que la pantalla.
        assert_eq!(
            spot(Some(r(0, 0, 600, 1500)), work, 380, 300),
            (0, 40, 600, 1040)
        );
    }

    #[test]
    fn foots() {
        assert_eq!(foot(0, 1, None), "Se guarda sola · Esc para cerrar");
        assert!(foot(1, 3, None).starts_with("Nota 2 de 3"));
        assert_eq!(foot(0, 3, Some("no")), "Esc: cerrar sin guardar · no");
    }

    /// El editor de verdad, sin mostrarlo delante: escribe, guarda, cambia de
    /// nota y al cerrar no deja nada.
    #[test]
    fn edits_and_saves() {
        let dir = temp("editor");
        write(&path(&dir, 2), "dos").unwrap();
        unsafe {
            let instance = GetModuleHandleW(None).unwrap();
            register(instance.into()).unwrap();
            let mut pink = Face::default();
            pink.set_solid(0xF6D3DF, None);
            let back = || {
                let mut b = LOGBRUSH::default();
                EDITOR.with(|e| {
                    let brush = e.borrow().as_ref().unwrap().brush;
                    let size = size_of::<LOGBRUSH>() as i32;
                    GetObjectW(brush.into(), size, Some(&mut b as *mut _ as _));
                });
                b.lbColor
            };
            let o = Open {
                host: HWND::default(),
                dir: dir.clone(),
                all: vec![(1, Face::default()), (2, pink)],
                at: 0,
                over: None,
                scale: 1.0,
            };
            create(o, String::new()).unwrap();
            // Otra ventana activa puede cerrarlo en cualquier momento; aquí no
            // se atienden mensajes enviados entre medias.
            let edit = EDITOR
                .with(|e| e.borrow().as_ref().map(|e| e.edit))
                .unwrap();
            let _ = SetWindowTextW(edit, w!("uno\r\ny más"));
            assert!(save());
            assert_eq!(read(&path(&dir, 1)).unwrap(), "uno\ny más");
            step(false);
            assert_eq!(
                EDITOR.with(|e| e.borrow().as_ref().unwrap().saved.clone()),
                "dos"
            );
            // Cada nota, con el color de su widget.
            assert_eq!(back(), COLORREF(0xDFD3F6));
            step(true);
            assert_eq!(back(), colors(Face::default())[0]);
            assert_eq!(EDITOR.with(|e| e.borrow().as_ref().unwrap().o.at), 0);
            let _ = SetWindowTextW(edit, w!("uno, cambiado"));
            assert!(close());
            assert!(!is_open());
            assert!(!IsWindow(Some(edit)).as_bool());
        }
        assert_eq!(read(&path(&dir, 1)).unwrap(), "uno, cambiado");
        assert_eq!(read(&path(&dir, 2)).unwrap(), "dos");
        std::fs::remove_dir_all(&dir).unwrap();

        // Sin carpeta no se puede guardar: el primer Esc avisa y no cierra; el
        // segundo cierra sin guardar.
        let light = Face {
            light: true,
            ..Face::default()
        };
        unsafe {
            let o = Open {
                host: HWND::default(),
                dir: dir.clone(),
                all: vec![(1, light)],
                at: 0,
                over: None,
                scale: 1.0,
            };
            create(o, String::new()).unwrap();
            let edit = EDITOR
                .with(|e| e.borrow().as_ref().map(|e| e.edit))
                .unwrap();
            let _ = SetWindowTextW(edit, w!("sin sitio"));
            escape();
            assert!(is_open());
            escape();
            assert!(!is_open());
        }
    }
}
