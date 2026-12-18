//! Los widgets en marcha y las fuentes de datos que comparten.
//!
//! Cada fuente usada se convierte en un «hueco» compartido: todos los widgets
//! que piden `time` con el mismo intervalo leen el mismo proveedor, y todos
//! los que piden `system` leen una única instancia (al intervalo más corto que
//! pidan). Un solo planificador lleva los vencimientos de los huecos y arma un
//! único temporizador en la ventana anfitriona.

use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

use crate::apps::Launch;
use crate::backdrop::{self, Backdrop};
use crate::library::{self, Entry};
use crate::sched::Scheduler;
use crate::search::{Event, Outcome, Search};
use crate::sys::SystemProvider;
use crate::time::TimeProvider;
use crate::view::{Gfx, View};
use crate::widget::{Node, Num, Provider, Seg, Style, Widget};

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

enum Running {
    Time(TimeProvider),
    System(SystemProvider),
}

impl Running {
    fn get(&self, field: usize) -> &str {
        match self {
            Self::Time(p) => p.get(field),
            Self::System(p) => p.get(field),
        }
    }
    fn num(&self, field: usize) -> f32 {
        match self {
            Self::Time(_) => f32::NAN, // `time` no tiene campos porcentuales
            Self::System(p) => p.num(field),
        }
    }
    fn update(&mut self) -> (u64, u32) {
        match self {
            Self::Time(p) => p.update(),
            Self::System(p) => p.update(),
        }
    }
    fn invalidate(&mut self) {
        match self {
            Self::Time(p) => p.invalidate(),
            Self::System(p) => p.invalidate(),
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
    widget: Widget,
    /// Hueco compartido de cada fuente del widget (`None` si no la usa).
    slot_of: Vec<Option<usize>>,
    win: Window,
}

/// Qué proveedor alimenta un hueco y a qué intervalo.
#[derive(Clone, Copy, Debug, PartialEq)]
struct SlotKey {
    provider: Provider,
    every_ms: u32,
}

/// Widget de acción (buscador): sin ventana hasta que se pulsa su atajo.
struct ActionItem {
    path: PathBuf,
    widget: Widget,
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

    /// Sustituye los widgets por los de `entries`. Un widget que no se pudo
    /// leer pero ya estaba cargado conserva su versión anterior. Devuelve los
    /// errores de carga, los avisos de widgets que sí se cargaron (p. ej. sin
    /// atajo) y las ventanas viejas, que el llamante suelta sin préstamos.
    pub fn load(&mut self, entries: Vec<Entry>) -> (Vec<String>, Vec<String>, Retired) {
        let mut retired = Vec::with_capacity(self.items.len());
        let mut old: Vec<(PathBuf, Widget)> = Vec::new();
        for i in std::mem::take(&mut self.items) {
            retired.push(i.win);
            old.push((i.path, i.widget));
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
        for (path, res) in entries {
            let prev = old
                .iter()
                .position(|(p, _)| *p == path)
                .map(|k| old.swap_remove(k).1);
            match (res, prev) {
                (Ok(w), _) => widgets.push((path, w)),
                (Err(e), Some(w)) => {
                    errors.push(format!("{e}\n(se mantiene la versión anterior)"));
                    widgets.push((path, w));
                }
                (Err(e), None) => errors.push(e),
            }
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

        let scale = self.gfx.scale();
        // Con un fondo animado aún no se puede capturar (no hay ventanas): se
        // intenta en cuanto se vean, con el temporizador del fondo.
        let live = backdrop::update(&mut self.backdrop, scale, None, false).live;
        let sizes: Vec<SIZE> = widgets
            .iter()
            .map(|(_, w)| SIZE {
                cx: (w.w * scale).round() as i32,
                cy: (w.h * scale).round() as i32,
            })
            .collect();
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
        let px = |dip: f32| (dip * scale).round() as i32;
        let places = library::stack(&sizes, work, px(MARGIN), px(GAP));
        for (((path, widget), size), pos) in widgets.into_iter().zip(sizes).zip(places) {
            match self.create_window(&widget, size, pos) {
                Ok(win) => self.items.push(Instance {
                    path,
                    widget,
                    slot_of: Vec::new(),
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
        for item in &mut self.items {
            item.slot_of = item
                .widget
                .sources
                .iter()
                .map(|s| s.used.then(|| slot_for(&mut keys, s.provider, s.every_ms)))
                .collect();
        }
        self.slots = keys
            .iter()
            .map(|k| match k.provider {
                Provider::Time => Running::Time(TimeProvider::new(k.every_ms)),
                Provider::System => Running::System(SystemProvider::new(k.every_ms)),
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
            win,
            ..
        } = &mut items[k];
        let touched =
            |src: usize, field: usize| slot_of[src].is_some_and(|s| masks[s] & (1 << field) != 0);
        let tpl_touched = |tpl: &[Seg]| {
            tpl.iter().any(|seg| match *seg {
                Seg::Var { src, field } => touched(src, field),
                Seg::Lit(_) => false,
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
/// intervalo (de él depende la alineación); `system`, siempre, al intervalo
/// más corto que se pida.
fn slot_for(keys: &mut Vec<SlotKey>, provider: Provider, every_ms: u32) -> usize {
    let found = keys.iter().position(|k| {
        k.provider == provider && (provider == Provider::System || k.every_ms == every_ms)
    });
    match found {
        Some(i) => {
            keys[i].every_ms = keys[i].every_ms.min(every_ms);
            i
        }
        None => {
            keys.push(SlotKey { provider, every_ms });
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
        assert_eq!(slot_for(&mut keys, Provider::Time, 1000), 0);
        assert_eq!(slot_for(&mut keys, Provider::System, 5000), 1);
        assert_eq!(slot_for(&mut keys, Provider::Time, 1000), 0);
        assert_eq!(slot_for(&mut keys, Provider::Time, 60_000), 2);
        // Un segundo widget de sistema más rápido acelera el único hueco.
        assert_eq!(slot_for(&mut keys, Provider::System, 2000), 1);
        assert_eq!(slot_for(&mut keys, Provider::System, 9000), 1);
        assert_eq!(keys.len(), 3);
        assert_eq!(keys[1].every_ms, 2000);
    }
}
