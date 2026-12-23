//! Elegir un lugar (la ciudad del clima) buscándolo por su nombre.
//!
//! Lo hace un proceso hijo de corta vida, `harusaka.exe --pick-place <widget>
//! <copia> <ajuste> <título> <lugar actual>`: una ventana pequeña con un campo
//! de texto y una lista de resultados. Busca siempre en el buscador de
//! ciudades de Open-Meteo (`GEO_HOST`), con WinHTTP como `net`, y envía el
//! lugar elegido al residente con `WM_COPYDATA`. El residente lo valida contra
//! la declaración del widget (ver [`crate::app::App::set_place`]), lo guarda
//! en `escritorio.json` y recarga: ni busca ni carga TLS.

use crate::settings::{self, MAX_TEXT, Place};
use crate::widget::HttpSpec;
use serde_json::{Value, json};
use std::cell::RefCell;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    COLOR_WINDOW, CreateFontIndirectW, GetMonitorInfoW, GetSysColorBrush, HDC,
    MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, SetBkMode, TRANSPARENT,
};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor,
    GetDpiForSystem, MDT_EFFECTIVE_DPI, SetProcessDpiAwarenessContext, SystemParametersInfoForDpi,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus, VK_DOWN, VK_UP};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

/// Argumento del proceso hijo.
pub const PICK_FLAG: &str = "--pick-place";
/// `COPYDATASTRUCT::dwData` de un lugar elegido («HPL1»).
pub const COPY_PLACE: usize = 0x4850_4C31;
/// Tamaño máximo del mensaje que acepta el residente.
pub const MAX_MESSAGE: usize = 4096;
/// El único dominio al que se conecta este hijo.
const GEO_HOST: &str = "geocoding-api.open-meteo.com";
const RESULTS: usize = 10;
const CLASS: PCWSTR = w!("HarusakaPlace");
const ID_OK: i32 = 1;
const ID_CANCEL: i32 = 2;
const ID_EDIT: i32 = 100;
const ID_LIST: i32 = 101;
const SEARCH_TIMER: usize = 1;
/// Espera tras la última tecla antes de buscar.
const DEBOUNCE_MS: u32 = 350;
/// Resultados de una búsqueda: `wp` es su número y `lp`, un `Box<Outcome>`.
const RESULTS_MSG: u32 = WM_APP + 1;
/// Constantes de controles que no están en las características del crate
/// `windows` que se usan: no merecen otra.
const EM_LIMITTEXT: u32 = 0xC5;
const SS_NOPREFIX: i32 = 0x80;
const SS_ENDELLIPSIS: i32 = 0x4000;
/// Texto gris del campo vacío (Common Controls 6).
const EM_SETCUEBANNER: u32 = 0x1501;

// --- En el residente ---------------------------------------------------------

/// Lo que el hijo envía al residente.
#[derive(Debug, PartialEq)]
pub struct Picked {
    /// Carpeta del widget, para comprobar que la copia sigue siendo la misma.
    pub widget: String,
    pub copy: usize,
    pub setting: String,
    /// Sin validar: lo valida el residente contra la declaración.
    pub place: Value,
}

/// Lanza el hijo para la copia `copy` del widget de la carpeta `widget`.
pub fn spawn(widget: &str, copy: usize, setting: &str, title: &str, current: &str) {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    // El residente acaba de recibir el clic: cede al hijo el primer plano.
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }
    let _ = std::process::Command::new(exe)
        .arg(PICK_FLAG)
        .args([widget, &copy.to_string(), setting, title, current])
        .spawn();
}

/// Lee el mensaje de `WM_COPYDATA`.
pub fn parse_message(data: &[u8]) -> Option<Picked> {
    if data.len() > MAX_MESSAGE {
        return None;
    }
    let v: Value = serde_json::from_slice(data).ok()?;
    Some(Picked {
        widget: v.get("widget")?.as_str()?.to_owned(),
        copy: usize::try_from(v.get("copy")?.as_u64()?).ok()?,
        setting: v.get("setting")?.as_str()?.to_owned(),
        place: v.get("place")?.clone(),
    })
}

// --- En el proceso hijo ------------------------------------------------------

/// Un resultado de la búsqueda.
#[derive(Debug, PartialEq)]
struct Found {
    place: Place,
    /// Región y país, para distinguir ciudades con el mismo nombre.
    detail: String,
}

type Outcome = Result<Vec<Found>, String>;

struct State {
    hwnd: HWND,
    edit: HWND,
    list: HWND,
    status: HWND,
    ok: HWND,
    /// Número de la última búsqueda: las respuestas anteriores se tiran.
    search: usize,
    found: Vec<Found>,
    widget: String,
    copy: usize,
    setting: String,
    current: String,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// Proceso hijo `--pick-place`. `args`: carpeta del widget, copia, ajuste,
/// título y lugar actual.
pub fn pick_here(args: &[String]) {
    let [widget, copy, setting, title, current] = args else {
        return;
    };
    let Ok(copy) = copy.parse() else {
        return;
    };
    unsafe {
        // Una sola ventana a la vez: si ya hay una, se trae delante.
        if let Ok(open) = FindWindowW(CLASS, None) {
            let _ = SetForegroundWindow(open);
            return;
        }
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = run(widget, copy, setting, title, current);
    }
}

unsafe fn run(
    widget: &str,
    copy: usize,
    setting: &str,
    title: &str,
    current: &str,
) -> windows::core::Result<()> {
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(proc),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hbrBackground: GetSysColorBrush(COLOR_WINDOW),
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassExW(&class);

        // La escala del monitor donde está el ratón, donde se abre (no
        // `GetDpiForSystem`, que es la de cuando se inició sesión).
        let mut at = POINT::default();
        let _ = GetCursorPos(&mut at);
        let (mut dpi, mut dpi_y) = (0, 0);
        let mon = MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST);
        if GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y).is_err() || dpi == 0 {
            dpi = GetDpiForSystem();
        }
        let s = |v: i32| v * dpi as i32 / 96;
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU;
        let (cw, ch) = (380, 340);
        let mut r = RECT {
            left: 0,
            top: 0,
            right: s(cw),
            bottom: s(ch),
        };
        AdjustWindowRectExForDpi(&mut r, style, false, WINDOW_EX_STYLE(0), dpi)?;
        let (ww, wh) = (r.right - r.left, r.bottom - r.top);
        // Centrada en el monitor donde está el ratón (donde se hizo clic).
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let _ = GetMonitorInfoW(MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST), &mut mi);
        let wa = mi.rcWork;
        let (x, y) = (
            wa.left + (wa.right - wa.left - ww) / 2,
            wa.top + (wa.bottom - wa.top - wh) / 2,
        );
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS,
            &HSTRING::from(title),
            style,
            x,
            y,
            ww,
            wh,
            None,
            None,
            Some(instance.into()),
            None,
        )?;

        let child = |class: PCWSTR,
                     text: &str,
                     style: i32,
                     ex: WINDOW_EX_STYLE,
                     id: i32,
                     (x, y, w, h): (i32, i32, i32, i32)| {
            CreateWindowExW(
                ex,
                class,
                &HSTRING::from(text),
                WS_CHILD | WS_VISIBLE | WINDOW_STYLE(style as u32),
                s(x),
                s(y),
                s(w),
                s(h),
                Some(hwnd),
                Some(HMENU(id as isize as _)),
                Some(instance.into()),
                None,
            )
        };
        let tab = WS_TABSTOP.0 as i32;
        let label = child(
            w!("STATIC"),
            crate::lang::t(
                "Type the name and choose from the list:",
                "Escribe el nombre y elige en la lista:",
            ),
            0,
            WINDOW_EX_STYLE(0),
            0,
            (16, 16, 348, 20),
        )?;
        let edit = child(
            w!("EDIT"),
            "",
            tab | ES_AUTOHSCROLL,
            WS_EX_CLIENTEDGE,
            ID_EDIT,
            (16, 40, 348, 26),
        )?;
        let list = child(
            w!("LISTBOX"),
            "",
            tab | WS_VSCROLL.0 as i32 | LBS_NOTIFY | LBS_NOINTEGRALHEIGHT,
            WS_EX_CLIENTEDGE,
            ID_LIST,
            (16, 76, 348, 184),
        )?;
        let now = if current.is_empty() {
            String::new()
        } else {
            crate::tr!("Now: {current}", "Ahora: {current}")
        };
        let status = child(
            w!("STATIC"),
            &now,
            SS_NOPREFIX | SS_ENDELLIPSIS,
            WINDOW_EX_STYLE(0),
            0,
            (16, 268, 348, 20),
        )?;
        let ok = child(
            w!("BUTTON"),
            crate::lang::t("OK", "Aceptar"),
            tab | BS_DEFPUSHBUTTON,
            WINDOW_EX_STYLE(0),
            ID_OK,
            (164, 298, 96, 28),
        )?;
        let cancel = child(
            w!("BUTTON"),
            crate::lang::t("Cancel", "Cancelar"),
            tab | BS_PUSHBUTTON,
            WINDOW_EX_STYLE(0),
            ID_CANCEL,
            (268, 298, 96, 28),
        )?;
        let _ = EnableWindow(ok, false);

        // La fuente de los diálogos de Windows (Segoe UI) a estos ppp.
        let mut ncm = NONCLIENTMETRICSW {
            cbSize: size_of::<NONCLIENTMETRICSW>() as u32,
            ..Default::default()
        };
        if SystemParametersInfoForDpi(
            SPI_GETNONCLIENTMETRICS.0,
            ncm.cbSize,
            Some(&mut ncm as *mut _ as _),
            0,
            dpi,
        )
        .is_ok()
        {
            let font = CreateFontIndirectW(&ncm.lfMessageFont);
            for c in [label, edit, list, status, ok, cancel] {
                SendMessageW(
                    c,
                    WM_SETFONT,
                    Some(WPARAM(font.0 as usize)),
                    Some(LPARAM(0)),
                );
            }
        }
        SendMessageW(edit, EM_LIMITTEXT, Some(WPARAM(MAX_TEXT)), None);
        let cue = HSTRING::from(crate::lang::t("e.g. Lima", "p. ej. Lima"));
        SendMessageW(
            edit,
            EM_SETCUEBANNER,
            Some(WPARAM(1)),
            Some(LPARAM(cue.as_ptr() as isize)),
        );

        STATE.with(|st| {
            *st.borrow_mut() = Some(State {
                hwnd,
                edit,
                list,
                status,
                ok,
                search: 0,
                found: Vec::new(),
                widget: widget.to_owned(),
                copy,
                setting: setting.to_owned(),
                current: now,
            })
        });
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(edit));

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            // Flechas en el campo: mueven la selección de la lista.
            if msg.message == WM_KEYDOWN && msg.hwnd == edit {
                let step = match msg.wParam.0 as u16 {
                    k if k == VK_DOWN.0 => Some(1),
                    k if k == VK_UP.0 => Some(-1),
                    _ => None,
                };
                if let Some(step) = step {
                    move_selection(step);
                    continue;
                }
            }
            if IsDialogMessageW(hwnd, &msg).as_bool() {
                continue;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        Ok(())
    }
}

extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_COMMAND => {
                let (id, code) = ((wp.0 & 0xFFFF) as i32, ((wp.0 >> 16) & 0xFFFF) as u32);
                match (id, code) {
                    (ID_EDIT, EN_CHANGE) => {
                        SetTimer(Some(hwnd), SEARCH_TIMER, DEBOUNCE_MS, None);
                    }
                    (ID_LIST, LBN_SELCHANGE) => update_ok(),
                    (ID_LIST, LBN_DBLCLK) | (ID_OK, _) => accept(),
                    (ID_CANCEL, _) => {
                        let _ = DestroyWindow(hwnd);
                    }
                    _ => {}
                }
                LRESULT(0)
            }
            WM_TIMER if wp.0 == SEARCH_TIMER => {
                let _ = KillTimer(Some(hwnd), SEARCH_TIMER);
                start_search();
                LRESULT(0)
            }
            RESULTS_MSG => {
                let outcome = Box::from_raw(lp.0 as *mut Outcome);
                show_results(wp.0, *outcome);
                LRESULT(0)
            }
            // Los textos sobre el fondo blanco de la ventana.
            WM_CTLCOLORSTATIC => {
                SetBkMode(HDC(wp.0 as _), TRANSPARENT);
                LRESULT(GetSysColorBrush(COLOR_WINDOW).0 as isize)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

fn set_text(hwnd: HWND, text: &str) {
    unsafe {
        let _ = SetWindowTextW(hwnd, &HSTRING::from(text));
    }
}

/// Busca lo escrito, en otro hilo para que la ventana siga respondiendo.
fn start_search() {
    STATE.with(|st| {
        let mut st = st.borrow_mut();
        let Some(s) = st.as_mut() else {
            return;
        };
        let mut buf = [0u16; MAX_TEXT + 1];
        let n = unsafe { GetWindowTextW(s.edit, &mut buf) }.max(0) as usize;
        let query = String::from_utf16_lossy(&buf[..n]).trim().to_owned();
        s.search += 1;
        if query.chars().count() < 2 {
            clear(s);
            set_text(
                s.status,
                if query.is_empty() {
                    &s.current
                } else {
                    crate::lang::t("Type at least 2 letters.", "Escribe al menos 2 letras.")
                },
            );
            return;
        }
        set_text(s.status, crate::lang::t("Searching…", "Buscando…"));
        let (hwnd, id) = (s.hwnd.0 as isize, s.search);
        std::thread::spawn(move || {
            let outcome = Box::into_raw(Box::new(search(&query)));
            let posted = unsafe {
                PostMessageW(
                    Some(HWND(hwnd as _)),
                    RESULTS_MSG,
                    WPARAM(id),
                    LPARAM(outcome as isize),
                )
            };
            // Sin ventana (ya se cerró): se libera aquí.
            if posted.is_err() {
                drop(unsafe { Box::from_raw(outcome) });
            }
        });
    });
}

fn clear(s: &mut State) {
    s.found.clear();
    unsafe {
        SendMessageW(s.list, LB_RESETCONTENT, None, None);
        let _ = EnableWindow(s.ok, false);
    }
}

fn show_results(id: usize, outcome: Outcome) {
    STATE.with(|st| {
        let mut st = st.borrow_mut();
        let Some(s) = st.as_mut() else {
            return;
        };
        if id != s.search {
            return; // ya se escribió otra cosa
        }
        clear(s);
        match outcome {
            Ok(found) if found.is_empty() => set_text(
                s.status,
                crate::lang::t(
                    "No place with that name was found.",
                    "No se encontró ningún lugar con ese nombre.",
                ),
            ),
            Ok(found) => {
                for f in &found {
                    let line = if f.detail.is_empty() {
                        f.place.name.clone()
                    } else {
                        format!("{} — {}", f.place.name, f.detail)
                    };
                    unsafe {
                        SendMessageW(
                            s.list,
                            LB_ADDSTRING,
                            None,
                            Some(LPARAM(HSTRING::from(line).as_ptr() as isize)),
                        );
                    }
                }
                unsafe {
                    SendMessageW(s.list, LB_SETCURSEL, Some(WPARAM(0)), None);
                    let _ = EnableWindow(s.ok, true);
                }
                set_text(s.status, "");
                s.found = found;
            }
            Err(_) => set_text(
                s.status,
                crate::lang::t(
                    "The search failed. Are you connected to the internet?",
                    "No se pudo buscar. ¿Hay conexión a internet?",
                ),
            ),
        }
    });
}

fn selected(s: &State) -> Option<usize> {
    let i = unsafe { SendMessageW(s.list, LB_GETCURSEL, None, None) }.0;
    usize::try_from(i).ok().filter(|i| *i < s.found.len())
}

fn update_ok() {
    STATE.with(|st| {
        if let Some(s) = st.borrow().as_ref() {
            unsafe {
                let _ = EnableWindow(s.ok, selected(s).is_some());
            }
        }
    });
}

fn move_selection(step: isize) {
    STATE.with(|st| {
        if let Some(s) = st.borrow().as_ref() {
            if s.found.is_empty() {
                return;
            }
            let i = selected(s).map_or(0, |i| i as isize + step);
            let i = i.clamp(0, s.found.len() as isize - 1);
            unsafe {
                SendMessageW(s.list, LB_SETCURSEL, Some(WPARAM(i as usize)), None);
            }
        }
    });
}

/// Envía el lugar elegido al residente y cierra.
fn accept() {
    // Fuera del préstamo: el aviso abre su propio bucle de mensajes.
    let picked = STATE.with(|st| {
        let st = st.borrow();
        let s = st.as_ref()?;
        let f = &s.found[selected(s)?];
        let msg = json!({
            "widget": s.widget,
            "copy": s.copy,
            "setting": s.setting,
            "place": { "name": f.place.name, "lat": f.place.lat, "lon": f.place.lon },
        });
        Some((s.hwnd, msg.to_string()))
    });
    let Some((hwnd, msg)) = picked else {
        return;
    };
    unsafe {
        if !send_to_resident(msg.as_bytes()) {
            MessageBoxW(
                Some(hwnd),
                crate::lang::t(
                    w!("Harusaka isn’t running."),
                    w!("Harusaka no está en marcha."),
                ),
                w!("Harusaka"),
                MB_ICONWARNING,
            );
        }
        let _ = DestroyWindow(hwnd);
    }
}

fn send_to_resident(data: &[u8]) -> bool {
    unsafe {
        let Ok(host) = FindWindowW(crate::HOST_CLASS, None) else {
            return false;
        };
        let cds = COPYDATASTRUCT {
            dwData: COPY_PLACE,
            cbData: data.len() as u32,
            lpData: data.as_ptr() as *mut _,
        };
        SendMessageW(
            host,
            WM_COPYDATA,
            None,
            Some(LPARAM(&cds as *const _ as isize)),
        );
        true
    }
}

fn search(query: &str) -> Outcome {
    let spec = HttpSpec {
        url: format!(
            "https://{GEO_HOST}/v1/search?name={}&count={RESULTS}&language={}&format=json",
            settings::url_encode(query),
            crate::lang::get().code()
        ),
        host: GEO_HOST.into(),
        fields: Vec::new(),
        tpl: Vec::new(),
    };
    let body = unsafe { crate::net::get(&spec)? };
    parse_results(&body)
}

/// Los resultados del buscador de Open-Meteo: `results`, cada uno con `name`,
/// `latitude`, `longitude` y, si los hay, `admin1` (región) y `country`. Sin
/// `results`, ninguno.
fn parse_results(body: &[u8]) -> Outcome {
    let v: Value = serde_json::from_slice(body).map_err(|e| e.to_string())?;
    let Some(list) = v.get("results").and_then(Value::as_array) else {
        return Ok(Vec::new());
    };
    let text = |r: &Value, k: &str| {
        r.get(k)
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("")
            .to_owned()
    };
    Ok(list
        .iter()
        .take(RESULTS)
        .filter_map(|r| {
            let name: String = text(r, "name").chars().take(MAX_TEXT).collect();
            let lat = r
                .get("latitude")?
                .as_f64()
                .filter(|x| (-90.0..=90.0).contains(x))?;
            let lon = r
                .get("longitude")?
                .as_f64()
                .filter(|x| (-180.0..=180.0).contains(x))?;
            if name.is_empty() {
                return None;
            }
            let mut detail: Vec<String> = Vec::new();
            for k in ["admin1", "country"] {
                let t = text(r, k);
                if !t.is_empty() && t != name && !detail.contains(&t) {
                    detail.push(t);
                }
            }
            Some(Found {
                place: Place { name, lat, lon },
                detail: detail.join(", "),
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_search_results() {
        let body = r#"{"results": [
            {"name": "Lima", "latitude": -12.04318, "longitude": -77.02824, "country": "Perú", "admin1": "Lima"},
            {"name": "Lima", "latitude": 40.74255, "longitude": -84.10523, "country": "Estados Unidos", "admin1": "Ohio"},
            {"name": "", "latitude": 1, "longitude": 1},
            {"name": "Mal", "latitude": 100, "longitude": 1}
        ]}"#;
        let found = parse_results(body.as_bytes()).unwrap();
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].detail, "Perú"); // la región se llama igual
        assert_eq!(found[1].detail, "Ohio, Estados Unidos");
        assert_eq!(found[1].place.lat, 40.74255);
        // Sin resultados, la respuesta no trae la clave.
        assert_eq!(
            parse_results(br#"{"generationtime_ms": 0.5}"#).unwrap(),
            vec![]
        );
        assert!(parse_results(b"no").is_err());
    }

    #[test]
    fn reads_messages() {
        let msg = json!({
            "widget": "weather", "copy": 2, "setting": "city",
            "place": { "name": "Lima", "lat": -12.0, "lon": -77.0 },
        })
        .to_string();
        let p = parse_message(msg.as_bytes()).unwrap();
        assert_eq!(
            (p.widget.as_str(), p.copy, p.setting.as_str()),
            ("weather", 2, "city")
        );
        assert!(
            parse_message(br#"{"widget": "weather", "copy": -1, "setting": "city", "place": {}}"#)
                .is_none()
        );
        assert!(parse_message(&vec![b' '; MAX_MESSAGE + 1]).is_none());
    }
}
