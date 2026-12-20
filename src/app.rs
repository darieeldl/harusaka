//! Los widgets en marcha y las fuentes de datos que comparten.
//!
//! Cada fuente usada se convierte en un «hueco» compartido: todos los widgets
//! que piden `time` con el mismo intervalo leen el mismo proveedor, y todos
//! los que piden `system` leen una única instancia (al intervalo más corto que
//! pidan). Un solo planificador lleva los vencimientos de los huecos y arma un
//! único temporizador en la ventana anfitriona.

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL, MONITORINFO,
    MonitorFromPoint, MonitorFromRect,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

use crate::apps::Launch;
use crate::backdrop::{self, Backdrop};
use crate::desk::{self, Placement};
use crate::library::{self, Entry};
use crate::net::{self, HttpProvider};
use crate::place;
use crate::sched::Scheduler;
use crate::search::{Event, Outcome, Search};
use crate::settings::{self, Val};
use crate::sys::SystemProvider;
use crate::time::TimeProvider;
use crate::view::{Gfx, View};
use crate::widget::{HttpSpec, Node, Num, Provider, Seg, Style, Widget};

pub const TIMER_ID: usize = 1;
/// Temporizador de un solo disparo para releer el fondo de escritorio tras
/// un aviso de cambio (registro, `WM_SETTINGCHANGE` o `WM_DISPLAYCHANGE`).
/// No se puede releer dentro de `WM_SETTINGCHANGE`: llega como mensaje
/// enviado desde otro proceso, y COM rechaza ahí la llamada al Explorador
/// (`RPC_E_CANTCALLOUT_ININPUTSYNCCALL`). El retardo agrupa además los
/// avisos seguidos (Windows escribe varios valores) y deja a Windows
/// terminar de escribir.
pub const BACKDROP_TIMER_ID: usize = 2;
pub const BACKDROP_DELAY_MS: u32 = 500;
/// Reintento de captura con un fondo animado.
pub const LIVE_TIMER_ID: usize = 3;
/// Capturas de seguimiento tras mostrarse el escritorio, y su intervalo.
pub const FOLLOW_UP_TIMER_ID: usize = 4;
const FOLLOW_UPS: u8 = 2;
const FOLLOW_UP_MS: u32 = 2500;
/// Minutos que se sigue mirando si aparece un fondo animado tras cargar.
const LIVE_CHECKS_AFTER_LOAD: u8 = 5;
pub const WIDGET_CLASS: PCWSTR = w!("HarusakaWidget");
/// Distancia al borde del área de trabajo y separación entre widgets (DIP).
const MARGIN: f32 = 24.0;
const GAP: f32 = 16.0;
/// Distancia a la que un widget que se arrastra se pega a un borde (DIP).
const SNAP_REACH: f32 = 10.0;

/// Los widgets no se mueven al arrastrarlos (ver `desk`). Lo lee el
/// procedimiento de ventana en cada `WM_NCHITTEST`, sin pedir prestada la
/// `App`.
static LOCKED: AtomicBool = AtomicBool::new(false);

pub fn locked() -> bool {
    LOCKED.load(Ordering::Relaxed)
}

enum Running {
    Time(TimeProvider),
    System(SystemProvider),
    Http(Box<HttpProvider>),
}

impl Running {
    fn get(&self, field: usize) -> &str {
        match self {
            Self::Time(p) => p.get(field),
            Self::System(p) => p.get(field),
            Self::Http(p) => p.get(field),
        }
    }
    fn num(&self, field: usize) -> f32 {
        match self {
            Self::Time(_) => f32::NAN, // `time` no tiene campos porcentuales
            Self::System(p) => p.num(field),
            Self::Http(p) => p.num(field),
        }
    }
    fn update(&mut self) -> (u64, u32) {
        match self {
            Self::Time(p) => p.update(),
            Self::System(p) => p.update(),
            Self::Http(p) => p.update(),
        }
    }
    fn invalidate(&mut self) {
        match self {
            Self::Time(p) => p.invalidate(),
            Self::System(p) => p.invalidate(),
            Self::Http(p) => p.invalidate(),
        }
    }
}

/// Ventana de un widget; se destruye al soltarla.
struct Window {
    hwnd: HWND,
    view: View,
}

impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

struct Instance {
    /// Ruta de su `widget.json`: identifica al widget entre recargas.
    path: PathBuf,
    /// Compartido entre las copias del mismo widget.
    widget: Rc<Widget>,
    /// Su copia en `App::desk`.
    copy: usize,
    /// Hueco compartido de cada fuente del widget (`None` si no la usa).
    slot_of: Vec<Option<usize>>,
    /// Sus ajustes (ver `settings`), ya validados.
    vals: Vec<Val>,
    win: Window,
}

/// Qué proveedor alimenta un hueco y a qué intervalo.
#[derive(Clone, Copy, Debug, PartialEq)]
struct SlotKey {
    provider: Provider,
    every_ms: u32,
    /// Con `http-json`, la clave de la fuente (`net::key`); si no, 0.
    http: u64,
}

/// Widget de acción (buscador): sin ventana hasta que se pulsa su atajo.
struct ActionItem {
    path: PathBuf,
    widget: Rc<Widget>,
    /// Se registró su atajo (id = posición en `actions` + 1).
    hotkey: bool,
}

pub struct App {
    host: HWND,
    gfx: Gfx,
    /// Fondo de escritorio desenfocado que comparten los paneles glass.
    backdrop: Option<Backdrop>,
    items: Vec<Instance>,
    actions: Vec<ActionItem>,
    /// Copias de los widgets de escritorio y su archivo (ver `desk`).
    desk: Vec<Placement>,
    desk_path: Option<PathBuf>,
    /// El widget de acción abierto, si hay uno.
    search: Option<Search>,
    /// Comprobaciones de fondo animado que quedan tras cargar: al iniciar
    /// sesión, Wallpaper Engine y similares pueden arrancar después.
    live_checks: u8,
    /// Aviso de cambio de ventana activa, solo con un fondo animado (ver
    /// `arm_live`).
    foreground_hook: Option<HWINEVENTHOOK>,
    /// Capturas de seguimiento que quedan tras mostrarse el escritorio, y si
    /// la siguiente llamada es una de ellas.
    follow_ups: u8,
    follow_up: bool,
    slots: Vec<Running>,
    sched: Scheduler,
    // Búferes reutilizados en cada tic para no reservar memoria.
    due: Vec<usize>,
    masks: Vec<u64>,
    changed: Vec<usize>,
    buf: String,
}

/// Ventanas que hay que destruir fuera del préstamo de la `App`
/// (`DestroyWindow` vuelve a entrar en el procedimiento de ventana).
pub struct Retired(
    #[allow(dead_code)] Vec<Window>,
    #[allow(dead_code)] Option<Search>,
);

impl App {
    pub fn new(host: HWND, gfx: Gfx) -> Self {
        Self {
            host,
            gfx,
            backdrop: None,
            items: Vec::new(),
            actions: Vec::new(),
            desk: Vec::new(),
            desk_path: None,
            search: None,
            live_checks: 0,
            foreground_hook: None,
            follow_ups: 0,
            follow_up: false,
            slots: Vec::new(),
            sched: Scheduler::default(),
            due: Vec::new(),
            masks: Vec::new(),
            changed: Vec::new(),
            buf: String::new(),
        }
    }

    /// Sustituye los widgets por los de `entries` y coloca sus copias (ver
    /// `desk`). Un widget que no se pudo leer pero ya estaba cargado conserva
    /// su versión anterior. `desk_path` es el archivo de copias; sin él (un
    /// solo widget, para desarrollo) las copias solo duran hasta salir.
    /// Devuelve los errores de carga, los avisos de widgets que sí se
    /// cargaron (p. ej. sin atajo) y las ventanas viejas, que el llamante
    /// suelta sin préstamos.
    pub fn load(
        &mut self,
        entries: Vec<Entry>,
        desk_path: Option<PathBuf>,
    ) -> (Vec<String>, Vec<String>, Retired) {
        let mut retired = Vec::with_capacity(self.items.len());
        let mut old: Vec<(PathBuf, Rc<Widget>)> = Vec::new();
        for i in std::mem::take(&mut self.items) {
            retired.push(i.win);
            if !old.iter().any(|(p, _)| *p == i.path) {
                old.push((i.path, i.widget));
            }
        }
        for (k, a) in std::mem::take(&mut self.actions).into_iter().enumerate() {
            if a.hotkey {
                unsafe {
                    let _ = UnregisterHotKey(Some(self.host), k as i32 + 1);
                }
            }
            old.push((a.path, a.widget));
        }
        let mut errors = Vec::new();
        // Widgets que sí se cargaron, pero con algo que avisar (atajo ocupado).
        let mut notices = Vec::new();
        let mut widgets = Vec::with_capacity(entries.len());
        // Carpetas de los widgets de escritorio, en orden; también las de los
        // que no se pudieron leer, para no perder sus copias.
        let mut folders = Vec::with_capacity(entries.len());
        for (path, res) in entries {
            let prev = old
                .iter()
                .position(|(p, _)| *p == path)
                .map(|k| old.swap_remove(k).1);
            let w = match (res, prev) {
                (Ok(w), _) => Rc::new(w),
                (Err(e), Some(w)) => {
                    errors.push(format!("{e}\n(se mantiene la versión anterior)"));
                    w
                }
                (Err(e), None) => {
                    errors.push(e);
                    folders.push(folder(&path));
                    continue;
                }
            };
            if w.action.is_none() {
                folders.push(folder(&path));
            }
            widgets.push((path, w));
        }
        let (actions, widgets): (Vec<_>, Vec<_>) =
            widgets.into_iter().partition(|(_, w)| w.action.is_some());
        for (path, widget) in actions {
            let id = self.actions.len() as i32 + 1;
            let hotkey = match register_hotkey(self.host, id, &widget) {
                Ok(()) => true,
                Err(e) => {
                    notices.push(format!("{}:\n{e}", path.display()));
                    false
                }
            };
            self.actions.push(ActionItem {
                path,
                widget,
                hotkey,
            });
        }

        let saved = match &desk_path {
            Some(p) => desk::read(p).unwrap_or_else(|e| {
                errors.push(format!("{e}\n(los widgets se colocan como al principio)"));
                None
            }),
            None => Some(desk::Saved {
                locked: locked(),
                copies: std::mem::take(&mut self.desk),
            }),
        };
        let names: Vec<&str> = folders.iter().map(String::as_str).collect();
        self.desk = desk::plan(saved.as_ref().map(|s| &s.copies[..]), &names);
        LOCKED.store(saved.as_ref().is_some_and(|s| s.locked), Ordering::Relaxed);
        self.desk_path = desk_path;
        if saved.as_ref().map(|s| &s.copies[..]) != Some(&self.desk[..]) {
            self.save_desk();
        }

        let scale = self.gfx.scale();
        // Con un fondo animado aún no se puede capturar (no hay ventanas): se
        // intenta en cuanto se vean, con el temporizador del fondo.
        let live = backdrop::update(&mut self.backdrop, scale, None, false).live;
        // (copia, widget, tamaño, posición guardada que se ve en pantalla)
        let placed: Vec<_> = self
            .desk
            .iter()
            .enumerate()
            .filter_map(|(k, c)| {
                let (path, w) = widgets.iter().find(|(p, _)| folder(p) == c.widget)?;
                let size = SIZE {
                    cx: (w.w * scale).round() as i32,
                    cy: (w.h * scale).round() as i32,
                };
                let pos = c
                    .pos
                    .map(|(x, y)| POINT { x, y })
                    .filter(|&p| on_screen(p, size));
                Some((k, path, w, size, pos))
            })
            .collect();
        // Las copias nunca movidas (o que quedaron fuera de los monitores) se
        // apilan a la derecha, como antes.
        let free: Vec<SIZE> = placed
            .iter()
            .filter(|p| p.4.is_none())
            .map(|p| p.3)
            .collect();
        let mut stacked = self.stack(&free).into_iter();
        for (copy, path, widget, size, pos) in placed {
            let pos = pos.or_else(|| stacked.next()).unwrap_or_default();
            match self.create_window(widget, size, pos) {
                Ok(win) => self.items.push(Instance {
                    path: path.clone(),
                    widget: widget.clone(),
                    copy,
                    slot_of: Vec::new(),
                    vals: settings::values(&widget.settings, &self.desk[copy].settings),
                    win,
                }),
                Err(e) => errors.push(format!("{}:\nError de Windows: {e}", path.display())),
            }
        }

        self.start_sources();
        if let Err(e) = self.refresh(true, true) {
            errors.push(format!("Error de Windows al dibujar: {e}"));
        }
        for item in &self.items {
            unsafe {
                let _ = ShowWindow(item.win.hwnd, SW_SHOWNOACTIVATE);
                let _ = SetWindowPos(
                    item.win.hwnd,
                    Some(HWND_BOTTOM),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
        if live {
            unsafe {
                SetTimer(Some(self.host), BACKDROP_TIMER_ID, BACKDROP_DELAY_MS, None);
            }
        }
        self.live_checks = LIVE_CHECKS_AFTER_LOAD;
        self.arm_live(live);
        (errors, notices, Retired(retired, self.search.take()))
    }

    /// Crea la ventana (aún oculta) y su vista.
    fn create_window(&self, widget: &Widget, size: SIZE, pos: POINT) -> Result<Window> {
        unsafe {
            let instance = GetModuleHandleW(None)?;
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
            match View::new(&self.gfx, hwnd, widget, size, pos, self.backdrop.as_ref()) {
                Ok(view) => Ok(Window { hwnd, view }),
                Err(e) => {
                    let _ = DestroyWindow(hwnd);
                    Err(e)
                }
            }
        }
    }

    /// Asigna a cada fuente usada su hueco compartido y arranca un proveedor
    /// por hueco. Los proveedores no usados por nadie no se crean.
    fn start_sources(&mut self) {
        let mut keys: Vec<SlotKey> = Vec::new();
        // Con `http-json`, la URL de cada copia (con sus ajustes): copias con
        // la misma URL comparten hueco; una que no se pueda formar, no arranca.
        let mut http_of: Vec<Vec<Option<HttpSpec>>> = Vec::with_capacity(self.items.len());
        for item in &mut self.items {
            let specs: Vec<Option<HttpSpec>> = (0..item.widget.sources.len())
                .map(|i| item.widget.http_for(i, &item.vals))
                .collect();
            item.slot_of = item
                .widget
                .sources
                .iter()
                .zip(&specs)
                .map(|(s, spec)| {
                    let http = match (s.provider, spec) {
                        (Provider::HttpJson, None) => return None,
                        (_, spec) => spec.as_ref().map_or(0, net::key),
                    };
                    s.used
                        .then(|| slot_for(&mut keys, s.provider, s.every_ms, http))
                })
                .collect();
            http_of.push(specs);
        }
        let items = &self.items;
        self.slots = keys
            .iter()
            .enumerate()
            .map(|(slot, k)| match k.provider {
                Provider::Time => Running::Time(TimeProvider::new(k.every_ms)),
                Provider::System => Running::System(SystemProvider::new(k.every_ms)),
                Provider::HttpJson => {
                    // La primera copia de este hueco pone la URL, la carpeta y
                    // los ajustes; las demás piden lo mismo.
                    let (n, i) = items
                        .iter()
                        .enumerate()
                        .find_map(|(n, it)| {
                            Some((n, it.slot_of.iter().position(|s| *s == Some(slot))?))
                        })
                        .expect("hueco sin fuente");
                    let item = &items[n];
                    let dir = item.path.parent().unwrap_or(Path::new("")).to_path_buf();
                    let spec = http_of[n][i].clone().expect("http-json sin url");
                    let saved = settings::to_map(&item.widget.settings, &item.vals);
                    Running::Http(Box::new(HttpProvider::new(
                        spec,
                        dir,
                        item.widget.sources[i].name.clone(),
                        serde_json::Value::Object(saved).to_string(),
                        k.every_ms,
                    )))
                }
                // `load` deja `apps` solo en los widgets de acción, que no usan huecos.
                Provider::Apps => unreachable!("apps en un widget de escritorio"),
            })
            .collect();
        self.sched = Scheduler::default();
        self.masks = vec![0; keys.len()];
        self.due = Vec::with_capacity(keys.len());
    }

    /// Actualiza los huecos vencidos (o todos, con `all`), regenera solo lo
    /// que depende de campos cambiados y repinta lo mínimo de cada ventana.
    /// Con `full` repinta todas enteras. Al final rearma el temporizador.
    pub fn refresh(&mut self, all: bool, full: bool) -> Result<()> {
        let now = unsafe { GetTickCount64() };
        self.due.clear();
        if all {
            self.due.extend(0..self.slots.len());
        } else {
            self.due.extend(self.sched.due(now));
        }
        self.masks.fill(0);
        for &s in &self.due {
            let (mask, delay) = self.slots[s].update();
            self.masks[s] = mask;
            self.sched.set(s, now, delay);
        }

        // Un widget que falla no impide actualizar los demás.
        let mut res = Ok(());
        if full || self.masks.iter().any(|&m| m != 0) {
            for k in 0..self.items.len() {
                if let Err(e) = self.update_item(k, full) {
                    res = Err(e);
                }
            }
        }

        unsafe {
            match self.sched.next_delay(now) {
                Some(d) => {
                    SetTimer(Some(self.host), TIMER_ID, d, None);
                }
                None => {
                    let _ = KillTimer(Some(self.host), TIMER_ID);
                }
            }
        }
        res
    }

    fn update_item(&mut self, k: usize, full: bool) -> Result<()> {
        let Self {
            gfx,
            items,
            slots,
            masks,
            changed,
            buf,
            ..
        } = self;
        let Instance {
            widget,
            slot_of,
            vals,
            win,
            ..
        } = &mut items[k];
        let touched =
            |src: usize, field: usize| slot_of[src].is_some_and(|s| masks[s] & (1 << field) != 0);
        // Los ajustes no cambian sin recargar: solo cuentan al repintar entero.
        let tpl_touched = |tpl: &[Seg]| {
            tpl.iter().any(|seg| match *seg {
                Seg::Var { src, field } => touched(src, field),
                Seg::Lit(_) | Seg::Set { .. } => false,
            })
        };
        let fill = |buf: &mut String, tpl: &[Seg]| {
            buf.clear();
            for seg in tpl {
                match seg {
                    Seg::Lit(s) => buf.push_str(s),
                    Seg::Var { src, field } => {
                        if let Some(s) = slot_of[*src] {
                            buf.push_str(slots[s].get(*field));
                        }
                    }
                    Seg::Set { setting, field } => {
                        buf.push_str(&widget.settings[*setting].text(&vals[*setting], *field));
                    }
                }
            }
        };
        let value = |n: Num| match n {
            Num::Const(v) => v,
            Num::Var { src, field } => slot_of[src].map_or(f32::NAN, |s| slots[s].num(field)),
        };
        let num_touched = |n: Num| match n {
            Num::Const(_) => false,
            Num::Var { src, field } => touched(src, field),
        };

        changed.clear();
        for (i, node) in widget.nodes.iter().enumerate() {
            let mut ch = false;
            match node {
                Node::Column(_) | Node::Row(_) | Node::Input { .. } | Node::List { .. } => {}
                Node::Text { tpl, style } => {
                    if full || tpl_touched(tpl) {
                        fill(buf, tpl);
                        ch = win.view.set_text(gfx, i, *style, buf)?;
                    }
                }
                Node::Bar(n) => {
                    if full || num_touched(*n) {
                        ch = win.view.set_value(i, value(*n));
                    }
                }
                Node::Ring { value: n, label } => {
                    if full || num_touched(*n) {
                        ch = win.view.set_value(i, value(*n));
                    }
                    if !label.is_empty() && (full || tpl_touched(label)) {
                        fill(buf, label);
                        ch |= win.view.set_text(gfx, i, Style::Caption, buf)?;
                    }
                }
            }
            if ch {
                changed.push(i);
            }
        }
        if full || !changed.is_empty() {
            win.view.update(gfx, widget, changed, full)?;
        }
        Ok(())
    }

    /// El usuario soltó una ventana tras arrastrarla: se guarda su posición
    /// y se repinta el panel con el fondo de su nuevo sitio.
    pub fn moved(&mut self, hwnd: HWND) -> Result<()> {
        let Some(k) = self.items.iter().position(|i| i.win.hwnd == hwnd) else {
            return Ok(());
        };
        let mut r = RECT::default();
        unsafe { GetWindowRect(hwnd, &mut r)? };
        let pos = POINT {
            x: r.left,
            y: r.top,
        };
        let item = &mut self.items[k];
        item.win.view.moved(pos, self.backdrop.as_ref());
        if let Some(c) = self.desk.get_mut(item.copy) {
            c.pos = Some((pos.x, pos.y));
        }
        self.save_desk();
        self.update_item(k, true)?;
        // Si salió de la pila, las de debajo suben a ocupar su sitio.
        self.restack()
    }

    /// Mientras se arrastra `hwnd` (`WM_MOVING`): desplaza `r` para pegarlo a
    /// los bordes del área de trabajo de su monitor y a los otros widgets
    /// cercanos (ver `desk::snap`).
    pub fn snap(&self, hwnd: HWND, r: &mut RECT) {
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        unsafe {
            let mon = MonitorFromRect(r, MONITOR_DEFAULTTONEAREST);
            if !GetMonitorInfoW(mon, &mut info).as_bool() {
                return;
            }
        }
        let others: Vec<RECT> = self
            .items
            .iter()
            .filter(|i| i.win.hwnd != hwnd)
            .map(|i| {
                let (p, s) = (i.win.view.pos(), i.win.view.size());
                RECT {
                    left: p.x,
                    top: p.y,
                    right: p.x + s.cx,
                    bottom: p.y + s.cy,
                }
            })
            .collect();
        let px = |dip: f32| (dip * self.gfx.scale()).round() as i32;
        let (dx, dy) = desk::snap(
            *r,
            info.rcWork,
            &others,
            px(MARGIN),
            px(GAP),
            px(SNAP_REACH),
        );
        r.left += dx;
        r.right += dx;
        r.top += dy;
        r.bottom += dy;
    }

    /// Posiciones de la pila de la derecha para ventanas de los tamaños dados.
    fn stack(&self, sizes: &[SIZE]) -> Vec<POINT> {
        let mut work = RECT::default();
        unsafe {
            // Si falla, (0, 0, 0, 0): los widgets quedarían fuera de la vista,
            // pero el resto sigue funcionando.
            let _ = SystemParametersInfoW(
                SPI_GETWORKAREA,
                0,
                Some(&mut work as *mut _ as *mut c_void),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            );
        }
        let px = |dip: f32| (dip * self.gfx.scale()).round() as i32;
        library::stack(sizes, work, px(MARGIN), px(GAP))
    }

    /// Recoloca las copias apiladas (las nunca movidas) que no estén en su
    /// sitio de la pila.
    fn restack(&mut self) -> Result<()> {
        let free: Vec<usize> = (0..self.items.len())
            .filter(|&k| {
                self.desk
                    .get(self.items[k].copy)
                    .is_some_and(|c| c.pos.is_none())
            })
            .collect();
        let sizes: Vec<SIZE> = free
            .iter()
            .map(|&k| self.items[k].win.view.size())
            .collect();
        for (k, pos) in free.into_iter().zip(self.stack(&sizes)) {
            let item = &mut self.items[k];
            if item.win.view.pos() == pos {
                continue;
            }
            unsafe {
                SetWindowPos(
                    item.win.hwnd,
                    None,
                    pos.x,
                    pos.y,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                )?;
            }
            item.win.view.moved(pos, self.backdrop.as_ref());
            self.update_item(k, true)?;
        }
        Ok(())
    }

    /// El lugar elegido en el proceso hijo `--pick-place` (ver `place`), si
    /// la copia sigue siendo de ese widget y el lugar encaja con su ajuste.
    /// `true` si cambió algo (guardado; falta recargar).
    pub fn set_place(&mut self, p: &place::Picked) -> bool {
        if self.desk.get(p.copy).is_none_or(|c| c.widget != p.widget) {
            return false;
        }
        let Some(item) = self.items.iter().find(|i| i.copy == p.copy) else {
            return false;
        };
        let w = &item.widget;
        let Some(i) = w
            .settings
            .iter()
            .position(|s| s.name == p.setting && matches!(s.kind, settings::Kind::Place { .. }))
        else {
            return false;
        };
        match w.settings[i].parse_val(&p.place) {
            Some(v) if v != item.vals[i] => {
                let mut vals = item.vals.clone();
                vals[i] = v;
                self.desk[p.copy].settings = settings::to_map(&w.settings, &vals);
                self.save_desk();
                true
            }
            _ => false,
        }
    }

    /// Guarda las copias. Si no se puede escribir, lo cambiado vale hasta
    /// salir: no merece un aviso cada vez que se mueve un widget.
    fn save_desk(&self) {
        if let Some(p) = &self.desk_path {
            let _ = desk::write(p, &self.desk, locked());
        }
    }

    /// Bloquea o desbloquea la posición de todos los widgets.
    pub fn set_locked(&mut self, on: bool) {
        LOCKED.store(on, Ordering::Relaxed);
        self.save_desk();
    }

    /// Lo que ofrece el menú de una ventana de widget.
    pub fn copy_menu(&self, hwnd: HWND) -> Option<CopyMenu> {
        let item = self.items.iter().find(|i| i.win.hwnd == hwnd)?;
        let name = &self.desk.get(item.copy)?.widget;
        let others = self.desk.iter().filter(|c| c.widget == *name).count() > 1;
        Some(CopyMenu {
            copy: item.copy,
            name: item.widget.name.clone(),
            can_add: self.desk.len() < library::MAX_WIDGETS,
            can_remove: others,
            can_uninstall: self.uninstall_folder(&item.path).is_some(),
            locked: locked(),
            places: place_items(&item.widget, &item.vals),
            choices: choice_menus(&item.widget, &item.vals),
        })
    }

    /// Carpeta que se borra al quitar el widget del `widget.json` en `path`:
    /// solo una subcarpeta directa de la carpeta de widgets (no con un solo
    /// widget, para desarrollo).
    fn uninstall_folder(&self, path: &Path) -> Option<PathBuf> {
        let widgets_dir = self.desk_path.as_deref()?.parent()?;
        let dir = path.parent()?;
        (dir.parent()? == widgets_dir).then(|| dir.to_path_buf())
    }

    /// Widgets que se pueden quitar desde la bandeja: los de escritorio (una
    /// vez cada uno, tengan las copias que tengan) y los de acción, que no
    /// tienen ventana en la que hacer clic derecho.
    pub fn removable(&self) -> Vec<Removable> {
        let desktop = self.items.iter().map(|i| (&i.path, &i.widget));
        let actions = self.actions.iter().map(|a| (&a.path, &a.widget));
        let mut out: Vec<Removable> = Vec::new();
        for (path, widget) in desktop.chain(actions) {
            if !out
                .iter()
                .any(|r| Some(r.folder.as_path()) == path.parent())
                && let Some(r) = self.removable_of(path, widget)
            {
                out.push(r);
            }
        }
        out
    }

    fn removable_of(&self, path: &Path, widget: &Widget) -> Option<Removable> {
        let folder_name = folder(path);
        Some(Removable {
            name: widget.name.clone(),
            folder: self.uninstall_folder(path)?,
            copies: self.desk.iter().filter(|c| c.widget == folder_name).count(),
        })
    }

    /// Ejecuta una orden del menú de un widget sobre la copia `copy`.
    pub fn copy_command(&mut self, cmd: u32, copy: usize) -> CopyAction {
        let Some(c) = self.desk.get(copy).cloned() else {
            return CopyAction::None;
        };
        let others = self.desk.iter().filter(|o| o.widget == c.widget).count() > 1;
        match cmd {
            CMD_LOCK => {
                self.set_locked(!locked());
                return CopyAction::None;
            }
            CMD_ADD_COPY if self.desk.len() < library::MAX_WIDGETS => {
                // Junto a la original si se movió; si no, al final de la pila.
                // Con los mismos ajustes.
                let d = (COPY_OFFSET * self.gfx.scale()).round() as i32;
                self.desk.insert(
                    copy + 1,
                    Placement {
                        widget: c.widget,
                        pos: c.pos.map(|(x, y)| (x + d, y + d)),
                        settings: c.settings,
                    },
                );
            }
            cmd if (CMD_PLACE..CMD_PLACE + settings::MAX_SETTINGS as u32).contains(&cmd) => {
                let item = self.items.iter().find(|i| i.copy == copy);
                let i = (cmd - CMD_PLACE) as usize;
                return match item.map(|it| (it.widget.settings.get(i), it.vals.get(i))) {
                    Some((Some(s), Some(v @ Val::Place(_)))) => CopyAction::PickPlace {
                        widget: c.widget,
                        copy,
                        setting: s.name.clone(),
                        title: s.label.clone(),
                        current: s.text(v, 0),
                    },
                    _ => CopyAction::None,
                };
            }
            c if c >= CMD_SETTING => {
                let (setting, option) = (
                    ((c - CMD_SETTING) / CHOICE_SLOTS) as usize,
                    ((c - CMD_SETTING) % CHOICE_SLOTS) as usize,
                );
                let Some(item) = self.items.iter().find(|i| i.copy == copy) else {
                    return CopyAction::None;
                };
                let w = &item.widget;
                let valid = matches!(
                    w.settings.get(setting).map(|s| &s.kind),
                    Some(settings::Kind::Choice { options, .. }) if option < options.len()
                );
                if !valid || item.vals[setting] == Val::Choice(option) {
                    return CopyAction::None;
                }
                let mut vals = item.vals.clone();
                vals[setting] = Val::Choice(option);
                self.desk[copy].settings = settings::to_map(&w.settings, &vals);
            }
            CMD_REMOVE_COPY if others => {
                self.desk.remove(copy);
            }
            CMD_UNINSTALL => {
                let item = self.items.iter().find(|i| i.copy == copy);
                return match item.and_then(|i| self.removable_of(&i.path, &i.widget)) {
                    Some(r) => CopyAction::Uninstall(r),
                    None => CopyAction::None,
                };
            }
            _ => return CopyAction::None,
        }
        self.save_desk();
        CopyAction::Reload
    }

    /// Cambió el fondo de escritorio o la disposición de monitores: rehacer
    /// el mapa (si de verdad es otro) y repintar enteros los paneles.
    pub fn backdrop_changed(&mut self) -> Result<()> {
        let mut ours: Vec<HWND> = self.items.iter().map(|i| i.win.hwnd).collect();
        ours.extend(self.search.as_ref().map(Search::hwnd));
        let shown = DESKTOP_SHOWN.swap(false, Ordering::Relaxed);
        let follow = std::mem::take(&mut self.follow_up);
        let up = backdrop::update(
            &mut self.backdrop,
            self.gfx.scale(),
            Some(&ours),
            shown || follow,
        );
        self.arm_live(up.live);
        // Al mostrar el escritorio, Wallpaper Engine puede estar aún cargando
        // un fondo nuevo: se vuelve a capturar un par de veces más.
        if up.live && shown {
            self.follow_ups = FOLLOW_UPS;
        }
        if up.live && self.follow_ups > 0 {
            self.follow_ups -= 1;
            unsafe {
                SetTimer(Some(self.host), FOLLOW_UP_TIMER_ID, FOLLOW_UP_MS, None);
            }
        }
        if !up.changed {
            return Ok(());
        }
        for item in &mut self.items {
            item.win.view.set_backdrop(self.backdrop.as_ref());
        }
        self.refresh(false, true)
    }

    /// Captura de seguimiento tras mostrarse el escritorio.
    pub fn follow_up(&mut self) -> Result<()> {
        self.follow_up = true;
        self.backdrop_changed()
    }

    /// Con un fondo animado, reintenta la captura cada minuto (ver
    /// `backdrop::update`); sin él, no hay temporizador.
    ///
    /// Con un fondo animado escucha además los cambios de ventana activa: al
    /// mostrar el escritorio (Win+D, minimizar) se puede capturar enseguida.
    /// Windows solo avisa cuando el usuario cambia de ventana: en reposo no
    /// despierta.
    fn arm_live(&mut self, live: bool) {
        unsafe {
            match (live, self.foreground_hook) {
                (true, None) => {
                    FOREGROUND_HOST.store(self.host.0 as isize, Ordering::Relaxed);
                    let hook = SetWinEventHook(
                        EVENT_SYSTEM_FOREGROUND,
                        EVENT_SYSTEM_FOREGROUND,
                        None,
                        Some(foreground_changed),
                        0,
                        0,
                        WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                    );
                    self.foreground_hook = (!hook.is_invalid()).then_some(hook);
                }
                (false, Some(hook)) => {
                    let _ = UnhookWinEvent(hook);
                    self.foreground_hook = None;
                }
                _ => {}
            }
        }
        if !live {
            self.live_checks = self.live_checks.saturating_sub(1);
        }
        unsafe {
            if live || self.live_checks > 0 {
                SetTimer(
                    Some(self.host),
                    LIVE_TIMER_ID,
                    backdrop::LIVE_RETRY_MS,
                    None,
                );
            } else {
                let _ = KillTimer(Some(self.host), LIVE_TIMER_ID);
            }
        }
    }

    /// Se pulsó el atajo `id`: abre su widget de acción o, si ya hay uno
    /// abierto, lo cierra. Devuelve el que haya que cerrar, para soltarlo
    /// fuera del préstamo.
    pub fn hotkey(&mut self, id: usize) -> Result<Option<Search>> {
        if let Some(open) = self.search.take() {
            return Ok(Some(open));
        }
        let Some(action) = id.checked_sub(1).and_then(|k| self.actions.get(k)) else {
            return Ok(None);
        };
        self.search = Some(Search::open(&self.gfx, &action.widget)?);
        Ok(None)
    }

    /// Un evento de la ventana del widget de acción abierto. Devuelve el
    /// widget si hay que cerrarlo y lo que haya que abrir después.
    pub fn search_event(&mut self, hwnd: HWND, ev: Event) -> (Option<Search>, Option<Launch>) {
        let Some(s) = self.search.as_mut().filter(|s| s.hwnd() == hwnd) else {
            return (None, None);
        };
        match s.handle(&self.gfx, ev) {
            Ok(Outcome::Keep) => (None, None),
            Ok(Outcome::Close) | Err(_) => (self.search.take(), None),
            Ok(Outcome::Open(target)) => (self.search.take(), Some(target)),
        }
    }

    /// El proceso hijo terminó de escribir la caché de iconos: si el
    /// buscador sigue abierto, los muestra ya.
    pub fn icons_ready(&mut self) -> Result<()> {
        match self.search.as_mut() {
            Some(s) => s.icons_ready(&self.gfx),
            None => Ok(()),
        }
    }

    /// Un proceso hijo `--fetch` guardó datos nuevos de la red (ver `net`):
    /// relee las cachés que cambiaron y repinta solo lo que depende de
    /// ellas.
    pub fn net_ready(&mut self) -> Result<()> {
        self.masks.fill(0);
        for (s, slot) in self.slots.iter_mut().enumerate() {
            if let Running::Http(p) = slot {
                self.masks[s] = p.reload_cache();
            }
        }
        let mut res = Ok(());
        if self.masks.iter().any(|&m| m != 0) {
            for k in 0..self.items.len() {
                if let Err(e) = self.update_item(k, false) {
                    res = Err(e);
                }
            }
        }
        res
    }

    /// La hora o el formato regional cambiaron: recalcular todo.
    pub fn invalidate(&mut self) -> Result<()> {
        for p in &mut self.slots {
            p.invalidate();
        }
        self.refresh(true, false)
    }
}

/// Ventana anfitriona, para el aviso de cambio de ventana activa (que no
/// lleva datos propios).
static FOREGROUND_HOST: AtomicIsize = AtomicIsize::new(0);
/// El escritorio pasó a ser la ventana activa (Win+D, clic en él, minimizar
/// lo demás): hay que volver a capturar el fondo animado.
static DESKTOP_SHOWN: AtomicBool = AtomicBool::new(false);

fn is_desktop(h: HWND) -> bool {
    let mut buf = [0u16; 16];
    let n = unsafe { GetClassNameW(h, &mut buf) } as usize;
    matches!(
        String::from_utf16_lossy(&buf[..n]).as_str(),
        "Progman" | "WorkerW"
    )
}

/// Cambió la ventana activa con un fondo animado: intentar capturar en
/// cuanto termine la animación (el temporizador del fondo agrupa los avisos).
unsafe extern "system" fn foreground_changed(
    _hook: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    _object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    if is_desktop(hwnd) {
        DESKTOP_SHOWN.store(true, Ordering::Relaxed);
    }
    let host = HWND(FOREGROUND_HOST.load(Ordering::Relaxed) as *mut _);
    unsafe {
        SetTimer(Some(host), BACKDROP_TIMER_ID, BACKDROP_DELAY_MS, None);
    }
}

/// Órdenes del menú de un widget.
pub const CMD_ADD_COPY: u32 = 1;
pub const CMD_REMOVE_COPY: u32 = 2;
pub const CMD_UNINSTALL: u32 = 3;
pub const CMD_LOCK: u32 = 4;
/// Opción `o` del ajuste `s` (de tipo `choice`): `CMD_SETTING + s *
/// CHOICE_SLOTS + o`.
pub const CMD_SETTING: u32 = 1000;
/// Elegir el lugar del ajuste `s` (de tipo `place`): `CMD_PLACE + s`.
pub const CMD_PLACE: u32 = 900;
const CHOICE_SLOTS: u32 = settings::MAX_OPTIONS as u32;
/// Desplazamiento de una copia nueva respecto a la original, en DIP.
const COPY_OFFSET: f32 = 24.0;

/// Lo que ofrece el menú de un widget (ver [`App::copy_menu`]).
pub struct CopyMenu {
    pub copy: usize,
    pub name: String,
    pub can_add: bool,
    /// Hay otras copias del mismo widget.
    pub can_remove: bool,
    /// El widget (con todas sus copias) se puede desinstalar.
    pub can_uninstall: bool,
    /// Las posiciones están bloqueadas.
    pub locked: bool,
    /// Los ajustes de tipo `place` de esta copia: índice y texto («Ciudad:
    /// Madrid…»). Abren una ventana para elegir el lugar.
    pub places: Vec<(usize, String)>,
    /// Los ajustes de tipo `choice` de esta copia, que se eligen en el menú.
    pub choices: Vec<ChoiceMenu>,
}

/// Un submenú con las opciones de un ajuste.
pub struct ChoiceMenu {
    pub setting: usize,
    pub label: String,
    pub options: Vec<String>,
    pub selected: usize,
}

fn place_items(w: &Widget, vals: &[Val]) -> Vec<(usize, String)> {
    w.settings
        .iter()
        .zip(vals)
        .enumerate()
        .filter(|(_, (_, v))| matches!(v, Val::Place(_)))
        .map(|(i, (s, v))| (i, format!("{}: {}…", s.label, s.text(v, 0))))
        .collect()
}

fn choice_menus(w: &Widget, vals: &[Val]) -> Vec<ChoiceMenu> {
    w.settings
        .iter()
        .zip(vals)
        .enumerate()
        .filter_map(|(setting, (s, v))| match (&s.kind, v) {
            (settings::Kind::Choice { options, .. }, Val::Choice(selected)) => Some(ChoiceMenu {
                setting,
                label: s.label.clone(),
                options: options.iter().map(|o| o.label.clone()).collect(),
                selected: *selected,
            }),
            _ => None,
        })
        .collect()
}

/// Qué hacer tras una orden del menú de un widget.
pub enum CopyAction {
    None,
    Reload,
    /// Pedir confirmación, borrar la carpeta y recargar.
    Uninstall(Removable),
    /// Abrir la ventana para elegir el lugar de un ajuste `place` (ver
    /// `place`). `widget` es la carpeta del widget.
    PickPlace {
        widget: String,
        copy: usize,
        setting: String,
        title: String,
        current: String,
    },
}

/// Un widget que se puede quitar entero.
pub struct Removable {
    pub name: String,
    pub folder: PathBuf,
    /// Sus copias en el escritorio (0 en uno de acción).
    pub copies: usize,
}

/// Muestra el menú de un widget en `(x, y)` y devuelve la orden elegida (0 si
/// ninguna). `owner` es la ventana anfitriona: los widgets no se activan.
pub fn show_copy_menu(owner: HWND, x: i32, y: i32, m: &CopyMenu) -> u32 {
    let flag = |on: bool| if on { MF_STRING } else { MF_STRING | MF_GRAYED };
    unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            return 0;
        };
        let title = HSTRING::from(menu_text(&m.name));
        let mut ok = AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, &title)
            .and_then(|_| AppendMenuW(menu, MF_SEPARATOR, 0, None));
        for (i, text) in &m.places {
            let id = (CMD_PLACE + *i as u32) as usize;
            let text = HSTRING::from(menu_text(text));
            ok = ok.and_then(|_| AppendMenuW(menu, MF_STRING, id, &text));
        }
        // Un submenú por ajuste de tipo `choice`, con la opción actual marcada.
        // Al añadirlos al menú, se destruyen con él.
        for c in &m.choices {
            let Ok(sub) = CreatePopupMenu() else {
                continue;
            };
            for (o, label) in c.options.iter().enumerate() {
                let flags = if o == c.selected {
                    MF_STRING | MF_CHECKED
                } else {
                    MF_STRING
                };
                let id = CMD_SETTING + c.setting as u32 * CHOICE_SLOTS + o as u32;
                ok = ok.and_then(|_| {
                    AppendMenuW(sub, flags, id as usize, &HSTRING::from(menu_text(label)))
                });
            }
            let label = HSTRING::from(menu_text(&c.label));
            ok = ok.and_then(|_| AppendMenuW(menu, MF_POPUP, sub.0 as usize, &label));
        }
        if !m.choices.is_empty() || !m.places.is_empty() {
            ok = ok.and_then(|_| AppendMenuW(menu, MF_SEPARATOR, 0, None));
        }
        ok = ok.and_then(|_| {
            AppendMenuW(
                menu,
                flag(m.can_add),
                CMD_ADD_COPY as usize,
                w!("Añadir otra copia"),
            )
        });
        // Las dos siempre a la vista: con una sola copia, «Quitar esta copia»
        // sale en gris y queda claro que lo que se quita es el widget.
        ok = ok
            .and_then(|_| {
                AppendMenuW(
                    menu,
                    flag(m.can_remove),
                    CMD_REMOVE_COPY as usize,
                    w!("Quitar esta copia"),
                )
            })
            .and_then(|_| {
                AppendMenuW(
                    menu,
                    flag(m.can_uninstall),
                    CMD_UNINSTALL as usize,
                    w!("Quitar widget…"),
                )
            })
            .and_then(|_| AppendMenuW(menu, MF_SEPARATOR, 0, None))
            .and_then(|_| AppendMenuW(menu, lock_flag(m.locked), CMD_LOCK as usize, LOCK_TEXT));
        let mut cmd = 0;
        if ok.is_ok() {
            // Sin esto el menú no se cierra al hacer clic fuera.
            let _ = SetForegroundWindow(owner);
            cmd = TrackPopupMenuEx(
                menu,
                (TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON).0,
                x,
                y,
                owner,
                None,
            )
            .0 as u32;
            let _ = PostMessageW(Some(owner), WM_NULL, WPARAM(0), LPARAM(0));
        }
        let _ = DestroyMenu(menu);
        cmd
    }
}

/// Texto de la orden de bloquear, igual en el menú del widget y en el de la
/// bandeja; lleva una marca cuando está activa.
pub const LOCK_TEXT: PCWSTR = w!("Bloquear posición");

pub fn lock_flag(locked: bool) -> MENU_ITEM_FLAGS {
    if locked {
        MF_STRING | MF_CHECKED
    } else {
        MF_STRING
    }
}

/// Texto que viene de un widget, para un menú: `&` marcaría la letra
/// siguiente como atajo y desaparecería.
pub fn menu_text(s: &str) -> String {
    s.replace('&', "&&")
}

/// Nombre de la carpeta de un widget a partir de la ruta de su `widget.json`.
fn folder(path: &Path) -> String {
    path.parent()
        .and_then(Path::file_name)
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Una ventana en `pos` se ve: su centro cae en algún monitor (p. ej. no si
/// se guardó en uno que ya no está conectado).
fn on_screen(pos: POINT, size: SIZE) -> bool {
    let center = POINT {
        x: pos.x + size.cx / 2,
        y: pos.y + size.cy / 2,
    };
    !unsafe { MonitorFromPoint(center, MONITOR_DEFAULTTONULL) }.is_invalid()
}

/// Registra en la ventana anfitriona el atajo de un widget de acción.
/// Windows lo vigila: no despierta al proceso hasta que se pulsa.
fn register_hotkey(host: HWND, id: i32, widget: &Widget) -> std::result::Result<(), String> {
    let Some(action) = &widget.action else {
        return Ok(());
    };
    let hk = action.hotkey;
    let mut mods = MOD_NOREPEAT;
    for (on, m) in [
        (hk.ctrl, MOD_CONTROL),
        (hk.alt, MOD_ALT),
        (hk.shift, MOD_SHIFT),
        (hk.win, MOD_WIN),
    ] {
        if on {
            mods |= m;
        }
    }
    unsafe { RegisterHotKey(Some(host), id, mods, u32::from(hk.vk)) }.map_err(|e| {
        if e.code() == ERROR_HOTKEY_ALREADY_REGISTERED.to_hresult() {
            "el atajo de teclado ya lo usa otra aplicación (o otro widget); cámbialo en \"action.hotkey\"".to_owned()
        } else {
            format!("no se pudo registrar el atajo de teclado: {e}")
        }
    })
}

/// Hueco para una fuente: `time` se comparte entre fuentes del mismo
/// intervalo (de él depende la alineación); `system`, siempre, y
/// `http-json`, entre fuentes iguales (misma clave `http`), al intervalo más
/// corto que se pida.
fn slot_for(keys: &mut Vec<SlotKey>, provider: Provider, every_ms: u32, http: u64) -> usize {
    let found = keys.iter().position(|k| {
        k.provider == provider
            && match provider {
                Provider::System => true,
                Provider::HttpJson => k.http == http,
                _ => k.every_ms == every_ms,
            }
    });
    match found {
        Some(i) => {
            keys[i].every_ms = keys[i].every_ms.min(every_ms);
            i
        }
        None => {
            keys.push(SlotKey {
                provider,
                every_ms,
                http,
            });
            keys.len() - 1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_slots() {
        let mut keys = Vec::new();
        assert_eq!(slot_for(&mut keys, Provider::Time, 1000, 0), 0);
        assert_eq!(slot_for(&mut keys, Provider::System, 5000, 0), 1);
        assert_eq!(slot_for(&mut keys, Provider::Time, 1000, 0), 0);
        assert_eq!(slot_for(&mut keys, Provider::Time, 60_000, 0), 2);
        // Un segundo widget de sistema más rápido acelera el único hueco.
        assert_eq!(slot_for(&mut keys, Provider::System, 2000, 0), 1);
        assert_eq!(slot_for(&mut keys, Provider::System, 9000, 0), 1);
        assert_eq!(keys.len(), 3);
        assert_eq!(keys[1].every_ms, 2000);
    }
}
