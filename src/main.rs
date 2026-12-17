//! Harusaka — Prototipo 2: programa residente con icono en la bandeja.
//!
//! Al arrancar se comprueba que no haya otra instancia, se lee el widget (ruta
//! por argumento, o `examples/clock` por defecto), se valida, se construye su
//! árbol y se dibuja. Los proveedores de datos solo se arrancan si algún texto
//! los usa, y el planificador central arma un único temporizador al próximo
//! vencimiento.
//!
//! Una ventana anfitriona oculta posee el icono de la bandeja. Su menú permite
//! recargar el widget (si el nuevo `widget.json` falla, se conserva el
//! anterior y se avisa del motivo) y salir.

#![windows_subsystem = "windows"]

mod sched;
mod time;
mod tray;
mod view;
mod widget;

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Shell::{NIN_SELECT, NINF_KEY};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

use sched::Scheduler;
use time::TimeProvider;
use tray::Tray;
use view::View;
use widget::{Node, Provider, Seg, Widget};

const MARGIN: f32 = 24.0;
const TIMER_ID: usize = 1;
const DEFAULT_WIDGET: &str = "examples/clock";
const WIDGET_CLASS: PCWSTR = w!("HarusakaWidget");
const HOST_CLASS: PCWSTR = w!("HarusakaHost");
/// Mutex con nombre en la sesión: si ya existe, hay otra instancia.
const INSTANCE_MUTEX: PCWSTR = w!("Local\\Harusaka.Instance");

/// Estado en ejecución de una fuente de datos. `None` si nadie la usa.
type Running = Option<TimeProvider>;

struct Engine {
    hwnd: HWND,
    widget: Widget,
    providers: Vec<Running>,
    sched: Scheduler,
    view: View,
    // Búferes reutilizados en cada tic para no reservar memoria.
    due: Vec<usize>,
    masks: Vec<u64>,
    changed: Vec<usize>,
    buf: String,
}

impl Drop for Engine {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

/// Lo que cuelga de la ventana anfitriona: el icono y la ruta del widget.
struct Host {
    tray: Tray,
    path: PathBuf,
}

thread_local! {
    static ENGINE: RefCell<Option<Engine>> = const { RefCell::new(None) };
    static HOST: RefCell<Option<Host>> = const { RefCell::new(None) };
    /// Hay un menú o un aviso abierto: se ignoran más clics en el icono.
    static BUSY: Cell<bool> = const { Cell::new(false) };
    /// Mensaje que el Explorador difunde al recrear la barra de tareas.
    static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
}

fn main() {
    if !single_instance() {
        return; // ya hay un Harusaka en marcha: no se crea otro reloj
    }
    let arg = std::env::args_os().nth(1).map(PathBuf::from);
    let loaded = find_widget(arg).and_then(|p| read_widget(&p).map(|w| (p, w)));
    let (path, widget) = match loaded {
        Ok(v) => v,
        Err(e) => return fail(&e),
    };
    if let Err(e) = run(path, widget) {
        fail(&format!("Error de Windows: {e}"));
    }
}

/// `true` si esta es la única instancia de la sesión. El mutex queda abierto
/// mientras vive el proceso y Windows lo cierra al salir.
fn single_instance() -> bool {
    unsafe {
        match CreateMutexW(None, false, INSTANCE_MUTEX) {
            Ok(_) => GetLastError() != ERROR_ALREADY_EXISTS,
            // Sin mutex no se puede saber; mejor arrancar que no hacerlo.
            Err(_) => true,
        }
    }
}

fn fail(msg: &str) {
    let text = HSTRING::from(msg);
    unsafe {
        MessageBoxW(None, &text, w!("Harusaka"), MB_ICONERROR | MB_OK);
    }
    std::process::exit(1);
}

/// Con argumento: esa carpeta o ese `widget.json`. Sin él, `examples/clock`
/// relativo a la carpeta actual o a alguna carpeta superior del ejecutable
/// (para que funcione al lanzarlo desde `target/release`). La ruta se hace
/// absoluta para que «Recargar» lea el mismo archivo aunque cambie la
/// carpeta actual.
fn find_widget(arg: Option<PathBuf>) -> std::result::Result<PathBuf, String> {
    let resolve = |p: &Path| {
        let p = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
        if p.is_dir() { p.join("widget.json") } else { p }
    };
    if let Some(p) = arg {
        return Ok(resolve(&p));
    }
    let exe = std::env::current_exe().ok();
    let bases = std::iter::once(PathBuf::from(".")).chain(
        exe.iter()
            .flat_map(|e| e.ancestors().skip(1).take(4).map(Path::to_path_buf)),
    );
    for base in bases {
        let p = resolve(&base.join(DEFAULT_WIDGET));
        if p.is_file() {
            return Ok(p);
        }
    }
    Err(format!("No se encontró {DEFAULT_WIDGET}/widget.json"))
}

fn read_widget(path: &Path) -> std::result::Result<Widget, String> {
    let ctx = |e: String| format!("{}:\n{e}", path.display());
    let meta = std::fs::metadata(path).map_err(|e| ctx(e.to_string()))?;
    if meta.len() > widget::MAX_JSON_BYTES {
        return Err(ctx(format!(
            "widget.json supera el límite de {} KB",
            widget::MAX_JSON_BYTES / 1024
        )));
    }
    let src = std::fs::read_to_string(path).map_err(|e| ctx(e.to_string()))?;
    let w = widget::load(&src).map_err(ctx)?;
    if let Some(dir) = path.parent() {
        widget::check_assets(&dir.join("assets")).map_err(ctx)?;
    }
    Ok(w)
}

fn run(path: PathBuf, widget: Widget) -> Result<()> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let instance = GetModuleHandleW(None)?;
        let procs: [(PCWSTR, WNDPROC); 2] =
            [(WIDGET_CLASS, Some(wndproc)), (HOST_CLASS, Some(host_proc))];
        for (class, proc) in procs {
            let wc = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: proc,
                hInstance: instance.into(),
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                lpszClassName: class,
                ..Default::default()
            };
            if RegisterClassExW(&wc) == 0 {
                return Err(Error::from_thread());
            }
        }

        // De nivel superior pero nunca visible. No es de solo mensajes porque
        // esas no reciben la difusión `TaskbarCreated`.
        let host = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            HOST_CLASS,
            w!("Harusaka"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        TASKBAR_CREATED.set(RegisterWindowMessageW(w!("TaskbarCreated")));
        let tray = Tray::new(host, GetDpiForSystem())?;
        HOST.with(|h| *h.borrow_mut() = Some(Host { tray, path }));

        let engine = Engine::create(widget)?;
        ENGINE.with(|e| *e.borrow_mut() = Some(engine));

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        // Fuera del préstamo: `DestroyWindow` vuelve a entrar en `wndproc`.
        let engine = ENGINE.with(|e| e.borrow_mut().take());
        drop(engine);
        HOST.with(|h| h.borrow_mut().take());
    }
    Ok(())
}

/// Vuelve a leer el widget. Si falla, se conserva el actual y se avisa.
fn reload() {
    let Some(path) = HOST.with(|h| h.borrow().as_ref().map(|h| h.path.clone())) else {
        return;
    };
    let res = read_widget(&path)
        .and_then(|w| Engine::create(w).map_err(|e| format!("Error de Windows: {e}")));
    match res {
        Ok(new) => {
            // El anterior se destruye fuera del préstamo: `DestroyWindow`
            // vuelve a entrar en el procedimiento de ventana.
            let old = ENGINE.with(|e| e.borrow_mut().replace(new));
            drop(old);
        }
        Err(e) => warn(&format!(
            "No se pudo recargar el widget; se mantiene el anterior.\n\n{e}"
        )),
    }
}

/// Aviso no fatal. Se llama sin préstamos activos: el cuadro de diálogo tiene
/// su propio bucle de mensajes y el reloj sigue funcionando debajo.
fn warn(msg: &str) {
    let owner = HOST.with(|h| h.borrow().as_ref().map(|h| h.tray.hwnd()));
    let text = HSTRING::from(msg);
    unsafe {
        MessageBoxW(
            owner,
            &text,
            w!("Harusaka"),
            MB_ICONWARNING | MB_OK | MB_SETFOREGROUND,
        );
    }
}

/// Ejecuta `f` sobre el motor si `hwnd` es su ventana (tras una recarga aún
/// pueden llegar mensajes rezagados de la anterior).
fn with_engine(hwnd: HWND, f: impl FnOnce(&mut Engine) -> Result<()>) {
    ENGINE.with(|e| {
        if let Some(engine) = e.borrow_mut().as_mut().filter(|e| e.hwnd == hwnd) {
            let res = f(engine);
            debug_assert!(res.is_ok(), "{res:?}");
        }
    });
}

impl Engine {
    /// Crea la ventana del widget, la dibuja entera y la muestra al fondo.
    fn create(widget: Widget) -> Result<Self> {
        unsafe {
            let instance = GetModuleHandleW(None)?;
            let scale = GetDpiForSystem() as f32 / 96.0;
            let size = SIZE {
                cx: (widget.w * scale).round() as i32,
                cy: (widget.h * scale).round() as i32,
            };
            // Esquina superior derecha del área de trabajo del monitor principal.
            let mut work = RECT::default();
            SystemParametersInfoW(
                SPI_GETWORKAREA,
                0,
                Some(&mut work as *mut _ as *mut c_void),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )?;
            let m = (MARGIN * scale) as i32;
            let pos = POINT {
                x: work.right - size.cx - m,
                y: work.top + m,
            };

            let title = HSTRING::from(widget.name.as_str());
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                WIDGET_CLASS,
                &title,
                WS_POPUP,
                pos.x,
                pos.y,
                size.cx,
                size.cy,
                None,
                None,
                Some(instance.into()),
                None,
            )?;
            let view = match View::new(hwnd, &widget, size, pos, scale) {
                Ok(v) => v,
                Err(e) => {
                    let _ = DestroyWindow(hwnd);
                    return Err(e);
                }
            };
            let providers = widget
                .sources
                .iter()
                .map(|s| match (s.used, s.provider) {
                    (true, Provider::Time) => Some(TimeProvider::new(s.every_ms)),
                    (false, _) => None,
                })
                .collect();
            let n = widget.sources.len();
            // Desde aquí, si algo falla, `Drop` destruye la ventana.
            let mut engine = Engine {
                hwnd,
                widget,
                providers,
                sched: Scheduler::default(),
                view,
                due: Vec::with_capacity(n),
                masks: vec![0; n],
                changed: Vec::new(),
                buf: String::new(),
            };
            engine.refresh(true, true)?;

            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            SetWindowPos(
                hwnd,
                Some(HWND_BOTTOM),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            )?;
            Ok(engine)
        }
    }

    /// Actualiza las fuentes vencidas (o todas, con `all`), regenera solo los
    /// textos que dependen de campos cambiados y repinta lo mínimo. Con
    /// `full` repinta la ventana entera. Al final rearma el temporizador.
    fn refresh(&mut self, all: bool, full: bool) -> Result<()> {
        let now = unsafe { GetTickCount64() };
        self.due.clear();
        if all {
            self.due.extend(0..self.providers.len());
        } else {
            self.due.extend(self.sched.due(now));
        }
        self.masks.fill(0);
        for &s in &self.due {
            if let Some(p) = &mut self.providers[s] {
                let (mask, delay) = p.update();
                self.masks[s] = mask;
                self.sched.set(s, now, delay);
            }
        }

        self.changed.clear();
        for (i, node) in self.widget.nodes.iter().enumerate() {
            let Node::Text { tpl, style } = node else {
                continue;
            };
            let touched = tpl.iter().any(|seg| match *seg {
                Seg::Var { src, field } => self.masks[src] & (1 << field) != 0,
                Seg::Lit(_) => false,
            });
            if !(full || touched) {
                continue;
            }
            self.buf.clear();
            for seg in tpl {
                match seg {
                    Seg::Lit(s) => self.buf.push_str(s),
                    Seg::Var { src, field } => {
                        if let Some(p) = &self.providers[*src] {
                            self.buf.push_str(p.get(*field));
                        }
                    }
                }
            }
            if self.view.set_text(i, *style, &self.buf)? {
                self.changed.push(i);
            }
        }
        if full || !self.changed.is_empty() {
            self.view.update(&self.widget, &self.changed, full)?;
        }

        unsafe {
            match self.sched.next_delay(now) {
                Some(d) => {
                    SetTimer(Some(self.hwnd), TIMER_ID, d, None);
                }
                None => {
                    let _ = KillTimer(Some(self.hwnd), TIMER_ID);
                }
            }
        }
        Ok(())
    }

    /// La hora o el formato regional cambiaron: recalcular todo.
    fn invalidate(&mut self) -> Result<()> {
        for p in self.providers.iter_mut().flatten() {
            p.invalidate();
        }
        self.refresh(true, false)
    }
}

/// Procedimiento de la ventana del widget. Ya no se cierra con el ratón:
/// para salir está el menú de la bandeja.
extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_TIMER if wp.0 == TIMER_ID => {
                with_engine(hwnd, |e| e.refresh(false, false));
                LRESULT(0)
            }
            WM_TIMECHANGE => {
                with_engine(hwnd, Engine::invalidate);
                LRESULT(0)
            }
            WM_SETTINGCHANGE
                if lp.0 != 0 && PCWSTR(lp.0 as *const u16).as_wide() == w!("intl").as_wide() =>
            {
                with_engine(hwnd, Engine::invalidate);
                LRESULT(0)
            }
            // Mantenerla siempre al fondo, aunque alguien intente subirla.
            WM_WINDOWPOSCHANGING => {
                let wp = &mut *(lp.0 as *mut WINDOWPOS);
                wp.hwndInsertAfter = HWND_BOTTOM;
                wp.flags &= !SWP_NOZORDER;
                LRESULT(0)
            }
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            // Cerrar el reloj desde fuera (p. ej. `taskkill` sin /f) cierra el
            // programa entero, no solo la ventana.
            WM_CLOSE => {
                if let Some(host) = HOST.with(|h| h.borrow().as_ref().map(|h| h.tray.hwnd())) {
                    let _ = PostMessageW(Some(host), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

/// Procedimiento de la ventana anfitriona: eventos del icono de la bandeja.
extern "system" fn host_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            tray::CALLBACK_MSG => {
                // Con NOTIFYICON_VERSION_4: evento en LOWORD(lp), punto en wp.
                let event = (lp.0 & 0xFFFF) as u32;
                let click = event == WM_CONTEXTMENU || event & !NINF_KEY == NIN_SELECT;
                if click && !BUSY.replace(true) {
                    let (x, y) = (wp.0 as i16 as i32, (wp.0 >> 16) as i16 as i32);
                    let cmd = HOST.with(|h| h.borrow().as_ref().map_or(0, |h| h.tray.menu(x, y)));
                    match cmd {
                        tray::CMD_RELOAD => reload(),
                        tray::CMD_EXIT => {
                            let _ = DestroyWindow(hwnd);
                        }
                        _ => {}
                    }
                    BUSY.set(false);
                }
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            m if m != 0 && m == TASKBAR_CREATED.get() => {
                HOST.with(|h| h.borrow().as_ref().map(|h| h.tray.add()));
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Carpeta temporal propia de cada prueba, borrada al terminar.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let p = std::env::temp_dir().join(format!("harusaka-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn example() -> String {
        std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/examples/clock/widget.json"
        ))
        .unwrap()
    }

    #[test]
    fn reads_folder_and_file() {
        let dir = TempDir::new("ok");
        let json = dir.0.join("widget.json");
        std::fs::write(&json, example()).unwrap();
        let p = find_widget(Some(dir.0.clone())).unwrap();
        assert!(p.is_absolute());
        assert_eq!(p, json);
        assert_eq!(read_widget(&p).unwrap().name, "Clock");
    }

    /// Los errores que «Recargar» muestra llevan la ruta y el motivo.
    #[test]
    fn read_errors_explain_why() {
        let dir = TempDir::new("bad");
        let json = dir.0.join("widget.json");

        let missing = read_widget(&json).unwrap_err();
        assert!(
            missing.starts_with(&json.display().to_string()),
            "{missing}"
        );

        std::fs::write(&json, "{ \"format\": 0,").unwrap();
        let syntax = read_widget(&json).unwrap_err();
        assert!(syntax.contains(&json.display().to_string()), "{syntax}");
        assert!(syntax.lines().count() >= 2, "{syntax}");

        let big = " ".repeat(widget::MAX_JSON_BYTES as usize + 1);
        std::fs::write(&json, big).unwrap();
        assert!(read_widget(&json).unwrap_err().contains("límite"));

        // Corregido el archivo, vuelve a cargar.
        std::fs::write(&json, example()).unwrap();
        assert!(read_widget(&json).is_ok());
    }
}
