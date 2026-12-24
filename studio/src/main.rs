//! Harusaka Studio: galería y ajustes de Harusaka.
//!
//! Un programa aparte, no residente: se abre desde la bandeja de Harusaka y
//! al cerrarlo no queda nada. La interfaz es una página web (carpeta `ui/`,
//! dentro del ejecutable) en WebView2, el motor web que trae Windows 11.
//!
//! Studio no escribe los archivos de Harusaka. Pide el estado al residente y
//! le envía las órdenes con `WM_COPYDATA` (ver `src/studio.rs` del motor),
//! que las valida y las ejecuta: `escritorio.json` tiene un único escritor.
//! Lo único que hace Studio por su cuenta es lo que no toca el escritorio:
//! abrir el instalador de paquetes, la carpeta de widgets o un enlace,
//! buscar ciudades (la página, en el buscador de Open-Meteo) y descargar el
//! catálogo de «Widgets» (ver `explore`), cuyos paquetes instala el
//! instalador de siempre. Los widgets que se crean aquí se editan en una
//! carpeta propia, y los dibuja y los guarda `harusaka.exe` (ver `maker`).

#![windows_subsystem = "windows"]

use std::borrow::Cow;
use std::cell::RefCell;
use std::num::NonZeroIsize;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicIsize, Ordering};

#[path = "../../src/catalog.rs"]
mod catalog;
mod desks;
mod explore;
#[path = "../../src/lang.rs"]
mod lang;
mod maker;
mod official;
mod zones;

use raw_window_handle::{
    HandleError, HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle,
};
use serde_json::Value;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CAPTION_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2,
};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};
use wry::RequestAsyncResponder;
use wry::dpi::{PhysicalPosition, PhysicalSize};
use wry::http::{Request, Response};
use wry::{NewWindowResponse, Rect, WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows};

// Lo mismo que en `src/studio.rs` del motor.
const CLASS: PCWSTR = w!("HarusakaStudio");
const HOST_CLASS: PCWSTR = w!("HarusakaHost");
const COPY_COMMAND: usize = 0x4853_5431;
const COPY_STATE: usize = 0x4853_5432;
/// Del residente: enseñar una copia elegida, `{"widget": "clock", "copy": 1}`.
/// Lo mismo llega como argumento tras `--focus` si Studio no estaba abierto.
const COPY_FOCUS: usize = 0x4853_5433;
const FOCUS_FLAG: &str = "--focus";
const CHANGED_MSG: u32 = WM_APP + 1;
const MAX_COMMAND: usize = 4096;
/// Órdenes de la página pendientes de enviar (ver `OUTBOX`).
const OUTBOX_MSG: u32 = WM_APP + 2;
/// JavaScript que piden los hilos de «Widgets» (ver `SCRIPTS`).
const SCRIPT_MSG: u32 = WM_APP + 3;
/// Estado más grande que se acepta del residente.
const MAX_STATE: usize = 1 << 20;
/// Vista previa más grande que se sirve.
const MAX_PREVIEW: u64 = 4 << 20;
/// Origen de la página (WebView2 sirve `harusaka://` así).
const ORIGIN: &str = "http://harusaka.localhost/";

const INDEX: &str = include_str!("../ui/index.html");
const STYLE: &str = include_str!("../ui/style.css");
const SCRIPT: &str = include_str!("../ui/app.js");
/// El editor de widgets.
const MAKER: &str = include_str!("../ui/crear.js");
/// Su panel de código, instrucciones para una IA y guía.
const CODE: &str = include_str!("../ui/codigo.js");
const MEJIRO: &str = include_str!("../ui/mejiro.js");
/// Los escritorios guardados y compartidos.
const DESKS: &str = include_str!("../ui/escritorios.js");
/// El logo del menú lateral: el mismo archivo que el del proyecto.
const LOGO: &str = include_str!("../../assets/logo/harusaka.svg");
/// El mejiro, la mascota: las poses que usa la página, por su nombre.
const BIRDS: [(&str, &str); 7] = [
    (
        "normal",
        include_str!("../../assets/mascota/mejiro-normal.svg"),
    ),
    (
        "saluda",
        include_str!("../../assets/mascota/mejiro-saluda.svg"),
    ),
    (
        "duerme",
        include_str!("../../assets/mascota/mejiro-duerme.svg"),
    ),
    (
        "busca",
        include_str!("../../assets/mascota/mejiro-busca.svg"),
    ),
    (
        "celebra",
        include_str!("../../assets/mascota/mejiro-celebra.svg"),
    ),
    ("rama", include_str!("../../assets/mascota/mejiro-rama.svg")),
    (
        "rama-duerme",
        include_str!("../../assets/mascota/mejiro-rama-duerme.svg"),
    ),
];

/// Lo que se sabe del último estado, para lo que se pide fuera de la página:
/// las carpetas de los widgets (vistas previas) y la carpeta de widgets.
#[derive(Default)]
struct Known {
    widgets: Vec<(String, PathBuf)>,
    dir: Option<PathBuf>,
    /// El color de Harusaka, para dibujar las plantillas.
    color: Option<String>,
}

/// La ventana de Studio, para los hilos (un `HWND` no se comparte entre hilos).
static MAIN: AtomicIsize = AtomicIsize::new(0);
/// JavaScript pendiente de ejecutar en la página, pedido desde otros hilos:
/// solo el hilo de la ventana llama al WebView.
static SCRIPTS: Mutex<Vec<String>> = Mutex::new(Vec::new());

static KNOWN: Mutex<Known> = Mutex::new(Known {
    widgets: Vec::new(),
    dir: None,
    color: None,
});

thread_local! {
    static WEBVIEW: RefCell<Option<WebView>> = const { RefCell::new(None) };
    static HWND_MAIN: RefCell<HWND> = const { RefCell::new(HWND(std::ptr::null_mut())) };
    /// Órdenes de la página: se envían fuera del aviso de WebView2, porque
    /// la respuesta del residente vuelve a entrar en la ventana.
    static OUTBOX: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// Copia que enseñar cuando la página esté lista (de `--focus`).
    static PENDING_FOCUS: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// `{"widget": "<carpeta>", "copy": <n>}` (una copia) o `{"page": "<página>"}`
/// (una página de Studio, de la lista), revisado y reescrito, para pasarlo a
/// la página como JSON (nunca el texto recibido tal cual).
fn focus_json(raw: &[u8]) -> Option<String> {
    let v: Value = serde_json::from_slice(raw).ok()?;
    if let Some(page) = v.get("page").and_then(Value::as_str) {
        const PAGES: [&str; 5] = ["escritorio", "widgets", "instalados", "ajustes", "crear"];
        return PAGES
            .contains(&page)
            .then(|| serde_json::json!({ "page": page }).to_string());
    }
    // Un escritorio compartido que se abrió con Harusaka.
    if let Some(file) = v.get("desk").and_then(Value::as_str) {
        let ok = file.len() <= 1024 && file.to_ascii_lowercase().ends_with(".hdesk");
        return ok.then(|| serde_json::json!({ "desk": file }).to_string());
    }
    let widget = v.get("widget")?.as_str()?;
    let copy = v.get("copy")?.as_u64()?;
    (widget.len() <= 128).then(|| serde_json::json!({ "widget": widget, "copy": copy }).to_string())
}

/// Trae la ventana de Studio delante (también si estaba minimizada).
fn bring_front(hwnd: HWND) {
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = SetForegroundWindow(hwnd);
    }
}

struct Parent(HWND);

impl HasWindowHandle for Parent {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let h = NonZeroIsize::new(self.0.0 as isize).ok_or(HandleError::Unavailable)?;
        let raw = RawWindowHandle::Win32(Win32WindowHandle::new(h));
        // SAFETY: la ventana vive más que el WebView (se destruye después).
        Ok(unsafe { WindowHandle::borrow_raw(raw) })
    }
}

fn main() {
    lang::init();
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        // Un solo Studio: si ya está abierto, se trae delante.
        if let Ok(open) = FindWindowW(CLASS, None) {
            if IsIconic(open).as_bool() {
                let _ = ShowWindow(open, SW_RESTORE);
            }
            let _ = SetForegroundWindow(open);
            return;
        }
    }
    // `--focus <json>`: abrir con esa copia elegida (desde el menú de un widget).
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() == Some(FOCUS_FLAG)
        && let Some(f) = args.next().and_then(|a| focus_json(a.as_bytes()))
    {
        PENDING_FOCUS.with(|p| *p.borrow_mut() = Some(f));
    }
    if let Err(e) = run() {
        let msg = HSTRING::from(crate::tr!(
            "Harusaka Studio couldn’t be opened.\n\n{e}\n\nStudio needs WebView2, which comes with Windows 11.",
            "No se pudo abrir Harusaka Studio.\n\n{e}\n\nStudio necesita WebView2, que viene con Windows 11."
        ));
        unsafe {
            MessageBoxW(None, &msg, w!("Harusaka Studio"), MB_ICONERROR);
        }
    }
}

/// Opciones del navegador de WebView2. Sin ellas, como Edge, descarga
/// componentes que Studio no usa (listas de bloqueo de anuncios,
/// reconocimiento de voz, diccionarios de guiones…) y guarda cachés de la
/// GPU: ~37 MB en disco. Las tres primeras son las que `wry` pone por
/// defecto, que se pierden al pasar opciones propias.
const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection \
    --disable-component-update --disable-gpu-shader-disk-cache --disk-cache-size=1048576";

/// Carpetas del perfil de WebView2 que dejaron versiones anteriores de
/// Studio (antes de `BROWSER_ARGS`): componentes descargados y cachés. Se
/// borran antes de abrir el WebView, que es cuando nadie las usa.
const LEFTOVERS: &[&str] = &[
    "Subresource Filter",
    "component_crx_cache",
    "Speech Recognition",
    "hyphen-data",
    "Trust Protection Lists",
    "GPUPersistentCache",
    "ShaderCache",
    "Default/Cache",
    "Default/GPUCache",
    "Default/DawnWebGPUCache",
    "Default/DawnGraphiteCache",
];

fn remove_leftovers(data: &std::path::Path) {
    let profile = data.join("EBWebView");
    for dir in LEFTOVERS {
        let _ = std::fs::remove_dir_all(profile.join(dir));
    }
}

fn run() -> Result<(), String> {
    let hwnd = unsafe { create_window() }.map_err(|e| e.to_string())?;
    HWND_MAIN.with(|h| *h.borrow_mut() = hwnd);
    MAIN.store(hwnd.0 as isize, Ordering::Relaxed);

    let data =
        std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("Harusaka").join("Studio"));
    if let Some(d) = &data {
        remove_leftovers(d);
    }
    let mut context = WebContext::new(data);
    let webview = WebViewBuilder::new_with_web_context(&mut context)
        .with_asynchronous_custom_protocol("harusaka".into(), serve)
        .with_url("harusaka://localhost/")
        .with_ipc_handler(|req: Request<String>| {
            OUTBOX.with(|o| o.borrow_mut().push(req.into_body()));
            let hwnd = HWND_MAIN.with(|h| *h.borrow());
            unsafe {
                let _ = PostMessageW(Some(hwnd), OUTBOX_MSG, WPARAM(0), LPARAM(0));
            }
        })
        // Solo la página propia: los enlaces externos se abren con `open`.
        .with_navigation_handler(|url| url.starts_with(ORIGIN) || url.starts_with("harusaka://"))
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_background_color((32, 32, 36, 255))
        .with_devtools(cfg!(debug_assertions))
        .with_browser_accelerator_keys(false)
        .with_additional_browser_args(BROWSER_ARGS)
        .with_bounds(client_rect(hwnd))
        .build_as_child(&Parent(hwnd))
        .map_err(|e| e.to_string())?;
    WEBVIEW.with(|w| *w.borrow_mut() = Some(webview));

    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    maker::finish();
    Ok(())
}

unsafe fn create_window() -> windows::core::Result<HWND> {
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(proc),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            // El icono de Harusaka, si el ejecutable lo trae.
            hIcon: LoadIconW(Some(instance.into()), PCWSTR(1 as _)).unwrap_or_default(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassExW(&class);
        // 1200 × 780 a 96 ppp, centrada en el monitor del ratón y sin pasar
        // de su área de trabajo.
        let mut pt = Default::default();
        let _ = GetCursorPos(&mut pt);
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let _ = GetMonitorInfoW(MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST), &mut mi);
        let wa = mi.rcWork;
        let dpi = windows::Win32::UI::HiDpi::GetDpiForSystem() as i32;
        let w = (1200 * dpi / 96).min(wa.right - wa.left);
        let h = (780 * dpi / 96).min(wa.bottom - wa.top);
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS,
            w!("Harusaka Studio"),
            WS_OVERLAPPEDWINDOW,
            wa.left + (wa.right - wa.left - w) / 2,
            wa.top + (wa.bottom - wa.top - h) / 2,
            w,
            h,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        // Barra de título oscura, del color del menú lateral (#1a1a1e).
        let dark: i32 = 1;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark as *const _ as _,
            4,
        );
        let caption: u32 = 0x001E_1A1A;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_CAPTION_COLOR, &caption as *const _ as _, 4);
        Ok(hwnd)
    }
}

fn client_rect(hwnd: HWND) -> Rect {
    let mut r = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut r);
    }
    Rect {
        position: PhysicalPosition::new(0, 0).into(),
        size: PhysicalSize::new((r.right - r.left) as u32, (r.bottom - r.top) as u32).into(),
    }
}

extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_SIZE => {
                WEBVIEW.with(|w| {
                    if let Ok(w) = w.try_borrow()
                        && let Some(w) = w.as_ref()
                    {
                        let _ = w.set_bounds(client_rect(hwnd));
                    }
                });
                LRESULT(0)
            }
            WM_GETMINMAXINFO => {
                let dpi = GetDpiForWindow(hwnd).max(96) as i32;
                let info = &mut *(lp.0 as *mut MINMAXINFO);
                info.ptMinTrackSize.x = 860 * dpi / 96;
                info.ptMinTrackSize.y = 560 * dpi / 96;
                LRESULT(0)
            }
            // El estado, como respuesta a `{"cmd": "state"}`.
            WM_COPYDATA => {
                let cds = &*(lp.0 as *const COPYDATASTRUCT);
                if cds.dwData == COPY_STATE
                    && (cds.cbData as usize) <= MAX_STATE
                    && !cds.lpData.is_null()
                {
                    let data =
                        std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize);
                    if let Ok(state) = std::str::from_utf8(data) {
                        show_state(state);
                    }
                } else if cds.dwData == COPY_FOCUS
                    && (cds.cbData as usize) <= MAX_COMMAND
                    && !cds.lpData.is_null()
                {
                    let data =
                        std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize);
                    if let Some(f) = focus_json(data) {
                        bring_front(hwnd);
                        eval(&format!("hk.focus({f})"));
                    }
                }
                LRESULT(1)
            }
            CHANGED_MSG => {
                request_state();
                LRESULT(0)
            }
            SCRIPT_MSG => {
                let scripts =
                    std::mem::take(&mut *SCRIPTS.lock().unwrap_or_else(|e| e.into_inner()));
                for js in scripts {
                    eval(&js);
                }
                LRESULT(0)
            }
            OUTBOX_MSG => {
                let out = OUTBOX.with(|o| std::mem::take(&mut *o.borrow_mut()));
                for m in out {
                    handle_page(&m);
                }
                LRESULT(0)
            }
            WM_DESTROY => {
                // El WebView antes que la ventana que lo contiene.
                WEBVIEW.with(|w| w.borrow_mut().take());
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

/// Ejecuta JavaScript en la página.
fn eval(js: &str) {
    WEBVIEW.with(|w| {
        if let Ok(w) = w.try_borrow()
            && let Some(w) = w.as_ref()
        {
            let _ = w.evaluate_script(js);
        }
    });
}

/// Ejecuta JavaScript en la página desde cualquier hilo.
fn eval_later(js: String) {
    SCRIPTS.lock().unwrap_or_else(|e| e.into_inner()).push(js);
    let hwnd = HWND(MAIN.load(Ordering::Relaxed) as *mut _);
    unsafe {
        let _ = PostMessageW(Some(hwnd), SCRIPT_MSG, WPARAM(0), LPARAM(0));
    }
}

/// La ventana anfitriona de Harusaka, si está en marcha.
fn host() -> Option<HWND> {
    unsafe { FindWindowW(HOST_CLASS, None) }.ok()
}

/// Envía una orden al residente.
fn send(host: HWND, cmd: &str) {
    let me = HWND_MAIN.with(|h| *h.borrow());
    let cds = COPYDATASTRUCT {
        dwData: COPY_COMMAND,
        cbData: cmd.len() as u32,
        lpData: cmd.as_ptr() as *mut _,
    };
    unsafe {
        SendMessageTimeoutW(
            host,
            WM_COPYDATA,
            WPARAM(me.0 as usize),
            LPARAM(&cds as *const _ as isize),
            SMTO_ABORTIFHUNG,
            5000,
            None,
        );
    }
}

fn request_state() {
    match host() {
        // La respuesta llega en `WM_COPYDATA` antes de que vuelva `send`.
        Some(h) => send(h, r#"{"cmd":"state"}"#),
        None => eval("hk.offline()"),
    }
}

fn show_state(state: &str) {
    let Ok(v) = serde_json::from_str::<Value>(state) else {
        return;
    };
    // El idioma, antes que la página: si cambió, la vuelve a pedir.
    if let Some(l) = v
        .get("lang")
        .and_then(Value::as_str)
        .and_then(lang::Lang::parse)
    {
        lang::set(l);
    }
    // Las carpetas de los widgets oficiales, comprobados (ver `official`).
    let mut official: Vec<String> = Vec::new();
    {
        let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
        known.color = v.get("color").and_then(Value::as_str).map(str::to_owned);
        known.dir = v.get("dir").and_then(Value::as_str).map(PathBuf::from);
        known.widgets = v
            .get("widgets")
            .and_then(Value::as_array)
            .map(|list| {
                list.iter()
                    .filter_map(|w| {
                        let folder = w.get("folder")?.as_str()?.to_owned();
                        let path = PathBuf::from(w.get("path")?.as_str()?);
                        Some((folder, path))
                    })
                    .collect()
            })
            .unwrap_or_default();
        official.extend(
            known
                .widgets
                .iter()
                .filter(|(_, dir)| official::is_official(dir))
                .map(|(folder, _)| folder.clone()),
        );
    }
    let mem = host()
        .and_then(private_memory)
        .map_or("null".to_owned(), |b| b.to_string());
    eval(&format!(
        "hk.state({state}, {mem}, {})",
        Value::from(official)
    ));
}

/// Memoria de Harusaka: el conjunto de trabajo privado, la cifra de
/// referencia del proyecto (ver `CLAUDE.md`).
fn private_memory(host: HWND) -> Option<u64> {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(host, Some(&mut pid));
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut pmc = PROCESS_MEMORY_COUNTERS_EX2 {
            cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32,
            ..Default::default()
        };
        let ok = GetProcessMemoryInfo(
            process,
            &mut pmc as *mut _ as *mut PROCESS_MEMORY_COUNTERS,
            pmc.cb,
        );
        let _ = CloseHandle(process);
        ok.ok()?;
        Some(pmc.PrivateWorkingSetSize as u64)
    }
}

/// Un mensaje de la página (`window.ipc.postMessage`).
fn handle_page(msg: &str) {
    let Ok(v) = serde_json::from_str::<Value>(msg) else {
        return;
    };
    match v.get("cmd").and_then(Value::as_str) {
        Some("ready") => {
            request_state();
            if let Some(f) = PENDING_FOCUS.with(|p| p.borrow_mut().take()) {
                eval(&format!("hk.focus({f})"));
            }
        }
        Some("state") => request_state(),
        Some("zones") => eval(&format!("hk.zones({})", zones::list())),
        Some("open") => {
            if let Some(url) = v.get("url").and_then(Value::as_str)
                && is_web_link(url)
            {
                shell_open(url);
            }
        }
        Some("folder") => {
            let dir = KNOWN.lock().ok().and_then(|k| k.dir.clone());
            if let Some(dir) = dir.filter(|d| d.is_dir()) {
                shell_open(&dir.to_string_lossy());
            }
        }
        Some("install") => launch_harusaka(&["--install"]),
        // «Widgets»: el índice del catálogo, en un hilo aparte.
        Some("catalog") => {
            std::thread::spawn(|| {
                let js = match explore::load() {
                    Ok(list) => format!("hk.catalog({list})"),
                    Err(e) => format!("hk.catalogError({})", Value::from(e)),
                };
                eval_later(js);
            });
        }
        // Instalar un widget del catálogo, por su `id`.
        Some("get") => {
            let Some(id) = v
                .get("id")
                .and_then(Value::as_str)
                .filter(|i| i.len() <= 100)
            else {
                return;
            };
            let id = id.to_owned();
            let Ok(exe) = std::env::current_exe() else {
                return;
            };
            let harusaka = exe.with_file_name("harusaka.exe");
            unsafe {
                let _ = AllowSetForegroundWindow(ASFW_ANY);
            }
            std::thread::spawn(move || {
                let err = explore::install(&id, &harusaka).err();
                eval_later(format!(
                    "hk.got({}, {})",
                    Value::from(id),
                    err.map_or(Value::Null, Value::from)
                ));
            });
        }
        Some("start") => launch_harusaka(&[]),
        // El resto son órdenes para el residente, que las valida.
        Some(_) if msg.len() <= MAX_COMMAND => match host() {
            Some(h) => send(h, msg),
            None => eval("hk.offline()"),
        },
        _ => {}
    }
}

fn is_web_link(url: &str) -> bool {
    url.starts_with("https://") && !url.chars().any(|c| c.is_whitespace() || c.is_control())
}

fn shell_open(target: &str) {
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(target),
            None,
            None,
            SW_SHOWNORMAL,
        );
    }
}

/// `harusaka.exe`, junto a Studio.
fn launch_harusaka(args: &[&str]) {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let harusaka = exe.with_file_name("harusaka.exe");
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }
    if std::process::Command::new(&harusaka)
        .args(args)
        .spawn()
        .is_err()
    {
        eval(&format!(
            "hk.error({})",
            Value::from(crate::tr!(
                "{} wasn’t found",
                "No se encontró {}",
                harusaka.display()
            ))
        ));
    }
}

/// Sirve la página y las vistas previas (`harusaka://`). Las del catálogo
/// pueden tener que descargarse: se responden desde un hilo aparte.
fn serve(_id: wry::WebViewId, req: Request<Vec<u8>>, responder: RequestAsyncResponder) {
    let path = req.uri().path();
    if let Some(id) = path
        .strip_prefix("/explore/")
        .and_then(|p| p.strip_suffix(".png"))
    {
        let id = id.to_owned();
        std::thread::spawn(move || {
            let png = explore::preview(&id).map(|png| ("image/png", Cow::Owned(png)));
            responder.respond(response(png));
        });
        return;
    }
    // El editor de widgets (ver `maker`): también espera a un proceso hijo.
    if let Some(what) = path.strip_prefix("/taller/") {
        let what = what.to_owned();
        std::thread::spawn(move || {
            let found = match what.strip_suffix(".png").filter(|w| !w.contains('/')) {
                Some(n) => maker::drawn(n).map(|png| ("image/png", Cow::Owned(png))),
                None => {
                    let widgets = KNOWN.lock().map(|k| k.widgets.clone()).unwrap_or_default();
                    let v = maker::answer(&what, req.body(), &widgets);
                    Some(("application/json", Cow::Owned(v.to_string().into_bytes())))
                }
            };
            responder.respond(response(found));
        });
        return;
    }
    let query = |k: &str| {
        let q = req.uri().query()?;
        q.split('&')
            .find_map(|p| p.strip_prefix(k)?.strip_prefix('='))
            .map(str::to_owned)
    };
    // Los escritorios compartidos (ver `desks`).
    if let Some(what) = path.strip_prefix("/escritorios/") {
        let what = what.to_owned();
        let (panel, accent) = (query("panel"), query("accent").and_then(accent));
        std::thread::spawn(move || {
            responder.respond(response(desks::serve(
                &what,
                req.body(),
                panel.as_deref(),
                accent.as_deref(),
            )));
        });
        return;
    }
    if let Some(name) = path
        .strip_prefix("/plantilla/")
        .and_then(|p| p.strip_suffix(".png"))
    {
        let name = name.to_owned();
        std::thread::spawn(move || {
            let color = KNOWN.lock().ok().and_then(|k| k.color.clone());
            let png = maker::template(&name, color.as_deref());
            responder.respond(response(png.map(|p| ("image/png", Cow::Owned(p)))));
        });
        return;
    }
    // Una miniatura del escritorio con el panel claro o de color.
    if let (Some(folder), Some(panel)) = (
        path.strip_prefix("/preview/").and_then(percent_decode),
        query("panel"),
    ) {
        // El de otro escritorio puede tener otro color.
        let other = query("accent").and_then(accent);
        std::thread::spawn(move || {
            let (dir, color) = KNOWN.lock().map_or((None, None), |k| {
                let dir = k.widgets.iter().find(|(f, _)| *f == folder);
                (dir.map(|(_, p)| p.clone()), other.or(k.color.clone()))
            });
            let png = dir
                .and_then(|d| maker::look(&d, &panel, color.as_deref()))
                // Mejor la de siempre que un hueco.
                .or_else(|| preview(&folder));
            responder.respond(response(png.map(|p| ("image/png", Cow::Owned(p)))));
        });
        return;
    }
    responder.respond(response(serve_now(path)));
}

/// Un color de la dirección, `RRGGBB`.
fn accent(s: String) -> Option<String> {
    (s.len() == 6 && s.bytes().all(|b| b.is_ascii_hexdigit())).then(|| format!("#{s}"))
}

/// La página, marcada con el idioma en uso: `app.js` pone los textos.
fn index() -> String {
    let lang = format!("<html lang=\"{}\">", lang::get().code());
    INDEX.replacen("<html lang=\"en\">", &lang, 1)
}

fn serve_now(path: &str) -> Option<(&'static str, Cow<'static, [u8]>)> {
    match path {
        "/" | "/index.html" => Some(("text/html; charset=utf-8", Cow::Owned(index().into_bytes()))),
        "/style.css" => Some(("text/css; charset=utf-8", Cow::Borrowed(STYLE.as_bytes()))),
        "/app.js" => Some((
            "text/javascript; charset=utf-8",
            Cow::Borrowed(SCRIPT.as_bytes()),
        )),
        "/crear.js" => Some((
            "text/javascript; charset=utf-8",
            Cow::Borrowed(MAKER.as_bytes()),
        )),
        "/codigo.js" => Some((
            "text/javascript; charset=utf-8",
            Cow::Borrowed(CODE.as_bytes()),
        )),
        "/escritorios.js" => Some((
            "text/javascript; charset=utf-8",
            Cow::Borrowed(DESKS.as_bytes()),
        )),
        "/mejiro.js" => Some((
            "text/javascript; charset=utf-8",
            Cow::Borrowed(MEJIRO.as_bytes()),
        )),
        // De donde sale la pieza «Clima» del editor.
        "/clima.json" => {
            official::files("weather").map(|f| ("application/json", Cow::Borrowed(f[0].1)))
        }
        "/harusaka.svg" => Some(("image/svg+xml", Cow::Borrowed(LOGO.as_bytes()))),
        p => match p.strip_prefix("/mascota/") {
            Some(name) => bird(name).map(|svg| ("image/svg+xml", Cow::Borrowed(svg.as_bytes()))),
            None => p
                .strip_prefix("/preview/")
                .and_then(percent_decode)
                .and_then(|f| preview(&f))
                .map(|png| ("image/png", Cow::Owned(png))),
        },
    }
}

/// El dibujo del mejiro de `<pose>.svg`.
fn bird(name: &str) -> Option<&'static str> {
    let pose = name.strip_suffix(".svg")?;
    BIRDS.iter().find(|(p, _)| *p == pose).map(|(_, svg)| *svg)
}

fn response(found: Option<(&'static str, Cow<'static, [u8]>)>) -> Response<Cow<'static, [u8]>> {
    let builder = Response::builder().header(
        "Content-Security-Policy",
        "default-src 'self'; img-src 'self'; style-src 'self'; script-src 'self'; \
         connect-src 'self' https://geocoding-api.open-meteo.com",
    );
    let res = match found {
        Some((kind, body)) => builder.header("Content-Type", kind).body(body),
        None => builder.status(404).body(Cow::Borrowed(&[][..])),
    };
    res.unwrap_or_else(|_| Response::new(Cow::Borrowed(&[][..])))
}

/// `%XX` → bytes, en UTF-8.
fn percent_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// `preview.png` del widget de la carpeta `folder`: solo de los widgets del
/// último estado, nunca una ruta que pida la página.
fn preview(folder: &str) -> Option<Vec<u8>> {
    let dir = KNOWN
        .lock()
        .ok()?
        .widgets
        .iter()
        .find(|(f, _)| f == folder)
        .map(|(_, p)| p.clone())?;
    let file: &Path = &dir.join("preview.png");
    if std::fs::metadata(file).ok()?.len() > MAX_PREVIEW {
        return None;
    }
    std::fs::read(file).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// La página pide los dibujos del mejiro por su nombre: todos los que
    /// nombra se sirven, y nada más.
    #[test]
    fn serves_every_bird() {
        for (pose, _) in BIRDS {
            let (kind, svg) = serve_now(&format!("/mascota/{pose}.svg")).unwrap();
            assert_eq!(kind, "image/svg+xml");
            assert!(svg.starts_with(b"<svg"), "{pose}");
        }
        for text in [INDEX, SCRIPT, MAKER] {
            for part in text.split("src=\"mascota/").skip(1) {
                let name = part.split('"').next().unwrap();
                assert!(bird(name).is_some(), "{name}");
            }
            for call in ["bird(\"", "birdNote(\""] {
                for part in text.split(call).skip(1) {
                    let pose = part.split('"').next().unwrap();
                    assert!(bird(&format!("{pose}.svg")).is_some(), "{pose}");
                }
            }
        }
        // La página sale marcada con su idioma.
        for (l, tag) in [(lang::Lang::En, "en"), (lang::Lang::Es, "es")] {
            lang::set(l);
            assert!(index().contains(&format!("<html lang=\"{tag}\">")));
        }
        assert!(serve_now("/mascota/otra.svg").is_none());
        assert!(serve_now("/mascota/../app.js").is_none());
    }
}
