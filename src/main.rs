//! Harusaka — Prototipo 6: instalar widgets empaquetados (`.hwidget`).
//!
//! Un `.hwidget` se instala en un proceso hijo (ver `package`); el residente
//! solo lee carpetas.
//!
//! Al arrancar se comprueba que no haya otra instancia y se cargan todos los
//! widgets de `%APPDATA%\Harusaka\widgets` (o de la carpeta pasada por
//! argumento). Cada uno tiene su ventana, apilada en el borde derecho del
//! monitor principal; uno roto se avisa y no impide cargar los demás.
//!
//! Los proveedores de datos solo se arrancan si algún widget los usa, y se
//! comparten entre widgets. Un único planificador arma un único temporizador,
//! en la ventana anfitriona, al próximo vencimiento.
//!
//! La ventana anfitriona (oculta) posee además el icono de la bandeja. Su
//! menú permite recargar todos los widgets y salir.
//!
//! Detrás de los paneles glass se dibuja el fondo de escritorio desenfocado
//! (ver `backdrop`). Se rehace solo cuando cambian el fondo o los monitores.
//!
//! Los widgets de acción (el buscador) no tienen ventana hasta que se pulsa
//! su atajo, que vigila Windows (`RegisterHotKey`): en reposo no cuestan
//! nada (ver `search`). Leer y abrir aplicaciones lo hace un proceso hijo
//! de corta vida (ver `apps`).

#![windows_subsystem = "windows"]

mod app;
mod apps;
mod autostart;
mod backdrop;
mod catalog;
mod desk;
mod desks;
mod icons;
mod image;
mod jsonpos;
mod lang;
mod library;
mod maker;
mod media;
mod net;
mod note;
mod package;
mod place;
mod sched;
mod search;
mod settings;
mod share;
mod studio;
mod sys;
mod time;
mod tray;
mod update;
mod view;
mod widget;

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::System::SystemServices::GUID_CONSOLE_DISPLAY_STATE;
use windows::Win32::System::Threading::{CreateMutexW, INFINITE};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Shell::{NIN_BALLOONUSERCLICK, NIN_SELECT, NINF_KEY};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
    VIRTUAL_KEY, VK_CONTROL, VK_DELETE, VK_DOWN, VK_END, VK_HOME, VK_LEFT, VK_MENU, VK_RIGHT,
    VK_SHIFT, VK_UP,
};

use app::{App, CopyAction, Pointed, Pointer};
use search::Event;
use tray::Tray;
use view::Gfx;

const HOST_CLASS: PCWSTR = w!("HarusakaHost");
/// Petición de recargar los widgets (la envía el proceso que instala uno).
const RELOAD_MSG: u32 = WM_APP + 2;
/// Tras un aviso de cambio en la carpeta de widgets, se espera este tiempo
/// sin más avisos y se recarga si cambió algún `widget.json` (ver `run`).
const WATCH_TIMER_ID: usize = 7;
const WATCH_DELAY_MS: u32 = 300;
/// Orden del menú de un widget: `wp` es la orden y `lp` la copia. Se atiende
/// fuera del procedimiento del widget, porque puede destruir su ventana.
const COPY_MSG: u32 = WM_APP + 3;
/// La caché de iconos de las aplicaciones es nueva (la envía el proceso hijo
/// `--list-apps`, ver `apps`).
const ICONS_MSG: u32 = WM_APP + 4;
/// Hay datos nuevos de la red en la caché (los envía el proceso hijo
/// `--fetch`, ver `net`).
const NET_MSG: u32 = WM_APP + 5;
/// Hay órdenes de Studio pendientes (ver `STUDIO_QUEUE`).
const STUDIO_MSG: u32 = WM_APP + 6;
/// Puede haber cambiado la escala de la pantalla (lo avisa una ventana con
/// `WM_DPICHANGED`, o llegó `WM_DISPLAYCHANGE`): ver `rescale`. `WM_APP + 7`
/// es `app::GAME_MSG`.
const DPI_MSG: u32 = WM_APP + 8;
/// Terminó el proceso hijo que busca versiones nuevas: `wParam` dice cómo
/// (ver `update`).
const UPDATE_MSG: u32 = WM_APP + 9;
// `WM_APP + 10` es `media::MSG`; `WM_APP + 11`, `note::MSG`, y `WM_APP + 12`,
// `app::ANIM_MSG`.
/// Bits de `wParam` en los mensajes del ratón (`MK_LBUTTON`, `MK_SHIFT`):
/// solo dos números, no merecen otra característica del crate `windows`.
const MK_LBUTTON: usize = 0x1;
const MK_SHIFT: usize = 0x4;
/// El ratón salió de la ventana (lo pide `TrackMouseEvent`). Igual: en el
/// crate está en la característica de los controles comunes.
const WM_MOUSELEAVE: u32 = 0x02A3;
/// Mutex con nombre en la sesión: si ya existe, hay otra instancia.
const INSTANCE_MUTEX: PCWSTR = w!("Local\\Harusaka.Instance");

/// Lo que cuelga de la ventana anfitriona: el icono y la carpeta de widgets.
struct Host {
    tray: Tray,
    dir: PathBuf,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static HOST: RefCell<Option<Host>> = const { RefCell::new(None) };
    /// Hay un menú o un aviso abierto: se ignoran más clics en el icono.
    static BUSY: Cell<bool> = const { Cell::new(false) };
    /// Avisos que llegaron con `BUSY` puesto: se reenvían al quitarlo (ver
    /// `end_busy`), para no perder p. ej. un cambio de escala.
    static DEFERRED: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
    /// Mensaje que el Explorador difunde al recrear la barra de tareas.
    static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
    /// Órdenes de Studio que se ejecutan fuera de `WM_COPYDATA`: pueden
    /// recargar o avisar, y Studio espera la respuesta de ese mensaje.
    static STUDIO_QUEUE: RefCell<Vec<studio::Command>> = const { RefCell::new(Vec::new()) };
    /// Huella de los `widget.json` en la última recarga (ver `library::stamps`).
    static STAMPS: RefCell<library::Stamps> = const { RefCell::new(Vec::new()) };
}

fn main() {
    lang::init();
    // Procesos hijo (buscador e instalación): hacen una cosa y salen (ver
    // `apps` y `package`). Van antes de la detección de instancia única: no
    // la activan ni la miran.
    let mut args = std::env::args_os().skip(1);
    if let Some(flag) = args.next() {
        let raw = args.next();
        // Abrir un `.hwidget` con Harusaka (doble clic o arrastrar) lo instala.
        let is_package = Path::new(&flag)
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("hwidget"));
        if is_package {
            return package::install_ui(Some(PathBuf::from(flag)), false);
        }
        // Un escritorio compartido se ve antes en Studio.
        if share::is_desk(Path::new(&flag)) {
            return share::open_ui(Path::new(&flag));
        }
        if let Some(f) = share::FLAGS.into_iter().find(|f| flag == *f) {
            let opts = args.next().and_then(|a| a.into_string().ok());
            return share::run_here(
                f,
                raw.map(PathBuf::from),
                opts,
                args.next().map(PathBuf::from),
            );
        }
        if flag == package::INSTALL_FLAG {
            let update = args.next().is_some_and(|a| a == package::UPDATE_FLAG);
            return package::install_ui(raw.map(PathBuf::from), update);
        }
        if flag == package::CHECK_FLAG {
            return package::check_here(raw.map(PathBuf::from));
        }
        if let Some(f) = [maker::RENDER_FLAG, maker::SAVE_FLAG, maker::EXPORT_FLAG]
            .into_iter()
            .find(|f| flag == *f)
        {
            let opts = args.next().and_then(|a| a.into_string().ok());
            let file = args.next().map(PathBuf::from);
            return maker::run_here(f, raw.map(PathBuf::from), opts, file);
        }
        if flag == place::PICK_FLAG {
            let rest: Vec<String> = std::iter::once(raw)
                .flatten()
                .chain(args)
                .filter_map(|a| a.into_string().ok())
                .collect();
            return place::pick_here(&rest);
        }
        if flag == update::CHECK_FLAG {
            return update::check_here();
        }
        if flag == net::FETCH_FLAG {
            let source = args.next().and_then(|s| s.into_string().ok());
            let settings = args.next().and_then(|s| s.into_string().ok());
            if let (Some(dir), Some(source)) = (raw, source) {
                net::fetch_here(Path::new(&dir), &source, settings.as_deref());
            }
            return;
        }
        let value = raw.and_then(|v| v.into_string().ok());
        if flag == apps::LIST_FLAG {
            return apps::print_list(&apps::icon_sizes(value.as_deref()));
        }
        if flag == apps::OPEN_APP_FLAG {
            if let Some(id) = value {
                apps::open_app_here(&id);
            }
            return;
        }
        if flag == apps::OPEN_WEB_FLAG {
            if let Some(url) = value {
                apps::open_web_here(&url);
            }
            return;
        }
    }
    if !single_instance() {
        return already_running();
    }
    // Con argumento: otra carpeta de widgets, o la de un solo widget.
    let dir = match std::env::args_os().nth(1) {
        Some(a) => Ok(PathBuf::from(a)),
        None => library::default_dir().and_then(|d| library::ensure_default(&d).map(|_| d)),
    };
    let dir = match dir {
        Ok(d) => std::path::absolute(&d).unwrap_or(d),
        Err(e) => return fail(&e),
    };
    if let Err(e) = run(dir) {
        fail(&crate::tr!("Windows error: {e}", "Error de Windows: {e}"));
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

/// Se abrió una segunda copia: se avisa (antes salía sin decir nada y
/// parecía que no había pasado nada) y se sale. La copia en marcha no se toca.
fn already_running() {
    unsafe {
        MessageBoxW(
            None,
            crate::lang::t(
                w!(
                    "Harusaka is already running.\n\nIts options (reload widgets, exit) are in its icon in the system tray, next to the Windows clock. If you can’t see it, open the hidden icons arrow."
                ),
                w!(
                    "Harusaka ya está en marcha.\n\nSus opciones (recargar widgets, salir) están en su icono de la bandeja del sistema, junto al reloj de Windows. Si no lo ves, abre la flecha de iconos ocultos."
                ),
            ),
            w!("Harusaka"),
            MB_ICONINFORMATION | MB_OK | MB_SETFOREGROUND,
        );
    }
}

fn fail(msg: &str) {
    let text = HSTRING::from(msg);
    unsafe {
        MessageBoxW(None, &text, w!("Harusaka"), MB_ICONERROR | MB_OK);
    }
    std::process::exit(1);
}

/// Menús emergentes (bandeja y clic derecho en un widget) siempre oscuros,
/// también con Windows en modo claro: decisión de diseño, a juego con
/// Studio. Windows no lo documenta, pero es lo que usan el Explorador y
/// muchos programas: `SetPreferredAppMode(ForceDark)` y `FlushMenuThemes`
/// de `uxtheme.dll`, por ordinal (135 y 136), estables en Windows 11. La
/// biblioteca ya está cargada en cualquier proceso con ventanas. Si faltan,
/// no pasa nada: el menú sale claro, como antes.
fn dark_menus() {
    const FORCE_DARK: i32 = 2;
    unsafe {
        let Ok(ux) = LoadLibraryW(w!("uxtheme.dll")) else {
            return;
        };
        let set_mode = GetProcAddress(ux, PCSTR(135 as *const u8));
        let flush = GetProcAddress(ux, PCSTR(136 as *const u8));
        if let (Some(set_mode), Some(flush)) = (set_mode, flush) {
            // Las firmas son las conocidas de esos ordinales:
            // `PreferredAppMode SetPreferredAppMode(PreferredAppMode)` y
            // `void FlushMenuThemes(void)`.
            let set_mode: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(set_mode);
            let flush: unsafe extern "system" fn() = std::mem::transmute(flush);
            set_mode(FORCE_DARK);
            flush();
        }
    }
}

fn run(dir: PathBuf) -> Result<()> {
    dark_menus();
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let instance = GetModuleHandleW(None)?;
        let procs: [(PCWSTR, WNDPROC); 3] = [
            (app::WIDGET_CLASS, Some(wndproc)),
            (search::ACTION_CLASS, Some(action_proc)),
            (HOST_CLASS, Some(host_proc)),
        ];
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

        note::register(instance.into())?;

        // De nivel superior pero nunca visible. No es de solo mensajes porque
        // esas no reciben las difusiones (`TaskbarCreated`, cambios de hora y
        // de formato regional).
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
        let dpi = primary_dpi();
        let tray = Tray::new(host, dpi)?;
        HOST.with(|h| *h.borrow_mut() = Some(Host { tray, dir }));
        let gfx = Gfx::new(dpi as f32 / 96.0)?;
        APP.with(|a| *a.borrow_mut() = Some(App::new(host, gfx)));
        // Antes de cargar, para no perder un cambio de fondo mientras tanto.
        let watch = backdrop::DesktopWatch::new();
        reload();
        // Versiones nuevas: la primera comprobación, unos minutos después.
        SetTimer(Some(host), update::TIMER_ID, update::first_delay(), None);

        // Como `GetMessage`, pero despierta también con el aviso del registro
        // (el proceso sigue dormido mientras no pase nada). Un aviso durante
        // un menú o un cuadro de diálogo queda pendiente en el evento.
        // Lo mismo con la carpeta de widgets: al guardar un `widget.json`, se
        // recarga (ver `WATCH_TIMER_ID`).
        let folder = HOST
            .with(|h| h.borrow().as_ref().map(|h| h.dir.clone()))
            .and_then(|d| library::FolderWatch::new(&d));
        let desktop_at = watch.as_ref().map(|_| 0);
        let folder_at = folder.as_ref().map(|_| desktop_at.map_or(0, |_| 1));
        let events: Vec<HANDLE> = watch
            .iter()
            .map(|w| w.event())
            .chain(folder.iter().map(|f| f.event()))
            .collect();
        let events = (!events.is_empty()).then_some(events.as_slice());
        let mut msg = MSG::default();
        'run: loop {
            let woke =
                MsgWaitForMultipleObjectsEx(events, INFINITE, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            let fired = woke.0.checked_sub(WAIT_OBJECT_0.0).map(|k| k as usize);
            if fired.is_some() && fired == desktop_at {
                if let Some(w) = &watch {
                    w.arm();
                }
                schedule_backdrop(host);
            }
            if fired.is_some() && fired == folder_at {
                if let Some(f) = &folder {
                    f.arm();
                }
                // Un editor guarda en varios pasos: se espera a que acabe.
                SetTimer(Some(host), WATCH_TIMER_ID, WATCH_DELAY_MS, None);
            }
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    break 'run;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        drop(folder);
        drop(watch);
        // Fuera del préstamo: `DestroyWindow` vuelve a entrar en `wndproc`.
        let app = APP.with(|a| a.borrow_mut().take());
        drop(app);
        HOST.with(|h| h.borrow_mut().take());
    }
    Ok(())
}

/// (Vuelve a) cargar todos los widgets de la carpeta. Los que fallan se
/// avisan juntos al final; si ya estaban cargados, conservan su versión
/// anterior.
fn reload() {
    let Some(dir) = HOST.with(|h| h.borrow().as_ref().map(|h| h.dir.clone())) else {
        return;
    };
    // Antes de leer: un cambio a medio leer se verá en el aviso siguiente.
    STAMPS.with(|s| *s.borrow_mut() = library::stamps(&dir));
    let entries = match library::scan(&dir) {
        Ok(e) => e,
        Err(e) => {
            return warn(&crate::tr!(
                "The widgets folder couldn’t be read.\n\n{e}",
                "No se pudo leer la carpeta de widgets.\n\n{e}"
            ));
        }
    };
    // Con la carpeta de un solo widget (desarrollo) no se escribe nada en ella.
    let desk_path = (!dir.join("widget.json").is_file()).then(|| dir.join(desk::FILE));
    let res = APP.with(|a| {
        let mut a = a.try_borrow_mut().ok()?;
        Some(a.as_mut()?.load(entries, desk_path))
    });
    let Some((errors, notices, retired)) = res else {
        return;
    };
    // Las ventanas viejas se destruyen fuera del préstamo.
    drop(retired);
    studio::notify();
    if let Some(msg) = load_message(&errors, &notices) {
        warn(&msg);
    }
}

/// Si algún `widget.json` cambió, apareció o desapareció desde la última
/// recarga. Guardar `escritorio.json` (al mover un widget) no cuenta.
fn folder_changed() -> bool {
    let Some(dir) = HOST.with(|h| h.borrow().as_ref().map(|h| h.dir.clone())) else {
        return false;
    };
    let now = library::stamps(&dir);
    STAMPS.with(|s| *s.borrow() != now)
}

/// Ejecuta las órdenes de Studio pendientes (ver `studio`).
fn studio_commands() {
    use studio::Command;
    let queue = STUDIO_QUEUE.with(|q| std::mem::take(&mut *q.borrow_mut()));
    let mut reload_after = false;
    let mut problems = Vec::new();
    for cmd in queue {
        let action = APP.with(|a| {
            let mut a = a.try_borrow_mut().ok()?;
            let a = a.as_mut()?;
            Some(match cmd {
                Command::State => CopyAction::None,
                Command::Set {
                    copy,
                    widget,
                    setting,
                    value,
                } => {
                    if a.set_setting(copy, &widget, &setting, &value) {
                        CopyAction::Reload
                    } else {
                        CopyAction::None
                    }
                }
                Command::Add { widget, copy } => a.studio_add(&widget, copy),
                Command::Remove { copy, widget } => a.studio_remove(copy, &widget),
                Command::Move { copy, widget, x, y } => {
                    let _ = a.studio_move(copy, &widget, x, y);
                    CopyAction::None
                }
                Command::Lock(on) => {
                    a.set_locked(on);
                    CopyAction::None
                }
                Command::Autostart(on) => {
                    if let Err(e) = autostart::set(on) {
                        problems.push(crate::tr!(
                            "The start with Windows setting couldn’t be changed.\n\n{e}",
                            "No se pudo cambiar el inicio con Windows.\n\n{e}"
                        ));
                    }
                    CopyAction::None
                }
                Command::Hotkey { widget, keys } => {
                    if let Err(e) = a.set_hotkey(&widget, keys.as_deref()) {
                        problems.push(crate::tr!(
                            "The shortcut couldn’t be changed.\n\n{e}",
                            "No se pudo cambiar el atajo.\n\n{e}"
                        ));
                    }
                    CopyAction::None
                }
                Command::Uninstall { widget } => match a.studio_removable(&widget) {
                    Some(r) => CopyAction::Uninstall(r),
                    None => CopyAction::None,
                },
                Command::CheckUpdate => {
                    update::start();
                    CopyAction::None
                }
                Command::Opacity {
                    copy,
                    widget,
                    value,
                    all,
                } => {
                    a.set_opacity(copy, &widget, value, all);
                    CopyAction::None
                }
                Command::Tone {
                    copy,
                    widget,
                    light,
                    all,
                } => {
                    a.set_tone(copy, &widget, light, all);
                    CopyAction::None
                }
                Command::Panel {
                    copy,
                    widget,
                    rgb,
                    fade,
                    all,
                } => {
                    a.set_panel(copy, &widget, rgb, fade, all);
                    CopyAction::None
                }
                Command::Color(rgb) => {
                    a.set_color(rgb);
                    CopyAction::None
                }
                Command::SearchLook(look) => {
                    a.set_search_look(look);
                    CopyAction::None
                }
                Command::Animations(on) => {
                    a.set_still(!on);
                    CopyAction::Reload
                }
                Command::SameOpacity { on, copy, widget } => {
                    a.set_same_opacity(on, copy, &widget);
                    CopyAction::None
                }
                Command::Language(l) => match lang::save(l) {
                    // Los textos de los widgets se leen al cargarlos.
                    Ok(()) => CopyAction::Reload,
                    Err(e) => {
                        problems.push(e);
                        CopyAction::None
                    }
                },
                Command::DeskSave { name } => a.desk_save(&name),
                Command::DeskUse { id } => a.desk_use(&id),
                Command::DeskRename { id, name } => {
                    a.desk_rename(&id, &name);
                    CopyAction::None
                }
                Command::DeskRemove { id } => {
                    a.desk_remove(&id);
                    CopyAction::None
                }
                Command::AutoUpdate(on) => {
                    a.set_auto_update(on);
                    if on {
                        unsafe {
                            SetTimer(
                                Some(a.host()),
                                update::TIMER_ID,
                                update::first_delay(),
                                None,
                            );
                        }
                    }
                    CopyAction::None
                }
            })
        });
        match action {
            Some(CopyAction::Reload) => reload_after = true,
            // Studio ya pidió confirmación.
            Some(CopyAction::Uninstall(r)) => {
                if let Err(e) = std::fs::remove_dir_all(&r.folder) {
                    warn(&crate::tr!(
                        "{} couldn’t be deleted:\n{e}",
                        "No se pudo borrar {}:\n{e}",
                        r.folder.display()
                    ));
                }
                reload_after = true;
            }
            // Esta pregunta la hace Harusaka: Studio no sabe si tiene texto.
            Some(CopyAction::RemoveNote { copy, id }) => reload_after |= remove_note(copy, id),
            _ => {}
        }
    }
    if reload_after {
        reload();
    } else {
        // P. ej. el inicio con Windows, que no recarga: Studio lo vuelve a leer.
        studio::notify();
    }
    if !problems.is_empty() {
        warn(&problems.join("\n\n"));
    }
}

/// Texto del aviso tras cargar: primero los widgets que no se cargaron y
/// después los que se cargaron con algún problema. `None` si no hay nada.
fn load_message(errors: &[String], notices: &[String]) -> Option<String> {
    let mut parts = Vec::new();
    if !errors.is_empty() {
        let head = match errors.len() {
            1 => crate::lang::t(
                "A widget couldn’t be loaded:",
                "Un widget no se pudo cargar:",
            )
            .to_owned(),
            n => crate::tr!(
                "{n} widgets couldn’t be loaded:",
                "{n} widgets no se pudieron cargar:"
            ),
        };
        parts.push(format!("{head}\n\n{}", errors.join("\n\n")));
    }
    if !notices.is_empty() {
        let head = match notices.len() {
            1 => crate::lang::t(
                "A widget was loaded, but with a problem:",
                "Un widget se cargó, pero con un problema:",
            )
            .to_owned(),
            n => crate::tr!(
                "{n} widgets were loaded, but with problems:",
                "{n} widgets se cargaron, pero con problemas:"
            ),
        };
        parts.push(format!("{head}\n\n{}", notices.join("\n\n")));
    }
    (!parts.is_empty()).then(|| parts.join("\n\n\n"))
}

/// Deja `BUSY` como estaba (`prev`) y, si ya no hay nada abierto, reenvía a
/// la anfitriona los avisos que esperaban.
fn end_busy(prev: bool) {
    BUSY.set(prev);
    if prev {
        return;
    }
    let pending = DEFERRED.with(|d| std::mem::take(&mut *d.borrow_mut()));
    let host = HOST.with(|h| h.try_borrow().ok()?.as_ref().map(|h| h.tray.hwnd()));
    if let Some(host) = host {
        for msg in pending {
            unsafe {
                let _ = PostMessageW(Some(host), msg, WPARAM(0), LPARAM(0));
            }
        }
    }
}

/// Con `BUSY` puesto, guarda `msg` para después y devuelve `true`.
fn deferred(msg: u32) -> bool {
    if !BUSY.get() {
        return false;
    }
    DEFERRED.with(|d| {
        let mut d = d.borrow_mut();
        if !d.contains(&msg) {
            d.push(msg);
        }
    });
    true
}

/// Aviso no fatal. Se llama sin préstamos activos: el cuadro de diálogo tiene
/// su propio bucle de mensajes y los widgets siguen funcionando debajo.
fn warn(msg: &str) {
    let owner = HOST.with(|h| h.borrow().as_ref().map(|h| h.tray.hwnd()));
    let text = HSTRING::from(msg);
    let busy = BUSY.replace(true);
    unsafe {
        MessageBoxW(
            owner,
            &text,
            w!("Harusaka"),
            MB_ICONWARNING | MB_OK | MB_SETFOREGROUND,
        );
    }
    end_busy(busy);
}

/// Pregunta sí o no; el botón por defecto es «No».
fn confirm(msg: &str) -> bool {
    let owner = HOST.with(|h| h.borrow().as_ref().map(|h| h.tray.hwnd()));
    let text = HSTRING::from(msg);
    let busy = BUSY.replace(true);
    let res = unsafe {
        MessageBoxW(
            owner,
            &text,
            w!("Harusaka"),
            MB_ICONQUESTION | MB_YESNO | MB_DEFBUTTON2 | MB_SETFOREGROUND,
        )
    };
    end_busy(busy);
    res == IDYES
}

/// Menú de una ventana de widget en `(x, y)`. La orden elegida se envía a
/// la anfitriona (ver `COPY_MSG`).
fn copy_menu(hwnd: HWND, x: i32, y: i32) {
    if BUSY.replace(true) {
        return;
    }
    let info = APP.with(|a| a.try_borrow().ok()?.as_ref()?.copy_menu(hwnd));
    let host = HOST.with(|h| h.borrow().as_ref().map(|h| h.tray.hwnd()));
    if let (Some(info), Some(host)) = (info, host) {
        let cmd = app::show_copy_menu(host, x, y, &info);
        if cmd != 0 {
            unsafe {
                let _ = PostMessageW(
                    Some(host),
                    COPY_MSG,
                    WPARAM(cmd as usize),
                    LPARAM(info.copy as isize),
                );
            }
        }
    }
    end_busy(false);
}

/// Ejecuta una orden del menú de un widget (ver `COPY_MSG`).
fn copy_command(cmd: u32, copy: usize) {
    let action = APP.with(|a| {
        let mut a = a.try_borrow_mut().ok()?;
        Some(a.as_mut()?.copy_command(cmd, copy))
    });
    match action {
        Some(CopyAction::Reload) => reload(),
        Some(CopyAction::Uninstall(r)) => uninstall(&r),
        Some(CopyAction::RemoveNote { copy, id }) => {
            if remove_note(copy, id) {
                reload();
            }
        }
        Some(CopyAction::PickPlace {
            widget,
            copy,
            setting,
            title,
            current,
        }) => place::spawn(&widget, copy, &setting, &title, &current),
        Some(CopyAction::Studio { widget, copy }) => {
            if let Err(e) = studio::focus(&widget, copy) {
                warn(&crate::tr!(
                    "Harusaka Studio couldn’t be opened.\n\n{e}",
                    "No se pudo abrir Harusaka Studio.\n\n{e}"
                ));
            }
        }
        Some(CopyAction::None) | None => {}
    }
}

/// Pide confirmación y quita una copia con su nota. `true` si la quitó (falta
/// recargar).
fn remove_note(copy: usize, id: u32) -> bool {
    if !confirm(crate::lang::t(
        "Remove this note?\n\nWhat’s written in it will be deleted.",
        "¿Quitar esta nota?\n\nSe borrará lo que tiene escrito.",
    )) {
        return false;
    }
    let res = APP.with(|a| {
        let mut a = a.try_borrow_mut().ok()?;
        Some(a.as_mut()?.remove_note(copy, id))
    });
    match res {
        Some(Ok(done)) => done,
        Some(Err(e)) => {
            warn(&crate::tr!(
                "The note couldn’t be deleted.\n\n{e}",
                "No se pudo borrar la nota.\n\n{e}"
            ));
            false
        }
        None => false,
    }
}

/// Abre el editor de una nota (fuera del préstamo de la `App`).
fn open_note(o: note::Open) {
    if let Err(e) = note::open(o) {
        warn(&crate::tr!(
            "The note couldn’t be opened.\n\n{e}",
            "No se pudo abrir la nota.\n\n{e}"
        ));
    }
}

/// Pide confirmación, borra la carpeta del widget y recarga.
fn uninstall(r: &app::Removable) {
    let folder = &r.folder;
    let msg = crate::tr!(
        "Remove the widget “{}”?{}{}\n\nIts folder will be deleted:\n{}",
        "¿Quitar el widget «{}»?{}{}\n\nSe borrará su carpeta:\n{}",
        r.name,
        copies_note(r.copies),
        if r.notes { notes_kept() } else { "" },
        folder.display()
    );
    if confirm(&msg) {
        if let Err(e) = std::fs::remove_dir_all(folder) {
            warn(&crate::tr!(
                "{} couldn’t be deleted:\n{e}",
                "No se pudo borrar {}:\n{e}",
                folder.display()
            ));
        }
        reload();
    }
}

/// Al quitar el widget de notas, los textos se quedan (ver `note::adopt`).
fn notes_kept() -> &'static str {
    lang::t(
        " What you’ve written is kept: it comes back if you install the widget again.",
        " Lo que has escrito se guarda: vuelve si instalas el widget otra vez.",
    )
}

/// Aviso de cuántas copias desaparecen al quitar un widget (nada si es una o
/// ninguna).
fn copies_note(copies: usize) -> String {
    if copies > 1 {
        crate::tr!(
            " Its {copies} copies will be removed from the desktop.",
            " Se quitarán sus {copies} copias del escritorio."
        )
    } else {
        String::new()
    }
}

/// Abre la página de la última versión, en un proceso hijo (el Shell no se
/// carga en el residente).
fn open_releases() {
    apps::open(&apps::Launch::Web(update::RELEASES_URL.into()));
}

/// Terminó el hijo que busca versiones nuevas. Si encontró una que no se
/// había visto, y la búsqueda automática está encendida, se avisa una vez.
fn update_checked(code: usize) {
    update::finished(code);
    if code == update::NEW
        && update::auto()
        && let Some(v) = update::newer()
    {
        HOST.with(|h| {
            if let Some(h) = h.borrow().as_ref() {
                h.tray.notify(
                    &crate::tr!(
                        "Harusaka {} is available",
                        "Harusaka {} ya está disponible",
                        update::text(v)
                    ),
                    crate::lang::t("Click to download it.", "Haz clic para descargarla."),
                );
            }
        });
    }
    studio::notify();
}

/// Menú del icono de la bandeja en `(x, y)`. Se llama con `BUSY` puesto.
fn tray_menu(host: HWND, x: i32, y: i32) {
    let removable = APP.with(|a| {
        a.try_borrow()
            .ok()
            .and_then(|a| a.as_ref().map(App::removable))
            .unwrap_or_default()
    });
    let names: Vec<String> = removable.iter().map(|r| r.name.clone()).collect();
    let newer = update::newer().map(update::text);
    let widget_updates = APP.with(|a| {
        a.try_borrow()
            .ok()
            .and_then(|a| a.as_ref().map(App::widget_updates))
            .unwrap_or_default()
    });
    let cmd = HOST.with(|h| {
        h.borrow().as_ref().map_or(0, |h| {
            h.tray.menu(
                x,
                y,
                &names,
                app::locked(),
                newer.as_deref(),
                widget_updates,
            )
        })
    });
    match cmd {
        tray::CMD_UPDATE => open_releases(),
        tray::CMD_WIDGETS => {
            if let Err(e) = studio::open_page("instalados") {
                warn(&crate::tr!(
                    "Harusaka Studio couldn’t be opened.\n\n{e}",
                    "No se pudo abrir Harusaka Studio.\n\n{e}"
                ));
            }
        }
        tray::CMD_STUDIO => {
            if let Err(e) = studio::spawn() {
                warn(&crate::tr!(
                    "Harusaka Studio couldn’t be opened.\n\n{e}",
                    "No se pudo abrir Harusaka Studio.\n\n{e}"
                ));
            }
        }
        tray::CMD_RELOAD => reload(),
        // En un proceso hijo: el diálogo de archivos y el zip no se cargan en
        // el residente.
        tray::CMD_INSTALL => package::spawn_install(),
        tray::CMD_LOCK => with_app(|a| {
            a.set_locked(!app::locked());
            Ok(())
        }),
        tray::CMD_EXIT => unsafe {
            let _ = DestroyWindow(host);
        },
        c if c >= tray::CMD_REMOVE => {
            if let Some(r) = removable.get((c - tray::CMD_REMOVE) as usize) {
                uninstall(r);
            }
        }
        _ => {}
    }
}

/// Escala del monitor principal, en ppp. No `GetDpiForSystem`: esa es la de
/// cuando se inició sesión, y no cambia hasta cerrarla aunque el usuario
/// cambie la escala en Configuración.
fn primary_dpi() -> u32 {
    use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTOPRIMARY, MonitorFromPoint};
    unsafe {
        let mon = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        let (mut x, mut y) = (0, 0);
        match GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut x, &mut y) {
            Ok(()) if x > 0 => x,
            _ => GetDpiForSystem(),
        }
    }
}

/// Avisa a la ventana anfitriona de que puede haber cambiado la escala (desde
/// el procedimiento de una ventana de widget o del buscador).
fn post_dpi_check() {
    let host = HOST.with(|h| h.try_borrow().ok()?.as_ref().map(|h| h.tray.hwnd()));
    if let Some(host) = host {
        unsafe {
            let _ = PostMessageW(Some(host), DPI_MSG, WPARAM(0), LPARAM(0));
        }
    }
}

/// Si cambió la escala del monitor principal, rehace el icono de la bandeja,
/// las fuentes y los trazos, y recarga los widgets a su tamaño nuevo. Con
/// la misma escala no hace nada (llegan varios avisos por cada cambio).
fn rescale() {
    let dpi = primary_dpi();
    let scale = dpi as f32 / 96.0;
    let same = APP.with(|a| {
        a.try_borrow()
            .ok()
            .and_then(|a| a.as_ref().map(|a| (a.scale() - scale).abs() < 0.001))
    });
    if same != Some(false) {
        return;
    }
    let Ok(gfx) = Gfx::new(scale) else {
        return;
    };
    HOST.with(|h| {
        if let Ok(mut h) = h.try_borrow_mut()
            && let Some(h) = h.as_mut()
        {
            h.tray.set_dpi(dpi);
        }
    });
    APP.with(|a| {
        if let Ok(mut a) = a.try_borrow_mut()
            && let Some(a) = a.as_mut()
        {
            a.set_gfx(gfx);
        }
    });
    reload();
}

/// Pide releer el fondo de escritorio (y rehacer el mapa del panel glass si
/// de verdad cambió) dentro de `app::BACKDROP_DELAY_MS`, fuera del aviso que
/// lo pidió. Un aviso nuevo antes de tiempo solo rearma el mismo temporizador.
fn schedule_backdrop(host: HWND) {
    unsafe {
        SetTimer(
            Some(host),
            app::BACKDROP_TIMER_ID,
            app::BACKDROP_DELAY_MS,
            None,
        );
    }
}

/// Ejecuta `f` sobre la aplicación, si no está ya en uso (un mensaje
/// enviado mientras otro se atiende se ignora en vez de abortar).
fn with_app(f: impl FnOnce(&mut App) -> Result<()>) {
    APP.with(|a| {
        if let Ok(mut a) = a.try_borrow_mut()
            && let Some(app) = a.as_mut()
        {
            let res = f(app);
            debug_assert!(res.is_ok(), "{res:?}");
        }
    });
}

/// El ratón sobre los botones de un widget (ver `App::pointer`). Lo que
/// vuelve a entrar en el procedimiento de ventana se hace fuera del préstamo.
fn pointer(hwnd: HWND, p: Pointer) {
    let out = APP.with(|a| {
        let mut a = a.try_borrow_mut().ok()?;
        Some(a.as_mut()?.pointer(hwnd, p))
    });
    unsafe {
        match out.unwrap_or(Pointed::Nothing) {
            Pointed::Nothing => {}
            Pointed::Note => {
                let open = APP.with(|a| a.try_borrow_mut().ok()?.as_mut()?.open_note(hwnd));
                if let Some(o) = open {
                    open_note(o);
                }
            }
            Pointed::Track => {
                let mut t = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut t);
            }
            Pointed::Capture => {
                SetCapture(hwnd);
            }
            // Como si el arrastre hubiera empezado en el panel.
            Pointed::Drag => {
                let _ = ReleaseCapture();
                let mut at = POINT::default();
                let _ = GetCursorPos(&mut at);
                let lp = (at.x as u16 as u32 | ((at.y as u16 as u32) << 16)) as i32;
                DefWindowProcW(
                    hwnd,
                    WM_NCLBUTTONDOWN,
                    WPARAM(HTCAPTION as usize),
                    LPARAM(lp as isize),
                );
            }
        }
    }
}

/// Hay un botón que se puede pulsar en ese punto de la pantalla.
fn over_button(hwnd: HWND, x: i32, y: i32) -> bool {
    let mut r = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut r) }.is_err() {
        return false;
    }
    APP.with(|a| {
        a.try_borrow().is_ok_and(|a| {
            a.as_ref()
                .is_some_and(|a| a.on_button(hwnd, x - r.left, y - r.top))
        })
    })
}

/// La rueda sobre un widget, en un punto de la pantalla: `delta` es 120 por
/// muesca (menos, en un panel táctil). Se mueve las líneas que diga Windows.
fn wheel(hwnd: HWND, x: i32, y: i32, delta: i16) -> bool {
    let (mut r, mut lines) = (RECT::default(), 3u32);
    unsafe {
        if GetWindowRect(hwnd, &mut r).is_err() {
            return false;
        }
        let _ = SystemParametersInfoW(
            SPI_GETWHEELSCROLLLINES,
            0,
            Some((&raw mut lines).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    // «Una pantalla cada vez» llega como `u32::MAX`.
    let lines = lines.min(10) as f32;
    let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as f32 / 96.0;
    let dy = -f32::from(delta) / 120.0 * lines * WHEEL_LINE * dpi;
    APP.with(|a| {
        a.try_borrow_mut().is_ok_and(|mut a| {
            a.as_mut()
                .is_some_and(|a| a.wheel(hwnd, x - r.left, y - r.top, dy))
        })
    })
}

/// Lo que se mueve un widget por cada línea de la rueda, en DIP.
const WHEEL_LINE: f32 = 20.0;

/// Procedimiento de las ventanas de widget. No se cierran con el ratón: para
/// salir está el menú de la bandeja.
extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let (px, py) = (lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32);
    unsafe {
        match msg {
            // Mantenerlas siempre al fondo, aunque alguien intente subirlas.
            WM_WINDOWPOSCHANGING => {
                let wp = &mut *(lp.0 as *mut WINDOWPOS);
                wp.hwndInsertAfter = HWND_BOTTOM;
                wp.flags &= !SWP_NOZORDER;
                LRESULT(0)
            }
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            // La escala de su monitor cambió: la anfitriona rehace todos los
            // widgets (no se redimensiona esta sola).
            WM_DPICHANGED => {
                post_dpi_check();
                LRESULT(0)
            }
            // Todo el widget es «barra de título»: se mueve arrastrándolo.
            // Bloqueado, es cliente: el clic derecho sigue abriendo el menú
            // (llega como `WM_CONTEXTMENU`).
            // Los botones también: reciben el clic, y si se convierte en
            // arrastre mueven el widget (ver `pointer`).
            WM_NCHITTEST if app::locked() || over_button(hwnd, px, py) => {
                LRESULT(HTCLIENT as isize)
            }
            WM_NCHITTEST => LRESULT(HTCAPTION as isize),
            WM_MOUSEMOVE => {
                pointer(hwnd, Pointer::Move(px, py));
                LRESULT(0)
            }
            WM_LBUTTONDOWN => {
                pointer(hwnd, Pointer::Down(px, py));
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                pointer(hwnd, Pointer::Up(px, py));
                let _ = ReleaseCapture();
                LRESULT(0)
            }
            // Windows la envía a la ventana que está bajo el ratón, sin
            // activarla.
            WM_MOUSEWHEEL if wheel(hwnd, px, py, (wp.0 >> 16) as i16) => LRESULT(0),
            WM_MOUSELEAVE => {
                pointer(hwnd, Pointer::Leave);
                LRESULT(0)
            }
            WM_CAPTURECHANGED => {
                pointer(hwnd, Pointer::Cancel);
                LRESULT(0)
            }
            // Mientras se arrastra, se pega a bordes y widgets cercanos; con
            // Alt pulsado, no.
            WM_MOVING => {
                if GetKeyState(i32::from(VK_MENU.0)) >= 0 {
                    let r = &mut *(lp.0 as *mut RECT);
                    APP.with(|a| {
                        if let Ok(a) = a.try_borrow()
                            && let Some(app) = a.as_ref()
                        {
                            app.snap(hwnd, r);
                        }
                    });
                }
                LRESULT(1)
            }
            // Sin maximizar con doble clic.
            WM_NCLBUTTONDBLCLK => LRESULT(0),
            WM_EXITSIZEMOVE => {
                with_app(|a| a.moved(hwnd));
                LRESULT(0)
            }
            // Con el clic derecho, el menú de copias (en vez del de sistema).
            WM_NCRBUTTONUP | WM_CONTEXTMENU => {
                let (mut x, mut y) = (lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32);
                if msg == WM_CONTEXTMENU && x == -1 && y == -1 {
                    // Desde el teclado: en la esquina del widget.
                    let mut r = RECT::default();
                    let _ = GetWindowRect(hwnd, &mut r);
                    (x, y) = (r.left, r.top);
                }
                copy_menu(hwnd, x, y);
                LRESULT(0)
            }
            WM_NCRBUTTONDOWN => LRESULT(0),
            // Cerrar un widget desde fuera (p. ej. `taskkill` sin /f) cierra
            // el programa entero, no solo esa ventana.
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

/// Procedimiento de la ventana de un widget de acción (el buscador), que
/// aparece encima y recibe el teclado. Se cierra al perder el foco.
/// Teclas que el buscador usa de `WM_KEYDOWN` (las que escriben llegan con
/// `WM_CHAR`).
fn key(vk: u16) -> Option<search::Key> {
    use search::Key;
    Some(match VIRTUAL_KEY(vk) {
        VK_UP => Key::Up,
        VK_DOWN => Key::Down,
        VK_LEFT => Key::Left,
        VK_RIGHT => Key::Right,
        VK_HOME => Key::Home,
        VK_END => Key::End,
        VK_DELETE => Key::Delete,
        _ => return None,
    })
}

extern "system" fn action_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let (x, y) = (lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32);
    let ev = match msg {
        WM_CHAR => Some(Event::Char(wp.0 as u16)),
        WM_KEYDOWN => key(wp.0 as u16).map(|k| {
            let down = |vk: VIRTUAL_KEY| unsafe { GetKeyState(i32::from(vk.0)) } < 0;
            let mods = search::Mods {
                ctrl: down(VK_CONTROL),
                shift: down(VK_SHIFT),
            };
            Event::Key(k, mods)
        }),
        // Se captura el ratón para seguir el arrastre aunque salga de la
        // ventana mientras se selecciona texto.
        WM_LBUTTONDOWN => {
            unsafe { SetCapture(hwnd) };
            Some(Event::Click(x, y, wp.0 & MK_SHIFT != 0))
        }
        WM_MOUSEMOVE if wp.0 & MK_LBUTTON != 0 => Some(Event::Drag(x)),
        WM_LBUTTONUP => {
            let _ = unsafe { ReleaseCapture() };
            None
        }
        WM_ACTIVATE if wp.0 & 0xFFFF == WA_INACTIVE as usize => Some(Event::Deactivate),
        // Cambió la escala con el buscador abierto: se cierra (la recarga
        // lo cierra) y se abre ya con la escala nueva.
        WM_DPICHANGED => {
            post_dpi_check();
            None
        }
        WM_CLOSE => Some(Event::Deactivate),
        _ => None,
    };
    let Some(ev) = ev else {
        return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
    };
    let res = APP.with(|a| {
        let mut a = a.try_borrow_mut().ok()?;
        Some(a.as_mut()?.search_event(hwnd, ev))
    });
    // Fuera del préstamo: cerrar destruye la ventana y abrir puede tardar.
    if let Some((closed, open)) = res {
        drop(closed);
        if let Some(target) = open {
            apps::open(&target);
        }
    }
    LRESULT(0)
}

/// Procedimiento de la ventana anfitriona: temporizador central, cambios de
/// hora o de formato regional y eventos del icono de la bandeja.
extern "system" fn host_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            // Atajo de un widget de acción: abre su ventana o cierra la abierta.
            WM_HOTKEY => {
                let id = wp.0;
                let was_open = note::is_open();
                let res = APP.with(|a| {
                    let mut a = a.try_borrow_mut().ok()?;
                    a.as_mut()?.hotkey(id).ok()
                });
                // Fuera del préstamo.
                if let Some((closed, open)) = res {
                    drop(closed);
                    match open {
                        // El mismo atajo cierra la nota abierta.
                        Some(_) if was_open => {
                            note::close();
                        }
                        Some(o) => open_note(o),
                        None => {}
                    }
                }
                LRESULT(0)
            }
            // Cambió la ventana activa: entra o sale del modo juego.
            app::GAME_MSG => {
                with_app(|a| {
                    a.check_game(true);
                    Ok(())
                });
                LRESULT(0)
            }
            WM_TIMER if wp.0 == app::GAME_TIMER_ID => {
                with_app(|a| {
                    a.check_game(false);
                    Ok(())
                });
                LRESULT(0)
            }
            // Puede haber quedado a la vista una imagen animada.
            app::ANIM_MSG => {
                with_app(|a| {
                    a.wake_anims();
                    Ok(())
                });
                LRESULT(0)
            }
            WM_TIMER if wp.0 == app::ANIM_TIMER_ID => {
                with_app(App::animate);
                LRESULT(0)
            }
            // La pantalla se apagó o se encendió (solo con imágenes animadas).
            WM_POWERBROADCAST if wp.0 == PBT_POWERSETTINGCHANGE as usize && lp.0 != 0 => {
                let s = &*(lp.0 as *const windows::Win32::System::Power::POWERBROADCAST_SETTING);
                if s.PowerSetting == GUID_CONSOLE_DISPLAY_STATE {
                    let on = s.Data[0] != 0;
                    with_app(|a| {
                        a.screen(on);
                        Ok(())
                    });
                }
                LRESULT(1)
            }
            WM_TIMER if wp.0 == app::TIMER_ID => {
                with_app(|a| a.refresh(false, false));
                LRESULT(0)
            }
            WM_TIMECHANGE => {
                with_app(App::invalidate);
                LRESULT(0)
            }
            WM_SETTINGCHANGE
                if lp.0 != 0 && PCWSTR(lp.0 as *const u16).as_wide() == w!("intl").as_wide() =>
            {
                with_app(App::invalidate);
                LRESULT(0)
            }
            // Cambió el modo claro u oscuro de Windows: el icono de la
            // bandeja tiene colores para cada uno.
            WM_SETTINGCHANGE
                if lp.0 != 0
                    && PCWSTR(lp.0 as *const u16).as_wide()
                        == w!("ImmersiveColorSet").as_wide() =>
            {
                HOST.with(|h| {
                    if let Ok(mut h) = h.try_borrow_mut()
                        && let Some(h) = h.as_mut()
                    {
                        h.tray.theme_changed();
                    }
                });
                LRESULT(0)
            }
            // Cambió el fondo (con la API antigua; Configuración avisa por
            // el registro, ver el bucle de `run`) o los monitores.
            WM_SETTINGCHANGE if wp.0 == SPI_SETDESKWALLPAPER.0 as usize => {
                schedule_backdrop(hwnd);
                LRESULT(0)
            }
            WM_DISPLAYCHANGE => {
                schedule_backdrop(hwnd);
                let _ = PostMessageW(Some(hwnd), DPI_MSG, WPARAM(0), LPARAM(0));
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            // Cambió la escala: se atiende fuera de este mensaje, porque
            // recargar destruye las ventanas que lo reciben.
            WM_DPICHANGED => {
                let _ = PostMessageW(Some(hwnd), DPI_MSG, WPARAM(0), LPARAM(0));
                LRESULT(0)
            }
            DPI_MSG => {
                if !deferred(DPI_MSG) {
                    rescale();
                }
                LRESULT(0)
            }
            WM_TIMER if wp.0 == app::FOLLOW_UP_TIMER_ID => {
                let _ = KillTimer(Some(hwnd), app::FOLLOW_UP_TIMER_ID);
                with_app(App::follow_up);
                LRESULT(0)
            }
            WM_TIMER if wp.0 == app::LIVE_TIMER_ID => {
                with_app(App::backdrop_changed);
                LRESULT(0)
            }
            WM_TIMER if wp.0 == app::BACKDROP_TIMER_ID => {
                let _ = KillTimer(Some(hwnd), app::BACKDROP_TIMER_ID);
                with_app(App::backdrop_changed);
                LRESULT(0)
            }
            COPY_MSG => {
                if !BUSY.get() {
                    copy_command(wp.0 as u32, lp.0 as usize);
                }
                LRESULT(0)
            }
            ICONS_MSG => {
                with_app(App::icons_ready);
                LRESULT(0)
            }
            // Un lugar elegido en el proceso hijo `--pick-place`.
            WM_COPYDATA => {
                let cds = &*(lp.0 as *const windows::Win32::System::DataExchange::COPYDATASTRUCT);
                if cds.dwData == place::COPY_PLACE
                    && (cds.cbData as usize) <= place::MAX_MESSAGE
                    && !cds.lpData.is_null()
                {
                    let data =
                        std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize);
                    let changed = place::parse_message(data).and_then(|p| {
                        APP.with(|a| Some(a.try_borrow_mut().ok()?.as_mut()?.set_place(&p)))
                    });
                    // La recarga, fuera de este mensaje: el hijo espera la respuesta.
                    if changed == Some(true) {
                        let _ = PostMessageW(Some(hwnd), RELOAD_MSG, WPARAM(0), LPARAM(0));
                    }
                } else if cds.dwData == studio::COPY_COMMAND
                    && (cds.cbData as usize) <= studio::MAX_COMMAND
                    && !cds.lpData.is_null()
                {
                    let data =
                        std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize);
                    match studio::parse_command(data) {
                        // El estado se responde ya; Studio lo espera.
                        Some(studio::Command::State) => {
                            let state =
                                APP.with(|a| Some(a.try_borrow().ok()?.as_ref()?.studio_state()));
                            if let Some(state) = state {
                                studio::send_state(HWND(wp.0 as _), &state);
                            }
                        }
                        Some(cmd) => {
                            STUDIO_QUEUE.with(|q| q.borrow_mut().push(cmd));
                            let _ = PostMessageW(Some(hwnd), STUDIO_MSG, WPARAM(0), LPARAM(0));
                        }
                        None => {}
                    }
                }
                LRESULT(1)
            }
            STUDIO_MSG => {
                if !deferred(STUDIO_MSG) {
                    studio_commands();
                }
                LRESULT(0)
            }
            NET_MSG => {
                with_app(App::net_ready);
                LRESULT(0)
            }
            note::MSG => {
                with_app(|a| a.note_changed(wp.0 as u32));
                LRESULT(0)
            }
            media::MSG => {
                // Antes de releer: un aviso que llegue durante la lectura
                // deja otro mensaje.
                media::PENDING.store(false, std::sync::atomic::Ordering::Release);
                with_app(App::media_ready);
                LRESULT(0)
            }
            // Toca buscar versiones nuevas (una vez al día).
            WM_TIMER if wp.0 == update::TIMER_ID => {
                SetTimer(Some(hwnd), update::TIMER_ID, update::EVERY_MS, None);
                if update::auto() {
                    update::start();
                }
                LRESULT(0)
            }
            UPDATE_MSG => {
                update_checked(wp.0);
                LRESULT(0)
            }
            // Algo cambió en la carpeta de widgets y ya pasó `WATCH_DELAY_MS`.
            WM_TIMER if wp.0 == WATCH_TIMER_ID => {
                let _ = KillTimer(Some(hwnd), WATCH_TIMER_ID);
                if BUSY.get() {
                    // Con un menú o un aviso abierto, se mira al cerrarlo.
                    SetTimer(Some(hwnd), WATCH_TIMER_ID, 1000, None);
                } else if folder_changed() {
                    reload();
                }
                LRESULT(0)
            }
            // Un widget recién instalado (ver `package`).
            RELOAD_MSG => {
                if !deferred(RELOAD_MSG) {
                    reload();
                }
                LRESULT(0)
            }
            tray::CALLBACK_MSG => {
                // Con NOTIFYICON_VERSION_4: evento en LOWORD(lp), punto en wp.
                let event = (lp.0 & 0xFFFF) as u32;
                // Clic en el aviso de una versión nueva (el único que hay).
                if event == NIN_BALLOONUSERCLICK {
                    open_releases();
                    return LRESULT(0);
                }
                let click = event == WM_CONTEXTMENU || event & !NINF_KEY == NIN_SELECT;
                if click && !BUSY.replace(true) {
                    let (x, y) = (wp.0 as i16 as i32, (wp.0 >> 16) as i16 as i32);
                    tray_menu(hwnd, x, y);
                    end_busy(false);
                }
                LRESULT(0)
            }
            // Se cierra la sesión, o el instalador (con el gestor de reinicio
            // de Windows) pide cerrar Harusaka para actualizarlo: se sale
            // como con «Salir».
            WM_ENDSESSION if wp.0 != 0 => {
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {
                // Guarda la nota que se esté escribiendo.
                note::close();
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
    use super::{copies_note, load_message};

    #[test]
    fn copies_notes() {
        assert_eq!(copies_note(0), "");
        assert_eq!(copies_note(1), "");
        assert_eq!(copies_note(3), " Se quitarán sus 3 copias del escritorio.");
    }

    #[test]
    fn load_messages() {
        assert_eq!(load_message(&[], &[]), None);
        let e = ["a:\nJSON no válido".to_owned()];
        let n = [
            "b:\natajo ocupado".to_owned(),
            "c:\natajo ocupado".to_owned(),
        ];
        assert_eq!(
            load_message(&e, &[]).unwrap(),
            "Un widget no se pudo cargar:\n\na:\nJSON no válido"
        );
        let both = load_message(&e, &n).unwrap();
        assert!(both.starts_with("Un widget no se pudo cargar:"));
        assert!(both.contains("2 widgets se cargaron, pero con problemas:\n\nb:"));
    }
}
