//! Los widgets en marcha y las fuentes de datos que comparten.
//!
//! Cada fuente usada se convierte en un «hueco» compartido: todos los widgets
//! que piden `time` con el mismo intervalo leen el mismo proveedor, y todos
//! los que piden `system` leen una única instancia (al intervalo más corto que
//! pidan). Un solo planificador lleva los vencimientos de los huecos y arma un
//! único temporizador en la ventana anfitriona.

use std::ffi::c_void;
use std::path::PathBuf;

use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

use crate::backdrop::{self, Backdrop};
use crate::library::{self, Entry};
use crate::sched::Scheduler;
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

pub struct App {
    host: HWND,
    gfx: Gfx,
    /// Fondo de escritorio desenfocado que comparten los paneles glass.
    backdrop: Option<Backdrop>,
    items: Vec<Instance>,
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
pub struct Retired(#[allow(dead_code)] Vec<Window>);

impl App {
    pub fn new(host: HWND, gfx: Gfx) -> Self {
        Self {
            host,
            gfx,
            backdrop: None,
            items: Vec::new(),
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
    /// avisos y las ventanas viejas, que el llamante suelta sin préstamos.
    pub fn load(&mut self, entries: Vec<Entry>) -> (Vec<String>, Retired) {
        let mut old = std::mem::take(&mut self.items);
        let mut retired = Vec::with_capacity(old.len());
        let mut errors = Vec::new();
        let mut widgets = Vec::with_capacity(entries.len());
        for (path, res) in entries {
            let prev = old.iter().position(|i| i.path == path).map(|k| {
                let Instance { widget, win, .. } = old.swap_remove(k);
                retired.push(win);
                widget
            });
            match (res, prev) {
                (Ok(w), _) => widgets.push((path, w)),
                (Err(e), Some(w)) => {
                    errors.push(format!("{e}\n(se mantiene la versión anterior)"));
                    widgets.push((path, w));
                }
                (Err(e), None) => errors.push(e),
            }
        }
        retired.extend(old.into_iter().map(|i| i.win));

        let scale = self.gfx.scale();
        backdrop::update(&mut self.backdrop, scale);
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
        (errors, Retired(retired))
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
                Node::Column(_) | Node::Row(_) => {}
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
        if !backdrop::update(&mut self.backdrop, self.gfx.scale()) {
            return Ok(());
        }
        for item in &mut self.items {
            item.win.view.set_backdrop(self.backdrop.as_ref());
        }
        self.refresh(false, true)
    }

    /// La hora o el formato regional cambiaron: recalcular todo.
    pub fn invalidate(&mut self) -> Result<()> {
        for p in &mut self.slots {
            p.invalidate();
        }
        self.refresh(true, false)
    }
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
