//! Harusaka — Prototipo 1: el widget se describe en un `widget.json`.
//!
//! Al arrancar se lee el widget (ruta por argumento, o `examples/clock` por
//! defecto), se valida, se construye su árbol y se dibuja. Los proveedores de
//! datos solo se arrancan si algún texto los usa, y el planificador central
//! arma un único temporizador al próximo vencimiento.

#![windows_subsystem = "windows"]

mod sched;
mod time;
mod view;
mod widget;

use std::cell::RefCell;
use std::ffi::c_void;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

use sched::Scheduler;
use time::TimeProvider;
use view::View;
use widget::{Node, Provider, Seg, Widget};

const MARGIN: f32 = 24.0;
const TIMER_ID: usize = 1;
const DEFAULT_WIDGET: &str = "examples/clock";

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

thread_local! {
    static ENGINE: RefCell<Option<Engine>> = const { RefCell::new(None) };
}

fn main() {
    let arg = std::env::args_os().nth(1).map(PathBuf::from);
    let widget = match find_widget(arg).and_then(|p| read_widget(&p)) {
        Ok(w) => w,
        Err(e) => return fail(&e),
    };
    if let Err(e) = run(widget) {
        fail(&format!("Error de Windows: {e}"));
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
/// (para que funcione al lanzarlo desde `target/release`).
fn find_widget(arg: Option<PathBuf>) -> std::result::Result<PathBuf, String> {
    let resolve = |p: &Path| {
        if p.is_dir() {
            p.join("widget.json")
        } else {
            p.to_path_buf()
        }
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

fn run(widget: Widget) -> Result<()> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let instance = GetModuleHandleW(None)?;
        let class = w!("HarusakaWidget");
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: class,
            ..Default::default()
        };
        if RegisterClassExW(&wc) == 0 {
            return Err(Error::from_thread());
        }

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
            class,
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

        let view = View::new(hwnd, &widget, size, pos, scale)?;
        let providers = widget
            .sources
            .iter()
            .map(|s| match (s.used, s.provider) {
                (true, Provider::Time) => Some(TimeProvider::new(s.every_ms)),
                (false, _) => None,
            })
            .collect();
        let n = widget.sources.len();
        let engine = Engine {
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
        ENGINE.with(|e| *e.borrow_mut() = Some(engine));
        with_engine(|e| e.refresh(true, true));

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

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        ENGINE.with(|e| e.borrow_mut().take());
    }
    Ok(())
}

fn with_engine(f: impl FnOnce(&mut Engine) -> Result<()>) {
    ENGINE.with(|e| {
        if let Some(engine) = e.borrow_mut().as_mut() {
            let res = f(engine);
            debug_assert!(res.is_ok(), "{res:?}");
        }
    });
}

impl Engine {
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

extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_TIMER if wp.0 == TIMER_ID => {
                with_engine(|e| e.refresh(false, false));
                LRESULT(0)
            }
            WM_TIMECHANGE => {
                with_engine(Engine::invalidate);
                LRESULT(0)
            }
            WM_SETTINGCHANGE
                if lp.0 != 0 && PCWSTR(lp.0 as *const u16).as_wide() == w!("intl").as_wide() =>
            {
                with_engine(Engine::invalidate);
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
            // Prototipo: clic derecho para salir (todavía no hay bandeja).
            WM_RBUTTONUP => {
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}
