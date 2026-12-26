//! Los widgets en marcha y las fuentes de datos que comparten.
//!
//! Cada fuente usada se convierte en un «hueco» compartido: todos los widgets
//! que piden `time` con el mismo intervalo leen el mismo proveedor, y todos
//! los que piden `system` leen una única instancia (al intervalo más corto que
//! pidan). Un solo planificador lleva los vencimientos de los huecos y arma un
//! único temporizador en la ventana anfitriona.

use serde_json::{Map, Value, json};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL, MONITOR_DEFAULTTOPRIMARY,
    MONITORINFO, MonitorFromPoint, MonitorFromRect, MonitorFromWindow,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::{
    HPOWERNOTIFY, RegisterPowerSettingNotification, UnregisterPowerSettingNotification,
};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::SystemServices::GUID_CONSOLE_DISPLAY_STATE;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

use crate::apps::Launch;
use crate::backdrop::{self, Backdrop};
use crate::desk::{self, Face, Fade, Placement};
use crate::desks;
use crate::library::{self, Entry};
use crate::media::MediaProvider;
use crate::net::{self, HttpProvider};
use crate::note;
use crate::place;
use crate::sched::Scheduler;
use crate::search::{Event, Look, Outcome, Search};
use crate::settings::{self, Val};
use crate::sys::SystemProvider;
use crate::time::TimeProvider;
use crate::view::{Gfx, View};
use crate::widget::{self, Hotkey, HttpSpec, Node, Num, Provider, Seg, Style, Widget};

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

/// Modo juego: la ventana activa ocupa su monitor entero (un juego, un vídeo
/// o una presentación a pantalla completa). Mientras dura, los atajos se
/// sueltan: las teclas llegan a esa aplicación y el buscador no se abre.
static GAME: AtomicBool = AtomicBool::new(false);
/// Aviso del cambio de ventana activa a la anfitriona: mirar si entra o sale
/// del modo juego.
pub const GAME_MSG: u32 = WM_APP + 7;
/// Vuelve a mirar la ventana activa. Muchas aplicaciones (y juegos) pasan a
/// pantalla completa un momento después de activarse, o con Alt+Enter, sin
/// que Windows avise: tras cada cambio de ventana se mira `GAME_CHECKS`
/// veces más, y mientras dura el modo juego, cada `GAME_POLL_MS` para salir
/// de él (p. ej. al quitar la pantalla completa sin cambiar de ventana).
/// Nunca en reposo en el escritorio.
pub const GAME_TIMER_ID: usize = 5;
/// Imágenes animadas: el temporizador del siguiente fotograma (solo existe
/// mientras alguna se mueve; el 6 es de `update` y el 7, de `main`) y el
/// aviso de que pueden haber quedado a la vista.
pub const ANIM_TIMER_ID: usize = 8;
pub const ANIM_MSG: u32 = WM_APP + 12;
/// Lo que se espera tras un aviso (que termine la animación de la ventana),
/// cada cuánto se mira si algo las tapa, y cuántas veces se vuelve a mirar
/// antes de pararse.
const ANIM_WAKE_MS: u32 = 300;
const ANIM_LOOK_MS: u32 = 1000;
const ANIM_LOOKS: u8 = 3;
const GAME_CHECKS: u8 = 2;
const GAME_CHECK_MS: u32 = 2000;
const GAME_POLL_MS: u32 = 5000;

enum Running {
    Time(Box<TimeProvider>),
    System(Box<SystemProvider>),
    Http(Box<HttpProvider>),
    Media(Box<MediaProvider>),
}

impl Running {
    fn get(&self, field: usize) -> &str {
        match self {
            Self::Time(p) => p.get(field),
            Self::System(p) => p.get(field),
            Self::Http(p) => p.get(field),
            Self::Media(p) => p.get(field),
        }
    }
    fn num(&self, field: usize) -> f32 {
        match self {
            Self::Time(_) => f32::NAN, // `time` no tiene campos porcentuales
            Self::System(p) => p.num(field),
            Self::Http(p) => p.num(field),
            Self::Media(p) => p.num(field),
        }
    }
    /// El campo como número, para las condiciones de `color`: el valor
    /// porcentual si lo tiene y, si no, su texto leído como número (`—` o un
    /// texto que no es un número dan NaN).
    fn value(&self, field: usize) -> f32 {
        let n = self.num(field);
        if n.is_finite() {
            return n;
        }
        let s = self.get(field).trim();
        s.parse::<f32>()
            .or_else(|_| s.replace(',', ".").parse::<f32>())
            .unwrap_or(f32::NAN)
    }
    fn update(&mut self) -> (u64, u32) {
        match self {
            Self::Time(p) => p.update(),
            Self::System(p) => p.update(),
            Self::Http(p) => p.update(),
            Self::Media(p) => p.update(),
        }
    }
    fn invalidate(&mut self) {
        match self {
            Self::Time(p) => p.invalidate(),
            Self::System(p) => p.invalidate(),
            Self::Http(p) => p.invalidate(),
            Self::Media(p) => p.invalidate(),
        }
    }
}

/// Lo que hace el ratón sobre un widget, en píxeles de su ventana.
#[derive(Clone, Copy)]
pub enum Pointer {
    Move(i32, i32),
    Down(i32, i32),
    Up(i32, i32),
    /// Salió de la ventana.
    Leave,
    /// Otra ventana se quedó con el ratón a medio clic.
    Cancel,
}

/// Lo que el procedimiento de ventana hace después (fuera del préstamo de
/// la `App`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pointed {
    Nothing,
    /// El ratón entró en un botón: avisar cuando salga.
    Track,
    /// Empezó un clic en un botón: seguir el ratón hasta que lo suelte.
    Capture,
    /// El clic en un botón se convirtió en arrastre: mover el widget.
    Drag,
    /// Clic en una nota: abrirla para escribir.
    Note,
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
    /// El texto de su nota, o por qué no se puede leer (ver `note`).
    note: String,
    /// Tiene imágenes animadas y alguna está a la vista.
    playing: bool,
    win: Window,
}

/// Qué proveedor alimenta un hueco y a qué intervalo.
#[derive(Clone, Copy, Debug, PartialEq)]
struct SlotKey {
    provider: Provider,
    every_ms: u32,
    /// Con `http-json`, la clave de la fuente (`net::key`); con `time`, la de
    /// su zona horaria (`zone_key`; 0 con la hora local); si no, 0.
    key: u64,
}

/// Clave del hueco de `time` con la zona `id`: copias con la misma zona (y
/// el mismo intervalo) comparten proveedor.
fn zone_key(id: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::hash::DefaultHasher::new();
    id.hash(&mut h);
    h.finish() | 1 // nunca 0, que es la hora local
}

/// Widget con atajo: uno de acción (buscador), sin ventana hasta que se
/// pulsa, o uno de notas, que además está en el escritorio.
struct ActionItem {
    path: PathBuf,
    widget: Rc<Widget>,
    /// Su atajo: el que eligió el usuario (`atajos` de `escritorio.json`) o,
    /// si no, el del widget.
    keys: Hotkey,
    /// Está registrado (id = posición en `actions` + 1). No lo está si otra
    /// aplicación lo usa o en modo juego.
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
    /// Atajos elegidos por el usuario, por carpeta (ver `desk`).
    hotkeys: Map<String, Value>,
    /// Cambiar el fondo de una copia lo cambia en todas (ver `desk`).
    same_opacity: bool,
    /// El estilo del buscador (ver `search::Look`).
    search_look: Look,
    /// Escala de las posiciones de `desk` en memoria (la de la última carga).
    desk_scale: f32,
    /// Hay un fondo animado (el aviso de ventana activa lo vigila).
    live: bool,
    /// Comprobaciones del modo juego que quedan tras cambiar de ventana.
    game_checks: u8,
    /// La última nota que se abrió: la que abre el atajo.
    last_note: Option<u32>,
    /// El widget de acción abierto, si hay uno.
    search: Option<Search>,
    /// Comprobaciones de fondo animado que quedan tras cargar: al iniciar
    /// sesión, Wallpaper Engine y similares pueden arrancar después.
    live_checks: u8,
    /// Aviso de cambio de ventana activa, con un fondo animado o con atajos
    /// (modo juego). Ver `arm_hook`.
    foreground_hook: Option<HWINEVENTHOOK>,
    /// Las imágenes animadas se quedan quietas (`animaciones`).
    still: bool,
    /// Cuál de los escritorios guardados está puesto (ver `desks`).
    active: Option<String>,
    /// Widgets instalados que no están en este escritorio, y sus carpetas
    /// apartadas a propósito (`fuera`).
    off: Vec<(PathBuf, Rc<Widget>)>,
    parked: Vec<String>,
    /// Los números de las notas de los demás escritorios.
    kept_notes: Vec<u32>,
    /// Lo que hace falta mientras algún widget tenga una (ver `arm_anims`).
    anims: Option<AnimHooks>,
    /// Cuándo volver a mirar si algo las tapa, y cuántas veces más si nada
    /// se mueve.
    anim_look: u64,
    anim_looks: u8,
    screen_off: bool,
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

/// Avisos de Windows que despiertan a las imágenes animadas, además del de
/// ventana activa: se soltó una ventana arrastrada, y se apagó la pantalla.
struct AnimHooks {
    moved: HWINEVENTHOOK,
    screen: Option<HPOWERNOTIFY>,
}

impl Drop for AnimHooks {
    fn drop(&mut self) {
        unsafe {
            let _ = UnhookWinEvent(self.moved);
            if let Some(h) = self.screen.take() {
                let _ = UnregisterPowerSettingNotification(h);
            }
        }
    }
}

/// Ventanas que hay que destruir fuera del préstamo de la `App`
/// (`DestroyWindow` vuelve a entrar en el procedimiento de ventana).
pub struct Retired(
    #[allow(dead_code)] Vec<Window>,
    #[allow(dead_code)] Option<Search>,
);

impl App {
    /// Escala actual (1.0 = 96 ppp).
    pub fn scale(&self) -> f32 {
        self.gfx.scale()
    }

    /// Cambió la escala de la pantalla: sustituye fuentes y trazos por los
    /// de la escala nueva. El llamante recarga enseguida los widgets, que
    /// rehace las ventanas con ellos (sin repintar entre medias).
    pub fn set_gfx(&mut self, gfx: Gfx) {
        self.gfx = gfx;
    }

    pub fn new(host: HWND, gfx: Gfx) -> Self {
        let desk_scale = gfx.scale();
        Self {
            host,
            gfx,
            backdrop: None,
            items: Vec::new(),
            actions: Vec::new(),
            desk: Vec::new(),
            desk_path: None,
            hotkeys: Map::new(),
            same_opacity: false,
            search_look: Look::List,
            desk_scale,
            live: false,
            game_checks: 0,
            last_note: None,
            search: None,
            live_checks: 0,
            foreground_hook: None,
            still: false,
            active: None,
            off: Vec::new(),
            parked: Vec::new(),
            kept_notes: Vec::new(),
            anims: None,
            anim_look: 0,
            anim_looks: 0,
            screen_off: false,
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
        for mut i in std::mem::take(&mut self.items) {
            // Los fotogramas, ya: su memoria cuenta para los que se cargan.
            i.win.view.stop();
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
        old.append(&mut self.off);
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
                    errors.push(crate::tr!(
                        "{e}\n(the previous version is kept)",
                        "{e}\n(se mantiene la versión anterior)"
                    ));
                    w
                }
                (Err(e), None) => {
                    errors.push(e);
                    folders.push(folder(&path));
                    continue;
                }
            };
            if w.on_desktop() {
                folders.push(folder(&path));
            }
            widgets.push((path, w));
        }
        let saved = match &desk_path {
            Some(p) => desk::read(p).unwrap_or_else(|e| {
                errors.push(crate::tr!(
                    "{e}\n(widgets are placed as on first run)",
                    "{e}\n(los widgets se colocan como al principio)"
                ));
                None
            }),
            None => Some(desk::Saved {
                locked: locked(),
                copies: std::mem::take(&mut self.desk),
                hotkeys: std::mem::take(&mut self.hotkeys),
                scale: Some(self.desk_scale),
                no_updates: !crate::update::auto(),
                same_opacity: self.same_opacity,
                color: Some(crate::view::accent_rgb()),
                search_look: self.search_look,
                still: self.still,
                active: None,
                parked: std::mem::take(&mut self.parked),
                name: None,
            }),
        };
        // Posiciones guardadas con otra escala: se pasan a la de ahora solo en
        // memoria. El archivo se queda con la escala en que se colocaron (se
        // reescribe al cambiar algo), para que volver a ella las deje igual. A
        // un archivo de antes, sin `escala`, se le pone abajo.
        let mut saved = saved;
        let now_scale = self.gfx.scale();
        let no_scale = saved.as_mut().is_some_and(|s| {
            let before = s.scale;
            s.rescale(now_scale, |name, (x, y), k| {
                // Tamaño que tenía (con la escala guardada) y el monitor en que
                // estaba: el monitor entero, no la zona de trabajo, porque un
                // widget puede estar debajo de la barra de tareas.
                let (w, h) =
                    widgets
                        .iter()
                        .find(|(p, _)| folder(p) == name)
                        .map_or((0, 0), |(_, w)| {
                            let old = now_scale / k;
                            ((w.w * old).round() as i32, (w.h * old).round() as i32)
                        });
                let center = POINT {
                    x: x + w / 2,
                    y: y + h / 2,
                };
                let mut mi = MONITORINFO {
                    cbSize: size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                let mon = unsafe { MonitorFromPoint(center, MONITOR_DEFAULTTONEAREST) };
                if !unsafe { GetMonitorInfoW(mon, &mut mi) }.as_bool() {
                    return ((x as f32 * k).round() as i32, (y as f32 * k).round() as i32);
                }
                let r = mi.rcMonitor;
                (
                    desk::rescale_axis(x, w, k, r.left, r.right),
                    desk::rescale_axis(y, h, k, r.top, r.bottom),
                )
            });
            before.is_none()
        });
        self.desk_scale = now_scale;
        self.hotkeys = saved
            .as_ref()
            .map(|s| s.hotkeys.clone())
            .unwrap_or_default();

        let others = desk_path
            .as_deref()
            .and_then(Path::parent)
            .map(|d| desks::list(&desks::dir(d)))
            .unwrap_or_default();
        let away = saved
            .as_ref()
            .map(|s| desks::away(s, &others))
            .unwrap_or_default();
        // Uno con nota y atajo está en las dos listas.
        let actions: Vec<_> = widgets
            .iter()
            .filter(|(p, w)| w.action.is_some() && !away.contains(&folder(p)))
            .cloned()
            .collect();
        widgets.retain(|(_, w)| w.on_desktop());
        // Con un juego delante (p. ej. al recargar mientras se juega), los
        // atajos se registran al salir de él.
        GAME.store(
            is_fullscreen(unsafe { GetForegroundWindow() }),
            Ordering::Relaxed,
        );
        let game = GAME.load(Ordering::Relaxed);
        for (path, widget) in actions {
            let id = self.actions.len() as i32 + 1;
            let keys = self.keys_for(&path, &widget);
            let hotkey = !game
                && match register_hotkey(self.host, id, keys) {
                    Ok(()) => true,
                    Err(e) => {
                        notices.push(format!("{}:\n{e}", path.display()));
                        false
                    }
                };
            self.actions.push(ActionItem {
                path,
                widget,
                keys,
                hotkey,
            });
        }
        if game && !self.actions.is_empty() {
            // Para salir del modo juego aunque no se cambie de ventana.
            unsafe {
                SetTimer(Some(self.host), GAME_TIMER_ID, GAME_POLL_MS, None);
            }
        }

        self.active = saved.as_ref().and_then(|s| s.active.clone());
        self.parked = saved.as_ref().map_or(Vec::new(), |s| s.parked.clone());
        self.parked
            .retain(|p| folders.contains(p) && away.contains(p));
        self.kept_notes = desks::notes(self.active.as_deref(), &others);
        let names: Vec<&str> = folders
            .iter()
            .filter(|f| !away.contains(f))
            .map(String::as_str)
            .collect();
        self.desk = desk::plan(saved.as_ref().map(|s| &s.copies[..]), &names);
        self.off = widgets
            .iter()
            .filter(|(p, _)| away.contains(&folder(p)))
            .cloned()
            .collect();
        LOCKED.store(saved.as_ref().is_some_and(|s| s.locked), Ordering::Relaxed);
        crate::update::set_auto(!saved.as_ref().is_some_and(|s| s.no_updates));
        self.same_opacity = saved.as_ref().is_some_and(|s| s.same_opacity);
        self.search_look = saved.as_ref().map(|s| s.search_look).unwrap_or_default();
        self.still = saved.as_ref().is_some_and(|s| s.still);
        crate::image::ANIMATE.store(!self.still, Ordering::Relaxed);
        if self.same_opacity {
            desk::even_faces(&mut self.desk);
        }
        let notes_dir = desk_path.as_deref().and_then(Path::parent);
        number_notes(&mut self.desk, notes_dir, &self.kept_notes, |name| {
            widgets
                .iter()
                .any(|(p, w)| folder(p) == name && w.has_note())
        });
        crate::view::set_accent_rgb(
            saved
                .as_ref()
                .and_then(|s| s.color)
                .unwrap_or(crate::view::DEFAULT_ACCENT),
        );
        self.desk_path = desk_path;
        if no_scale || saved.as_ref().map(|s| &s.copies[..]) != Some(&self.desk[..]) {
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
        let taken: Vec<RECT> = placed
            .iter()
            .filter_map(|p| {
                let pos = p.4?;
                Some(RECT {
                    left: pos.x,
                    top: pos.y,
                    right: pos.x + p.3.cx,
                    bottom: pos.y + p.3.cy,
                })
            })
            .collect();
        let mut stacked = self.stack(&free, &taken).into_iter();
        for (copy, path, widget, size, pos) in placed {
            let pos = pos.or_else(|| stacked.next()).unwrap_or_default();
            match self.create_window(widget, size, pos, self.desk[copy].face) {
                Ok(win) => self.items.push(Instance {
                    path: path.clone(),
                    widget: widget.clone(),
                    copy,
                    slot_of: Vec::new(),
                    vals: settings::values(&widget.settings, &self.desk[copy].settings),
                    note: self.note_text(copy),
                    playing: false,
                    win,
                }),
                Err(e) => errors.push(crate::tr!(
                    "{}:\nWindows error: {e}",
                    "{}:\nError de Windows: {e}",
                    path.display()
                )),
            }
        }

        self.start_sources();
        if let Err(e) = self.refresh(true, true) {
            errors.push(crate::tr!(
                "Windows error while drawing: {e}",
                "Error de Windows al dibujar: {e}"
            ));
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
        self.wake_anims();
        (errors, notices, Retired(retired, self.search.take()))
    }

    /// Crea la ventana (aún oculta) y su vista.
    fn create_window(&self, widget: &Widget, size: SIZE, pos: POINT, face: Face) -> Result<Window> {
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
            match View::new(
                &self.gfx,
                hwnd,
                widget,
                size,
                pos,
                self.backdrop.as_ref(),
                face,
            ) {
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
                    let key = match (s.provider, spec) {
                        (Provider::HttpJson, None) => return None,
                        (Provider::Time, _) => s
                            .zone
                            .and_then(|z| item.vals.get(z)?.zone())
                            .map_or(0, |z| zone_key(&z.id)),
                        (_, spec) => spec.as_ref().map_or(0, net::key),
                    };
                    s.used
                        .then(|| slot_for(&mut keys, s.provider, s.every_ms, key))
                })
                .collect();
            http_of.push(specs);
        }
        let items = &self.items;
        let host = self.host;
        self.slots = keys
            .iter()
            .enumerate()
            .map(|(slot, k)| match k.provider {
                Provider::Time => {
                    // La zona de la primera copia de este hueco (todas las
                    // del hueco tienen la misma).
                    let zone = (k.key != 0)
                        .then(|| {
                            items.iter().find_map(|it| {
                                let i = it.slot_of.iter().position(|s| *s == Some(slot))?;
                                let z = it.widget.sources[i].zone?;
                                it.vals.get(z)?.zone().map(|z| z.id.clone())
                            })
                        })
                        .flatten();
                    Running::Time(Box::new(TimeProvider::new(k.every_ms, zone.as_deref())))
                }
                Provider::System => {
                    // Los campos que usa alguna copia de este hueco.
                    let wanted = items
                        .iter()
                        .flat_map(|it| {
                            it.slot_of
                                .iter()
                                .zip(&it.widget.sources)
                                .filter(|(s, _)| **s == Some(slot))
                                .map(|(_, src)| src.fields)
                        })
                        .fold(0, |a, b| a | b);
                    Running::System(Box::new(SystemProvider::new(k.every_ms, wanted)))
                }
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
                Provider::Media => Running::Media(Box::new(MediaProvider::new(host))),
                Provider::Apps => unreachable!("apps en un widget de escritorio"),
            })
            .collect();
        let http: Vec<u64> = keys
            .iter()
            .filter(|k| k.provider == Provider::HttpJson)
            .map(|k| k.key)
            .collect();
        net::prune_cache(&http);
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
        // Las gráficas añaden un punto en cada lectura, aunque no cambie nada.
        let ticked = || {
            !self.due.is_empty()
                && self.items.iter().any(|it| {
                    it.widget
                        .nodes
                        .iter()
                        .any(|n| matches!(n, Node::Sparkline { .. }))
                })
        };
        if full || self.masks.iter().any(|&m| m != 0) || ticked() {
            for k in 0..self.items.len() {
                if let Err(e) = self.update_item(k, full) {
                    res = Err(e);
                }
            }
        }
        self.arm_anims();
        // Fuera de aquí no hay lecturas nuevas: los demás repintados no
        // añaden puntos a las gráficas.
        self.due.clear();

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

    /// Pone o quita los avisos que necesitan las imágenes animadas, según haya
    /// alguna (una ruta con campos puede cambiar de una quieta a una animada).
    fn arm_anims(&mut self) {
        let any = self.items.iter().any(|i| i.win.view.animated());
        if any == self.anims.is_some() {
            return;
        }
        self.anims = any.then(|| unsafe {
            FOREGROUND_HOST.store(self.host.0 as isize, Ordering::Relaxed);
            AnimHooks {
                moved: SetWinEventHook(
                    EVENT_SYSTEM_MOVESIZEEND,
                    EVENT_SYSTEM_MOVESIZEEND,
                    None,
                    Some(window_moved),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                ),
                screen: RegisterPowerSettingNotification(
                    HANDLE(self.host.0),
                    &GUID_CONSOLE_DISPLAY_STATE,
                    DEVICE_NOTIFY_WINDOW_HANDLE,
                )
                .ok(),
            }
        });
        self.screen_off = false;
        self.arm_hook();
        self.wake_anims();
    }

    /// Las imágenes animadas pueden haber quedado a la vista: se mira dentro
    /// de un momento.
    pub fn wake_anims(&mut self) {
        if self.anims.is_none() || self.screen_off {
            return;
        }
        self.anim_look = 0;
        self.anim_looks = ANIM_LOOKS;
        // Las que ya se mueven no esperan.
        if !self.items.iter().any(|i| i.playing) {
            unsafe {
                SetTimer(Some(self.host), ANIM_TIMER_ID, ANIM_WAKE_MS, None);
            }
        }
    }

    /// La pantalla se apagó o se encendió.
    pub fn screen(&mut self, on: bool) {
        self.screen_off = !on;
        self.wake_anims();
    }

    /// Avanza las imágenes animadas que se ven y arma el temporizador para el
    /// siguiente fotograma. Si algo las tapa todas, no se arma: el proceso
    /// duerme hasta el próximo aviso (ver `wake_anims`).
    pub fn animate(&mut self) -> Result<()> {
        let now = unsafe { GetTickCount64() };
        if now >= self.anim_look {
            self.anim_look = now + u64::from(ANIM_LOOK_MS);
            self.anim_looks = self.anim_looks.saturating_sub(1);
            let ours: Vec<HWND> = self.items.iter().map(|i| i.win.hwnd).collect();
            for item in &mut self.items {
                item.playing = !self.screen_off
                    && item
                        .win
                        .view
                        .moving()
                        .any(|r| backdrop::shows(item.win.hwnd, &ours, r));
            }
        }
        let mut res = Ok(());
        let mut next: Option<u64> = None;
        for item in self.items.iter_mut().filter(|i| i.playing) {
            self.changed.clear();
            let view = &mut item.win.view;
            if let Some(due) = view.step(now, &mut self.changed) {
                next = Some(next.map_or(due, |n| n.min(due)));
            }
            if !self.changed.is_empty()
                && let Err(e) = view.advance(&self.gfx, &item.widget, &self.changed)
            {
                res = Err(e);
            }
        }
        if next.is_none() && self.anim_looks > 0 && self.anims.is_some() && !self.screen_off {
            next = Some(self.anim_look);
        }
        unsafe {
            match next {
                Some(due) => {
                    let ms = due.saturating_sub(now).clamp(10, 60_000) as u32;
                    SetTimer(Some(self.host), ANIM_TIMER_ID, ms, None);
                }
                None => {
                    let _ = KillTimer(Some(self.host), ANIM_TIMER_ID);
                }
            }
        }
        res
    }

    /// Las imágenes animadas se mueven o se quedan quietas. Hay que recargar:
    /// quietas, sus fotogramas no se guardan.
    pub fn set_still(&mut self, still: bool) {
        self.still = still;
        self.save_desk();
    }

    fn update_item(&mut self, k: usize, full: bool) -> Result<()> {
        let Self {
            gfx,
            items,
            slots,
            masks,
            due,
            changed,
            buf,
            ..
        } = self;
        let Instance {
            path,
            widget,
            slot_of,
            vals,
            note,
            win,
            ..
        } = &mut items[k];
        let dir = path.parent().unwrap_or(Path::new("."));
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
        let any = |n: Num| match n {
            Num::Const(v) => v,
            Num::Var { src, field } => slot_of[src].map_or(f32::NAN, |s| slots[s].value(field)),
        };

        changed.clear();
        for (i, node) in widget.nodes.iter().enumerate() {
            let mut ch = false;
            match node {
                Node::Column(_)
                | Node::Scroll { .. }
                | Node::Row(_)
                | Node::Grid { .. }
                | Node::Free { .. }
                | Node::Divider
                | Node::Input { .. }
                | Node::List { .. } => {}
                Node::Note { placeholder, h } => {
                    if full {
                        ch = win.view.set_note(gfx, i, note, placeholder, *h)?;
                    }
                }
                Node::Sparkline {
                    src, field, points, ..
                } => {
                    if let Some(s) = slot_of[*src]
                        && due.contains(&s)
                    {
                        ch = win.view.push_point(i, slots[s].num(*field), *points);
                    }
                }
                Node::Calendar { src } => {
                    let slot = slot_of[*src];
                    if full || slot.is_some_and(|s| masks[s] & crate::time::DATE_FIELDS != 0) {
                        let date = slot.and_then(|s| {
                            let part = |f: usize| {
                                let v = slots[s].value(f);
                                (v.is_finite() && v >= 1.0).then_some(v as u16)
                            };
                            Some((
                                part(crate::time::YEAR)?,
                                u8::try_from(part(crate::time::MONTH)?).ok()?,
                                u8::try_from(part(crate::time::DAY)?).ok()?,
                            ))
                        });
                        ch = win.view.set_calendar(i, date);
                    }
                }
                Node::Image { src, w, h, crop } => {
                    if full || tpl_touched(src) {
                        fill(buf, src);
                        // Una ruta que no cumple las reglas (p. ej. un campo
                        // de internet con «..») no se lee: hueco vacío.
                        let file = crate::widget::valid_asset(buf).then(|| dir.join(&*buf));
                        ch = win.view.set_image(gfx, i, file.as_deref(), (*w, *h), *crop);
                    }
                }
                Node::Button {
                    icon,
                    act,
                    src,
                    size,
                } => {
                    if full || tpl_touched(icon) {
                        fill(buf, icon);
                        let file = crate::widget::valid_asset(buf).then(|| dir.join(&*buf));
                        ch = win.view.set_icon(gfx, i, file.as_deref(), *size);
                    }
                    if full || touched(*src, crate::media::CONTROLS) {
                        let on = slot_of[*src]
                            .is_some_and(|s| matches!(&slots[s], Running::Media(p) if p.can(*act)));
                        ch |= win.view.set_enabled(i, on);
                    }
                }
                Node::Text { tpl, style, .. } => {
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
            let paint = &widget.paints[i];
            match paint.from {
                Some(from) if full || num_touched(from) => {
                    ch |= win.view.set_ink(i, paint.eval(any(from)));
                }
                None if full => ch |= win.view.set_ink(i, paint.base),
                _ => {}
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

    /// Hay un botón que se puede pulsar en ese punto de la ventana.
    pub fn on_button(&self, hwnd: HWND, x: i32, y: i32) -> bool {
        self.items
            .iter()
            .find(|i| i.win.hwnd == hwnd)
            .is_some_and(|i| i.win.view.button_at(&i.widget, x, y).is_some())
    }

    /// La rueda, en un punto de la ventana: `dy` píxeles hacia abajo. Solo
    /// repinta si algo se movió. `false`: ahí no hay nada que recorrer.
    pub fn wheel(&mut self, hwnd: HWND, x: i32, y: i32, dy: f32) -> bool {
        let Some(item) = self.items.iter_mut().find(|i| i.win.hwnd == hwnd) else {
            return false;
        };
        let view = &mut item.win.view;
        let Some(i) = view.scroll_at(&item.widget, x, y) else {
            return false;
        };
        if view.scroll_by(i, dy) {
            let res = view.update(&self.gfx, &item.widget, &[i], false);
            debug_assert!(res.is_ok(), "{res:?}");
        }
        true
    }

    /// El ratón sobre los botones de un widget: repinta el que cambia de
    /// aspecto y, al soltar un clic sobre el mismo botón en que empezó, envía
    /// su orden. Si el clic se mueve unos píxeles, es un arrastre del widget
    /// (salvo con «Bloquear posición»).
    pub fn pointer(&mut self, hwnd: HWND, p: Pointer) -> Pointed {
        let Some(item) = self.items.iter_mut().find(|i| i.win.hwnd == hwnd) else {
            return Pointed::Nothing;
        };
        let view = &mut item.win.view;
        let (was, pressed) = (view.hover(), view.pressed());
        let mut out = Pointed::Nothing;
        let mut act = None;
        let (hover, pressed) = match p {
            Pointer::Move(x, y) => {
                let hit = view.button_at(&item.widget, x, y);
                match pressed {
                    Some((_, x0, y0)) if !locked() && is_drag(x - x0, y - y0) => {
                        out = Pointed::Drag;
                        (None, None)
                    }
                    _ => {
                        if hit.is_some() && was.is_none() {
                            out = Pointed::Track;
                        }
                        (hit, pressed)
                    }
                }
            }
            Pointer::Down(x, y) => {
                let hit = view.button_at(&item.widget, x, y);
                if hit.is_some() {
                    out = Pointed::Capture;
                }
                (hit, hit.map(|i| (i, x, y)))
            }
            Pointer::Up(x, y) => {
                let hit = view.button_at(&item.widget, x, y);
                act = pressed.map(|p| p.0).filter(|&i| hit == Some(i));
                (hit, None)
            }
            Pointer::Leave => (None, pressed),
            Pointer::Cancel => (was, None),
        };
        let changed = view.set_pointer(hover, pressed);
        if !changed.is_empty() {
            let res = view.update(&self.gfx, &item.widget, &changed, false);
            debug_assert!(res.is_ok(), "{res:?}");
        }
        if let Some(i) = act
            && matches!(item.widget.nodes[i], Node::Note { .. })
        {
            return Pointed::Note;
        }
        if let Some(i) = act
            && let Node::Button { act, src, .. } = &item.widget.nodes[i]
            && let Some(s) = item.slot_of[*src]
            && let Running::Media(m) = &self.slots[s]
        {
            m.send(*act);
        }
        out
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
    fn stack(&self, sizes: &[SIZE], taken: &[RECT]) -> Vec<POINT> {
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
        library::stack(sizes, work, px(MARGIN), px(GAP), taken)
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
        // Las copias colocadas a mano, para no pisarlas.
        let taken: Vec<RECT> = (0..self.items.len())
            .filter(|k| !free.contains(k))
            .map(|k| item_rect(&self.items[k]))
            .collect();
        for (k, pos) in free.into_iter().zip(self.stack(&sizes, &taken)) {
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

    /// El lugar elegido en el proceso hijo `--pick-place` (ver `place`).
    /// `true` si cambió algo (guardado; falta recargar).
    pub fn set_place(&mut self, p: &place::Picked) -> bool {
        self.set_setting(p.copy, &p.widget, &p.setting, &p.place)
    }

    /// Cambia el ajuste `setting` de la copia `copy`, si sigue siendo del
    /// widget de la carpeta `widget` y `value` encaja con la declaración (un
    /// lugar, o el id de una opción). `true` si cambió algo (guardado; falta
    /// recargar).
    pub fn set_setting(&mut self, copy: usize, widget: &str, setting: &str, value: &Value) -> bool {
        let Some(item) = self.item_of(copy, widget) else {
            return false;
        };
        let w = &item.widget;
        let Some(i) = w.settings.iter().position(|s| s.name == setting) else {
            return false;
        };
        match w.settings[i].parse_val(value) {
            Some(v) if v != item.vals[i] => {
                let mut vals = item.vals.clone();
                vals[i] = v;
                self.desk[copy].settings = settings::to_map(&w.settings, &vals);
                self.save_desk();
                true
            }
            _ => false,
        }
    }

    /// Orden de Studio: cuánto se ve el panel de la copia `copy` (0–100). Con
    /// `all`, o con «Sincronizar» encendido, de todas las copias.
    pub fn set_opacity(&mut self, copy: usize, widget: &str, value: u8, all: bool) {
        let value = value.min(desk::OPAQUE);
        self.set_face(copy, widget, all, |f| f.opacity = value);
    }

    /// Orden de Studio: el cristal, claro u oscuro. Como
    /// [`Self::set_opacity`].
    pub fn set_tone(&mut self, copy: usize, widget: &str, light: bool, all: bool) {
        self.set_face(copy, widget, all, |f| f.set_glass(light));
    }

    /// Orden de Studio: un color liso (0xRRGGBB) en vez del cristal, o el
    /// degradado que empieza en él. Como [`Self::set_opacity`].
    pub fn set_panel(
        &mut self,
        copy: usize,
        widget: &str,
        rgb: u32,
        fade: Option<Fade>,
        all: bool,
    ) {
        self.set_face(copy, widget, all, |f| f.set_solid(rgb, fade));
    }

    /// Cambia el aspecto del panel de una copia, o de todas. Repinta y
    /// guarda; sin recargar.
    fn set_face(&mut self, copy: usize, widget: &str, all: bool, change: impl Fn(&mut Face)) {
        if self.item_of(copy, widget).is_none() {
            return;
        }
        let every = all || self.same_opacity;
        let mut changed = false;
        for (c, p) in self.desk.iter_mut().enumerate() {
            if every || c == copy {
                let before = p.face;
                change(&mut p.face);
                changed |= p.face != before;
            }
        }
        for k in 0..self.items.len() {
            let item = &mut self.items[k];
            let face = self.desk[item.copy].face;
            if item.win.view.set_face(face, self.backdrop.as_ref()) {
                let _ = self.update_item(k, true);
            }
        }
        if changed {
            self.save_desk();
        }
    }

    /// Orden de Studio: el color de Harusaka (0xRRGGBB). Repinta todos los
    /// widgets y guarda; el buscador lo toma al abrirse.
    pub fn set_color(&mut self, rgb: u32) {
        if rgb == crate::view::accent_rgb() {
            return;
        }
        crate::view::set_accent_rgb(rgb);
        for k in 0..self.items.len() {
            self.items[k].win.view.refresh_accent();
            let _ = self.update_item(k, true);
        }
        self.save_desk();
    }

    /// Orden de Studio: el estilo del buscador. Vale desde la próxima vez que
    /// se abra; mientras, un hijo prepara sus iconos.
    pub fn set_search_look(&mut self, look: Look) {
        if look == self.search_look {
            return;
        }
        self.search_look = look;
        crate::apps::prepare_icons(&crate::search::icon_sizes(look, self.gfx.scale()));
        self.save_desk();
    }

    /// Orden de Studio: «Sincronizar» el fondo y el tono. Al encenderlo, todas
    /// las copias toman los de la copia `copy`, la que se está viendo.
    pub fn set_same_opacity(&mut self, on: bool, copy: usize, widget: &str) {
        self.same_opacity = on;
        match self.desk.get(copy).filter(|_| on) {
            Some(p) if p.widget == widget => {
                let face = p.face;
                self.set_face(copy, widget, true, |f| *f = face);
            }
            _ => {}
        }
        self.save_desk();
    }

    /// La ventana de la copia `copy`, si sigue siendo del widget de la
    /// carpeta `widget`.
    fn item_of(&self, copy: usize, widget: &str) -> Option<&Instance> {
        if self.desk.get(copy).is_none_or(|c| c.widget != widget) {
            return None;
        }
        self.items.iter().find(|i| i.copy == copy)
    }

    /// Orden de Studio (ver `studio`): añadir una copia del widget de la
    /// carpeta `widget` (junto a `copy`, o a la última).
    pub fn studio_add(&mut self, widget: &str, copy: Option<usize>) -> CopyAction {
        // Uno que no estaba en este escritorio: con su primera copia.
        if self.off.iter().any(|(p, _)| folder(p) == widget) {
            if self.desk.len() >= library::MAX_WIDGETS {
                return CopyAction::None;
            }
            self.parked.retain(|p| p != widget);
            self.desk.push(Placement {
                widget: widget.to_owned(),
                pos: None,
                settings: Map::new(),
                face: Face::default(),
                note: None,
            });
            self.save_desk();
            return CopyAction::Reload;
        }
        let next_to = copy
            .filter(|&c| self.desk.get(c).is_some_and(|p| p.widget == widget))
            .or_else(|| self.desk.iter().rposition(|p| p.widget == widget));
        match next_to {
            Some(c) => self.copy_command(CMD_ADD_COPY, c),
            None => CopyAction::None,
        }
    }

    /// Orden de Studio: quitar la copia `copy`. Si es la última, el widget
    /// queda instalado, apartado de este escritorio (y su nota, guardada).
    pub fn studio_remove(&mut self, copy: usize, widget: &str) -> CopyAction {
        if self.item_of(copy, widget).is_none() {
            return CopyAction::None;
        }
        if self.desk.iter().filter(|c| c.widget == widget).count() == 1 {
            if self.desk_path.is_none() {
                return CopyAction::None;
            }
            self.desk.remove(copy);
            self.parked.push(widget.to_owned());
            self.save_desk();
            return CopyAction::Reload;
        }
        self.copy_command(CMD_REMOVE_COPY, copy)
    }

    /// Orden de Studio: mover la copia `copy` a `(x, y)` (salvo con las
    /// posiciones bloqueadas, o si no se vería en ningún monitor).
    pub fn studio_move(&mut self, copy: usize, widget: &str, x: i32, y: i32) -> Result<()> {
        if locked() {
            return Ok(());
        }
        let Some(item) = self.item_of(copy, widget) else {
            return Ok(());
        };
        let hwnd = item.win.hwnd;
        let mut r = RECT::default();
        unsafe { GetWindowRect(hwnd, &mut r)? };
        let size = SIZE {
            cx: r.right - r.left,
            cy: r.bottom - r.top,
        };
        if !on_screen(POINT { x, y }, size) {
            return Ok(());
        }
        unsafe {
            SetWindowPos(
                hwnd,
                None,
                x,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            )?;
        }
        self.moved(hwnd)
    }

    /// La carpeta de los escritorios guardados (no con un solo widget).
    fn desks_dir(&self) -> Option<PathBuf> {
        Some(desks::dir(self.desk_path.as_deref()?.parent()?))
    }

    /// Escribe el escritorio tal como está en el archivo `id`.
    fn desk_store(&self, dir: &Path, id: &str, name: &str) -> std::io::Result<()> {
        desks::write(
            dir,
            id,
            name,
            &self.desk,
            self.desk_scale,
            crate::view::accent_rgb(),
            self.same_opacity,
        )
    }

    /// Pone al día el archivo del escritorio puesto, antes de dejarlo. Si no
    /// tenía (el primero), lo crea. `None` si no se pudo: entonces no se deja,
    /// para no perderlo.
    fn desk_keep(&mut self, dir: &Path) -> Option<String> {
        let known = self
            .active
            .as_deref()
            .and_then(|id| Some((id.to_owned(), desks::read(dir, id)?.name)));
        let (id, name) = match known {
            Some(k) => k,
            None if desks::list(dir).len() < desks::MAX_DESKS => (
                desks::new_id(dir),
                crate::lang::t("My desktop", "Mi escritorio").to_owned(),
            ),
            None => return None,
        };
        self.desk_store(dir, &id, &name).ok()?;
        self.active = Some(id.clone());
        Some(id)
    }

    /// Orden de Studio: guardar cómo está el escritorio como uno nuevo. El que
    /// estaba puesto se queda igual que hasta ahora.
    pub fn desk_save(&mut self, name: &str) -> CopyAction {
        let Some(dir) = self.desks_dir() else {
            return CopyAction::None;
        };
        if desks::list(&dir).len() >= desks::MAX_DESKS {
            return CopyAction::None;
        }
        if self.desk_keep(&dir).is_none() || desks::list(&dir).len() >= desks::MAX_DESKS {
            return CopyAction::None;
        }
        let id = desks::new_id(&dir);
        if self.desk_store(&dir, &id, name).is_ok() {
            let old = self.active.replace(id.clone());
            self.save_desk();
            if let Some(old) = old {
                crate::share::spawn_wallpaper(&old, None);
            }
        }
        CopyAction::Reload
    }

    /// Orden de Studio: poner el escritorio guardado `id`. El de ahora se
    /// guarda antes.
    pub fn desk_use(&mut self, id: &str) -> CopyAction {
        let Some(dir) = self.desks_dir() else {
            return CopyAction::None;
        };
        if self.active.as_deref() == Some(id) {
            return CopyAction::None;
        }
        let Some(next) = desks::read(&dir, id) else {
            return CopyAction::None;
        };
        let Some(old) = self.desk_keep(&dir) else {
            return CopyAction::None;
        };
        // Lo instalado que no usa se queda fuera, no se añade solo.
        let mut installed: Vec<String> = self.desk.iter().map(|c| c.widget.clone()).collect();
        installed.extend(self.off.iter().map(|(p, _)| folder(p)));
        installed.retain(|w| !next.saved.copies.iter().any(|c| c.widget == *w));
        installed.sort();
        installed.dedup();
        self.parked = installed;
        self.desk = next.saved.copies;
        self.desk_scale = next.saved.scale.unwrap_or(self.desk_scale);
        self.same_opacity = next.saved.same_opacity;
        if let Some(rgb) = next.saved.color {
            crate::view::set_accent_rgb(rgb);
        }
        self.active = Some(next.id);
        self.save_desk();
        crate::share::spawn_wallpaper(&old, Some(id));
        CopyAction::Reload
    }

    pub fn desk_rename(&mut self, id: &str, name: &str) {
        if let Some(dir) = self.desks_dir() {
            desks::rename(&dir, id, name);
        }
    }

    /// Orden de Studio: borrar un escritorio guardado que no está puesto. Los
    /// widgets que solo usaba él siguen instalados.
    pub fn desk_remove(&mut self, id: &str) {
        let Some(dir) = self.desks_dir() else {
            return;
        };
        if self.active.as_deref() == Some(id) {
            return;
        }
        for (p, _) in &self.off {
            let name = folder(p);
            if !self.parked.contains(&name) {
                self.parked.push(name);
            }
        }
        // Antes de borrarlo: sin él, esos widgets parecerían recién instalados.
        self.save_desk();
        desks::remove(&dir, id);
        self.kept_notes = desks::notes(self.active.as_deref(), &desks::list(&dir));
    }

    /// Los escritorios guardados, para Studio.
    fn desks_json(&self) -> Vec<Value> {
        let list = self.desks_dir().map(|d| desks::list(&d));
        list.unwrap_or_default()
            .into_iter()
            .map(|d| {
                let s = d.saved;
                let scale = s.scale.unwrap_or(1.0);
                let doc = desk::doc(&s.copies, &Map::new(), scale, Default::default());
                json!({
                    "id": d.id,
                    "name": d.name,
                    "active": self.active.as_ref() == Some(&d.id),
                    "color": s.color.map(desk::color_text),
                    "scale": scale,
                    "copies": doc["copias"],
                })
            })
            .collect()
    }

    /// Los widgets de escritorio instalados, estén o no en este escritorio.
    fn installed(&self) -> impl Iterator<Item = (&PathBuf, &Rc<Widget>)> {
        let here = self.items.iter().map(|i| (&i.path, &i.widget));
        here.chain(self.off.iter().map(|(p, w)| (p, w)))
    }

    /// Cuántos widgets instalados tienen una versión más nueva en el catálogo
    /// (para el menú de la bandeja).
    pub fn widget_updates(&self) -> usize {
        let catalog = crate::update::widget_versions();
        if catalog.is_empty() {
            return 0;
        }
        let mut seen: Vec<&Path> = Vec::new();
        let desktop = self.installed();
        let actions = self.actions.iter().map(|a| (&a.path, &a.widget));
        desktop
            .chain(actions)
            .filter(|(path, w)| {
                if seen.contains(&path.as_path()) {
                    return false;
                }
                seen.push(path);
                crate::update::widget_newer(&catalog, &w.id, &w.version).is_some()
            })
            .count()
    }

    /// Orden de Studio: el widget de la carpeta `widget`, si se puede quitar
    /// (Studio ya pidió confirmación).
    pub fn studio_removable(&self, widget: &str) -> Option<Removable> {
        self.removable().into_iter().find(|r| {
            r.folder
                .file_name()
                .is_some_and(|n| n.to_string_lossy() == widget)
        })
    }

    /// El estado para Studio, en JSON: widgets (con sus ajustes declarados),
    /// copias (con su rectángulo en pantalla y sus valores) y la pantalla
    /// principal, para dibujar el escritorio en miniatura.
    pub fn studio_state(&self) -> String {
        let catalog = crate::update::widget_versions();
        let mut widgets: Vec<Value> = Vec::new();
        let mut seen: Vec<&Path> = Vec::new();
        let desktop = self.installed();
        let actions = self.actions.iter().map(|a| (&a.path, &a.widget));
        for (path, w) in desktop.chain(actions) {
            if seen.contains(&path.as_path()) {
                continue;
            }
            seen.push(path);
            let name = folder(path);
            let action = self.actions.iter().find(|a| a.path == *path);
            let every = w
                .sources
                .iter()
                .find(|s| s.provider == Provider::HttpJson)
                .map(|s| s.every_ms / 60_000);
            widgets.push(json!({
                "folder": name,
                "path": path.parent(),
                "name": w.name,
                "id": w.id,
                "version": w.version,
                // Versión más nueva en el catálogo, si la hay (ver `update`).
                "newer": crate::update::widget_newer(&catalog, &w.id, &w.version),
                "description": w.description,
                "author": w.author,
                "license": w.license,
                "homepage": w.homepage,
                "w": w.w,
                "h": w.h,
                "hotkey": action.map(|a| a.keys.text()),
                // Para Studio: si es el del widget, el del widget y si está
                // registrado (no lo está si otra aplicación lo usa).
                "hotkey_custom": action.is_some() && self.hotkeys.contains_key(&name),
                "hotkey_default": w.action.as_ref().map(|a| a.hotkey.text()),
                "hotkey_ok": action.map(|a| a.hotkey || GAME.load(Ordering::Relaxed)),
                // Está en el escritorio; los demás, solo con su atajo.
                "desktop": w.on_desktop(),
                "note": w.has_note(),
                "network": w.network,
                "every_min": every,
                "settings": w.settings.iter().map(settings::Setting::decl_json).collect::<Vec<_>>(),
                "copies": self.desk.iter().filter(|c| c.widget == name).count(),
                "removable": self.uninstall_folder(path).is_some(),
            }));
        }
        let mut copies: Vec<&Instance> = self.items.iter().collect();
        copies.sort_by_key(|i| i.copy);
        let copies: Vec<Value> = copies
            .iter()
            .map(|i| {
                let mut r = RECT::default();
                let _ = unsafe { GetWindowRect(i.win.hwnd, &mut r) };
                json!({
                    "copy": i.copy,
                    "widget": folder(&i.path),
                    "x": r.left,
                    "y": r.top,
                    "w": r.right - r.left,
                    "h": r.bottom - r.top,
                    "values": settings::to_map(&i.widget.settings, &i.vals),
                    "opacity": self.desk[i.copy].face.opacity,
                    "tone": desk::tone_name(self.desk[i.copy].face.light),
                    "panel": self.desk[i.copy].face.solid.map(desk::color_text),
                    "fade": self.desk[i.copy].face.fade.map(Fade::to_json),
                    // Con qué colores se pinta de verdad (ver `view::fade_ends`).
                    "ends": crate::view::panel_ends(self.desk[i.copy].face)
                        .map(|e| e.map(desk::color_text)),
                })
            })
            .collect();
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        unsafe {
            let primary = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
            let _ = GetMonitorInfoW(primary, &mut mi);
        }
        let rect = |r: RECT| json!({ "x": r.left, "y": r.top, "w": r.right - r.left, "h": r.bottom - r.top });
        json!({
            "version": env!("CARGO_PKG_VERSION"),
            "lang": crate::lang::get().code(),
            "dir": self.desk_path.as_deref().and_then(Path::parent),
            "locked": locked(),
            "same_opacity": self.same_opacity,
            "color": desk::color_text(crate::view::accent_rgb()),
            "search_look": self.search_look.name(),
            "animations": !self.still,
            "default_color": desk::color_text(crate::view::DEFAULT_ACCENT),
            "game": GAME.load(Ordering::Relaxed),
            "autostart": crate::autostart::enabled(),
            "update": crate::update::state(),
            "screen": rect(mi.rcMonitor),
            "work": rect(mi.rcWork),
            "scale": self.gfx.scale(),
            "desks": self.desks_json(),
            "widgets": widgets,
            "copies": copies,
        })
        .to_string()
    }

    /// Guarda las copias. Si no se puede escribir, lo cambiado vale hasta
    /// salir: no merece un aviso cada vez que se mueve un widget.
    fn save_desk(&self) {
        if let Some(p) = &self.desk_path {
            let prefs = desk::Prefs {
                locked: locked(),
                no_updates: !crate::update::auto(),
                same_opacity: self.same_opacity,
                color: crate::view::accent_rgb(),
                search_look: self.search_look,
                still: self.still,
            };
            let mut doc = desk::doc(&self.desk, &self.hotkeys, self.desk_scale, prefs);
            if let Some(id) = &self.active {
                doc["escritorio"] = json!(id);
            }
            if !self.parked.is_empty() {
                doc["fuera"] = json!(self.parked);
            }
            let _ = desk::write_doc(p, &doc);
        }
        crate::studio::notify();
    }

    /// Enciende o apaga la búsqueda diaria de versiones nuevas.
    pub fn set_auto_update(&mut self, on: bool) {
        crate::update::set_auto(on);
        self.save_desk();
    }

    pub fn host(&self) -> HWND {
        self.host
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
            face: self.desk[item.copy].face,
            same_face: self.same_opacity,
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
        let desktop = self.installed();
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
            notes: widget.has_note(),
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
            CMD_LIGHT | CMD_DARK => {
                self.set_tone(copy, &c.widget, cmd == CMD_LIGHT, false);
                return CopyAction::None;
            }
            CMD_COLOR | CMD_OPEN_STUDIO => {
                return CopyAction::Studio {
                    widget: c.widget,
                    copy,
                };
            }
            CMD_SAME_FACE => {
                self.set_same_opacity(!self.same_opacity, copy, &c.widget);
                return CopyAction::None;
            }
            cmd if (CMD_OPACITY..=CMD_OPACITY + u32::from(desk::OPAQUE)).contains(&cmd) => {
                self.set_opacity(copy, &c.widget, (cmd - CMD_OPACITY) as u8, false);
                return CopyAction::None;
            }
            CMD_ADD_COPY if self.desk.len() < library::MAX_WIDGETS => {
                // Junto a la original si se movió; si no, al final de la pila.
                // Con los mismos ajustes.
                let d = (COPY_OFFSET * self.gfx.scale()).round() as i32;
                // Otra copia de una nota es una nota nueva, en blanco.
                let note = match (c.note, self.notes_dir()) {
                    (Some(_), Some(dir)) => {
                        let mut used = self.note_ids();
                        used.extend(&self.kept_notes);
                        Some(note::fresh(dir, &used))
                    }
                    _ => None,
                };
                self.desk.insert(
                    copy + 1,
                    Placement {
                        widget: c.widget,
                        pos: c.pos.map(|(x, y)| (x + d, y + d)),
                        settings: c.settings,
                        face: c.face,
                        note,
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
                    // La zona se elige en Studio, con su buscador.
                    Some((Some(_), Some(Val::Zone(_)))) => CopyAction::Studio {
                        widget: c.widget,
                        copy,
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
                // Con texto, quitarla lo borra: se pregunta antes.
                if let Some(id) = c.note
                    // La de otro escritorio también se conserva.
                    && !self.kept_notes.contains(&id)
                    && let Some(i) = self.items.iter().find(|i| i.copy == copy)
                    && !i.note.trim().is_empty()
                {
                    return CopyAction::RemoveNote { copy, id };
                }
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

    /// Quita la copia `copy` con su nota `id` y el texto (el usuario ya lo
    /// confirmó). `Ok(false)` si mientras tanto dejó de ser esa.
    pub fn remove_note(&mut self, copy: usize, id: u32) -> std::io::Result<bool> {
        let Some(file) = self.notes_dir().map(|d| note::path(d, id)) else {
            return Ok(false);
        };
        if self.desk.get(copy).is_none_or(|c| c.note != Some(id)) {
            return Ok(false);
        }
        // Si otro escritorio la usa, el texto es también suyo.
        if !self.kept_notes.contains(&id) {
            note::remove(&file)?;
        }
        self.desk.remove(copy);
        self.save_desk();
        Ok(true)
    }

    /// La carpeta de las notas: la de widgets. Sin ella (un solo widget, para
    /// desarrollo), las notas se ven vacías y no se pueden escribir.
    fn notes_dir(&self) -> Option<&Path> {
        self.desk_path.as_deref()?.parent()
    }

    /// Los números de nota de las copias, en su orden.
    fn note_ids(&self) -> Vec<u32> {
        self.desk.iter().filter_map(|c| c.note).collect()
    }

    /// Lo que enseña la nota de la copia `copy`.
    fn note_text(&self, copy: usize) -> String {
        let id = self.desk.get(copy).and_then(|c| c.note);
        let Some((dir, id)) = self.notes_dir().zip(id) else {
            return String::new();
        };
        note::read(&note::path(dir, id)).unwrap_or_else(|e| {
            crate::tr!(
                "The note can’t be read: {e}",
                "No se puede leer la nota: {e}"
            )
        })
    }

    /// Se guardó la nota `id` (ver `note`): la vuelve a leer y la repinta.
    pub fn note_changed(&mut self, id: u32) -> Result<()> {
        for k in 0..self.items.len() {
            let copy = self.items[k].copy;
            if self.desk[copy].note == Some(id) {
                self.items[k].note = self.note_text(copy);
                self.update_item(k, true)?;
            }
        }
        Ok(())
    }

    /// Lo que hace falta para abrir una nota: la del widget de la ventana
    /// `over` o, sin él (con el atajo), la última que se abrió del widget en
    /// `path`, o la primera.
    fn note_editor(&mut self, over: Option<HWND>, path: &Path) -> Option<note::Open> {
        let dir = self.notes_dir()?.to_path_buf();
        // Solo las que están a la vista: su widget se pudo cargar.
        let mut shown: Vec<&Instance> = self
            .items
            .iter()
            .filter(|i| self.desk[i.copy].note.is_some() && i.widget.has_note())
            .collect();
        shown.sort_by_key(|i| i.copy);
        let id_of = |i: &Instance| self.desk[i.copy].note.unwrap_or_default();
        let at = match over {
            Some(h) => shown.iter().position(|i| i.win.hwnd == h)?,
            None => shown
                .iter()
                .position(|i| i.path == path && Some(id_of(i)) == self.last_note)
                .or_else(|| shown.iter().position(|i| i.path == path))?,
        };
        let open = note::Open {
            host: self.host,
            dir,
            all: shown
                .iter()
                .map(|i| (id_of(i), self.desk[i.copy].face))
                .collect(),
            at,
            over: over.map(|_| item_rect(shown[at])),
            scale: self.gfx.scale(),
        };
        self.last_note = Some(open.all[at].0);
        Some(open)
    }

    /// Clic en la nota del widget de la ventana `hwnd`.
    pub fn open_note(&mut self, hwnd: HWND) -> Option<note::Open> {
        self.note_editor(Some(hwnd), Path::new(""))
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
        // Los paneles sin cristal (color liso o sin fondo) no cambian: con un
        // fondo animado, esto pasa cada minuto.
        let mut res = Ok(());
        for k in 0..self.items.len() {
            let view = &mut self.items[k].win.view;
            if view.set_backdrop(self.backdrop.as_ref())
                && let Err(e) = self.update_item(k, true)
            {
                res = Err(e);
            }
        }
        res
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
        self.live = live;
        self.arm_hook();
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

    /// Pone o quita el aviso de cambio de ventana activa. Hace falta con un
    /// fondo animado (ver `arm_live`), con widgets de acción (modo juego) y con
    /// imágenes animadas.
    /// Windows solo avisa cuando el usuario cambia de ventana: en reposo no
    /// despierta.
    fn arm_hook(&mut self) {
        let game = !self.actions.is_empty();
        HOOK_LIVE.store(self.live, Ordering::Relaxed);
        HOOK_GAME.store(game, Ordering::Relaxed);
        HOOK_ANIM.store(self.anims.is_some(), Ordering::Relaxed);
        unsafe {
            match (
                self.live || game || self.anims.is_some(),
                self.foreground_hook,
            ) {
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
    }

    /// El atajo del widget de acción en `path`: el que eligió el usuario, si
    /// es válido, o el del widget.
    fn keys_for(&self, path: &Path, w: &Widget) -> Hotkey {
        let own = w.action.as_ref().map(|a| a.hotkey);
        self.hotkeys
            .get(&folder(path))
            .and_then(Value::as_str)
            .and_then(widget::parse_hotkey)
            .or(own)
            .unwrap_or(Hotkey {
                ctrl: false,
                alt: false,
                shift: false,
                win: false,
                vk: 0,
            })
    }

    /// Cambió la ventana activa (`changed`) o venció `GAME_TIMER_ID`: mira si
    /// la ventana activa está a pantalla completa, entra o sale del modo
    /// juego y arma la siguiente comprobación, si hace falta.
    pub fn check_game(&mut self, changed: bool) {
        if self.actions.is_empty() {
            return;
        }
        if changed {
            self.game_checks = GAME_CHECKS;
        }
        let full = is_fullscreen(unsafe { GetForegroundWindow() });
        self.set_game(full);
        let next = if full {
            Some(GAME_POLL_MS)
        } else if self.game_checks > 0 {
            self.game_checks -= 1;
            Some(GAME_CHECK_MS)
        } else {
            None
        };
        unsafe {
            match next {
                Some(ms) => {
                    SetTimer(Some(self.host), GAME_TIMER_ID, ms, None);
                }
                None => {
                    let _ = KillTimer(Some(self.host), GAME_TIMER_ID);
                }
            }
        }
    }

    /// Entra o sale del modo juego (ver [`GAME`]): suelta todos los atajos o
    /// los vuelve a registrar. Uno que mientras tanto ocupó otra aplicación
    /// se queda sin registrar, sin aviso (Studio lo enseña).
    fn set_game(&mut self, on: bool) {
        if GAME.swap(on, Ordering::Relaxed) == on {
            return;
        }
        for (k, a) in self.actions.iter_mut().enumerate() {
            let id = k as i32 + 1;
            if on && a.hotkey {
                unsafe {
                    let _ = UnregisterHotKey(Some(self.host), id);
                }
                a.hotkey = false;
            } else if !on && !a.hotkey {
                a.hotkey = register_hotkey(self.host, id, a.keys).is_ok();
            }
        }
        crate::studio::notify();
    }

    /// Cambia el atajo del widget de acción `widget` (carpeta) por `keys`
    /// (como en `action.hotkey`), o vuelve al del widget con `None`. Si otra
    /// aplicación ya lo usa, se queda el que había.
    pub fn set_hotkey(
        &mut self,
        widget: &str,
        keys: Option<&str>,
    ) -> std::result::Result<(), String> {
        let Some(k) = self.actions.iter().position(|a| folder(&a.path) == widget) else {
            return Ok(());
        };
        let own = self.actions[k].widget.action.as_ref().map(|a| a.hotkey);
        let new = match keys {
            Some(s) => widget::parse_hotkey(s).ok_or_else(|| {
                crate::tr!("“{s}” isn’t a valid shortcut: use Ctrl, Alt or Win with a key (Space, A–Z, 0–9, F1–F24).", "«{s}» no es un atajo válido: usa Ctrl, Alt o Win con una tecla (Espacio, A–Z, 0–9, F1–F24).")
            })?,
            None => own.ok_or(crate::lang::t("the widget has no shortcut of its own", "el widget no tiene atajo propio"))?,
        };
        if let Some(other) = self
            .actions
            .iter()
            .enumerate()
            .find(|(j, a)| *j != k && a.keys == new)
        {
            return Err(crate::tr!(
                "That shortcut is already used by “{}”.",
                "Ese atajo ya lo usa «{}».",
                other.1.widget.name
            ));
        }
        let id = k as i32 + 1;
        let a = &mut self.actions[k];
        let old = a.keys;
        if new != old && !GAME.load(Ordering::Relaxed) {
            if a.hotkey {
                unsafe {
                    let _ = UnregisterHotKey(Some(self.host), id);
                }
            }
            if let Err(e) = register_hotkey(self.host, id, new) {
                a.hotkey = a.hotkey && register_hotkey(self.host, id, old).is_ok();
                return Err(e);
            }
            a.hotkey = true;
        }
        a.keys = new;
        if Some(new) == own {
            self.hotkeys.remove(widget);
        } else {
            self.hotkeys
                .insert(widget.to_owned(), json!(widget::hotkey_text(new)));
        }
        self.save_desk();
        Ok(())
    }

    /// Se pulsó el atajo `id`: abre su widget de acción o, si ya hay uno
    /// abierto, lo cierra. Devuelve el que haya que cerrar y la nota que haya
    /// que abrir, para hacerlo fuera del préstamo.
    pub fn hotkey(&mut self, id: usize) -> Result<(Option<Search>, Option<note::Open>)> {
        let action = id.checked_sub(1).and_then(|k| self.actions.get(k));
        let note = action.is_some_and(|a| a.widget.has_note());
        // Con el buscador abierto, el atajo de las notas lo cierra y sigue.
        let open = self.search.take();
        if open.is_some() && !note {
            return Ok((open, None));
        }
        // Una aplicación que pasó a pantalla completa sin cambiar de ventana
        // (Alt+Enter, F11) no avisa: se ve aquí, no se abre nada y se entra
        // en modo juego, con su comprobación para salir.
        if is_fullscreen(unsafe { GetForegroundWindow() }) {
            self.check_game(false);
            return Ok((open, None));
        }
        let Some(action) = id.checked_sub(1).and_then(|k| self.actions.get(k)) else {
            return Ok((open, None));
        };
        if note {
            let path = action.path.clone();
            return Ok((open, self.note_editor(None, &path)));
        }
        self.search = Some(Search::open(&self.gfx, &action.widget, self.search_look)?);
        Ok((None, None))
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

    /// Windows avisó de un cambio en la música (ver `media`): relee y
    /// repinta solo lo que depende de ella.
    pub fn media_ready(&mut self) -> Result<()> {
        self.masks.fill(0);
        for (s, slot) in self.slots.iter_mut().enumerate() {
            if let Running::Media(p) = slot {
                self.masks[s] = p.update().0;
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

/// El ratón se movió lo bastante desde que se pulsó como para ser un
/// arrastre: la distancia que usa Windows.
fn is_drag(dx: i32, dy: i32) -> bool {
    let (cx, cy) = unsafe { (GetSystemMetrics(SM_CXDRAG), GetSystemMetrics(SM_CYDRAG)) };
    dx.abs() > cx || dy.abs() > cy
}

/// Ventana anfitriona, para el aviso de cambio de ventana activa (que no
/// lleva datos propios).
static FOREGROUND_HOST: AtomicIsize = AtomicIsize::new(0);
/// El escritorio pasó a ser la ventana activa (Win+D, clic en él, minimizar
/// lo demás): hay que volver a capturar el fondo animado.
static DESKTOP_SHOWN: AtomicBool = AtomicBool::new(false);
/// Para qué se vigila la ventana activa (ver `App::arm_hook`).
static HOOK_LIVE: AtomicBool = AtomicBool::new(false);
static HOOK_GAME: AtomicBool = AtomicBool::new(false);
static HOOK_ANIM: AtomicBool = AtomicBool::new(false);

/// `h` ocupa su monitor entero y no es el escritorio ni una ventana
/// maximizada normal (con la barra de tareas oculta, también ocupan todo).
fn is_fullscreen(h: HWND) -> bool {
    if h.is_invalid() || !unsafe { IsWindowVisible(h) }.as_bool() || is_desktop(h) {
        return false;
    }
    unsafe {
        let style = GetWindowLongW(h, GWL_STYLE) as u32;
        if IsZoomed(h).as_bool() && style & WS_CAPTION.0 == WS_CAPTION.0 {
            return false;
        }
        let mut r = RECT::default();
        if GetWindowRect(h, &mut r).is_err() {
            return false;
        }
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let mon = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
        if !GetMonitorInfoW(mon, &mut mi).as_bool() {
            return false;
        }
        let m = mi.rcMonitor;
        r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom
    }
}

fn is_desktop(h: HWND) -> bool {
    let mut buf = [0u16; 16];
    let n = unsafe { GetClassNameW(h, &mut buf) } as usize;
    matches!(
        String::from_utf16_lossy(&buf[..n]).as_str(),
        "Progman" | "WorkerW"
    )
}

/// Cambió la ventana activa. Con un fondo animado, intentar capturar en
/// cuanto termine la animación (el temporizador del fondo agrupa los avisos);
/// con atajos, entrar o salir del modo juego.
unsafe extern "system" fn foreground_changed(
    _hook: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    _object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    let host = HWND(FOREGROUND_HOST.load(Ordering::Relaxed) as *mut _);
    if HOOK_GAME.load(Ordering::Relaxed) {
        unsafe {
            let _ = PostMessageW(Some(host), GAME_MSG, WPARAM(0), LPARAM(0));
        }
    }
    if HOOK_ANIM.load(Ordering::Relaxed) {
        unsafe {
            let _ = PostMessageW(Some(host), ANIM_MSG, WPARAM(0), LPARAM(0));
        }
    }
    if !HOOK_LIVE.load(Ordering::Relaxed) {
        return;
    }
    if is_desktop(hwnd) {
        DESKTOP_SHOWN.store(true, Ordering::Relaxed);
    }
    unsafe {
        SetTimer(Some(host), BACKDROP_TIMER_ID, BACKDROP_DELAY_MS, None);
    }
}

/// Se soltó una ventana tras moverla o cambiar su tamaño: puede haber dejado
/// a la vista una imagen animada.
unsafe extern "system" fn window_moved(
    _hook: HWINEVENTHOOK,
    _event: u32,
    _hwnd: HWND,
    _object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    let host = HWND(FOREGROUND_HOST.load(Ordering::Relaxed) as *mut _);
    unsafe {
        let _ = PostMessageW(Some(host), ANIM_MSG, WPARAM(0), LPARAM(0));
    }
}

/// Órdenes del menú de un widget.
pub const CMD_ADD_COPY: u32 = 1;
pub const CMD_REMOVE_COPY: u32 = 2;
pub const CMD_UNINSTALL: u32 = 3;
pub const CMD_LOCK: u32 = 4;
/// Submenú «Fondo»: el tono, el mismo en todos los widgets, y cuánto se ve
/// (`CMD_OPACITY` + 0 a 100).
pub const CMD_LIGHT: u32 = 5;
pub const CMD_DARK: u32 = 6;
pub const CMD_SAME_FACE: u32 = 7;
/// Un color liso: se elige en Studio, en la gama de esa copia.
pub const CMD_COLOR: u32 = 8;
/// «Abrir en Harusaka Studio»: Studio enseña esta copia.
pub const CMD_OPEN_STUDIO: u32 = 9;
pub const CMD_OPACITY: u32 = 100;
/// Cuánto se ve el fondo: opacidad y texto en inglés y en español.
const OPACITIES: [(u8, PCWSTR, PCWSTR); 5] = [
    (100, w!("Full"), w!("Entero")),
    (75, w!("75%"), w!("75 %")),
    (50, w!("50%"), w!("50 %")),
    (25, w!("25%"), w!("25 %")),
    (0, w!("No background"), w!("Sin fondo")),
];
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
    /// El aspecto de su panel, y si es el mismo en todos los widgets.
    pub face: Face,
    pub same_face: bool,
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
        .filter_map(|(i, (s, v))| {
            let now = match v {
                Val::Place(_) => s.text(v, 0),
                Val::Zone(None) => settings::local_name().to_lowercase(),
                Val::Zone(Some(z)) => z.name.clone(),
                Val::Choice(_) => return None,
            };
            Some((i, format!("{}: {now}…", s.label)))
        })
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
    /// Pedir confirmación y quitar la copia `copy` con su nota `id`, que tiene
    /// texto (ver [`App::remove_note`]).
    RemoveNote {
        copy: usize,
        id: u32,
    },
    /// Abrir la ventana para elegir el lugar de un ajuste `place` (ver
    /// `place`). `widget` es la carpeta del widget.
    PickPlace {
        widget: String,
        copy: usize,
        setting: String,
        title: String,
        current: String,
    },
    /// Abrir Studio con la copia `copy` del widget `widget` elegida.
    Studio {
        widget: String,
        copy: usize,
    },
}

/// Un widget que se puede quitar entero.
pub struct Removable {
    pub name: String,
    pub folder: PathBuf,
    /// Sus copias en el escritorio (0 en uno de acción).
    pub copies: usize,
    /// Es un widget de notas.
    pub notes: bool,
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
        if let Ok(sub) = CreatePopupMenu() {
            let mark = |on: bool| {
                if on {
                    MF_STRING | MF_CHECKED
                } else {
                    MF_STRING
                }
            };
            ok = ok
                .and_then(|_| {
                    let on = mark(!m.face.light && m.face.solid.is_none());
                    AppendMenuW(
                        sub,
                        on,
                        CMD_DARK as usize,
                        crate::lang::t(w!("Dark"), w!("Oscuro")),
                    )
                })
                .and_then(|_| {
                    let on = mark(m.face.light && m.face.solid.is_none());
                    AppendMenuW(
                        sub,
                        on,
                        CMD_LIGHT as usize,
                        crate::lang::t(w!("Light"), w!("Claro")),
                    )
                });
            // Un color liso se elige en Studio, que se abre en esta copia.
            ok = ok.and_then(|_| {
                let on = mark(m.face.solid.is_some());
                AppendMenuW(
                    sub,
                    on,
                    CMD_COLOR as usize,
                    crate::lang::t(w!("Color or gradient…"), w!("Color o degradado…")),
                )
            });
            ok = ok.and_then(|_| AppendMenuW(sub, MF_SEPARATOR, 0, None));
            for (v, en, es) in OPACITIES {
                let text = crate::lang::t(en, es);
                let id = (CMD_OPACITY + u32::from(v)) as usize;
                ok = ok.and_then(|_| AppendMenuW(sub, mark(m.face.opacity == v), id, text));
            }
            ok = ok
                .and_then(|_| AppendMenuW(sub, MF_SEPARATOR, 0, None))
                .and_then(|_| {
                    let on = mark(m.same_face);
                    let text =
                        crate::lang::t(w!("Same on all widgets"), w!("Igual en todos los widgets"));
                    AppendMenuW(sub, on, CMD_SAME_FACE as usize, text)
                })
                .and_then(|_| {
                    AppendMenuW(
                        menu,
                        MF_POPUP,
                        sub.0 as usize,
                        crate::lang::t(w!("Background"), w!("Fondo")),
                    )
                });
        }
        ok = ok.and_then(|_| AppendMenuW(menu, MF_SEPARATOR, 0, None));
        ok = ok.and_then(|_| {
            AppendMenuW(
                menu,
                flag(m.can_add),
                CMD_ADD_COPY as usize,
                crate::lang::t(w!("Add another copy"), w!("Añadir otra copia")),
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
                    crate::lang::t(w!("Remove this copy"), w!("Quitar esta copia")),
                )
            })
            .and_then(|_| {
                AppendMenuW(
                    menu,
                    flag(m.can_uninstall),
                    CMD_UNINSTALL as usize,
                    crate::lang::t(w!("Remove widget…"), w!("Quitar widget…")),
                )
            })
            .and_then(|_| AppendMenuW(menu, MF_SEPARATOR, 0, None))
            .and_then(|_| {
                AppendMenuW(
                    menu,
                    MF_STRING,
                    CMD_OPEN_STUDIO as usize,
                    crate::lang::t(
                        w!("Open in Harusaka Studio"),
                        w!("Abrir en Harusaka Studio"),
                    ),
                )
            })
            .and_then(|_| AppendMenuW(menu, lock_flag(m.locked), CMD_LOCK as usize, lock_text()));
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
pub fn lock_text() -> PCWSTR {
    crate::lang::t(w!("Lock position"), w!("Bloquear posición"))
}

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

/// Da un número de nota a cada copia de un widget de notas que no tenga (o que
/// repita el de otra), y se lo quita a las que no son de notas.
/// `kept` son los de otros escritorios, que no se tocan.
fn number_notes(
    desk: &mut [Placement],
    dir: Option<&Path>,
    kept: &[u32],
    is_note: impl Fn(&str) -> bool,
) {
    let mut used: Vec<u32> = desk.iter().filter_map(|c| c.note).collect();
    used.extend(kept);
    let mut seen: Vec<u32> = Vec::new();
    for c in desk {
        // El de un widget que ahora no se puede leer se conserva.
        if let Some(n) = c.note
            && !seen.contains(&n)
        {
            seen.push(n);
            continue;
        }
        c.note = dir.filter(|_| is_note(&c.widget)).map(|d| {
            let n = note::adopt(d, &used);
            used.push(n);
            seen.push(n);
            n
        });
    }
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
/// Rectángulo en pantalla de la ventana de una copia.
fn item_rect(item: &Instance) -> RECT {
    let (p, s) = (item.win.view.pos(), item.win.view.size());
    RECT {
        left: p.x,
        top: p.y,
        right: p.x + s.cx,
        bottom: p.y + s.cy,
    }
}

fn on_screen(pos: POINT, size: SIZE) -> bool {
    let center = POINT {
        x: pos.x + size.cx / 2,
        y: pos.y + size.cy / 2,
    };
    !unsafe { MonitorFromPoint(center, MONITOR_DEFAULTTONULL) }.is_invalid()
}

/// Registra en la ventana anfitriona el atajo de un widget de acción.
/// Windows lo vigila: no despierta al proceso hasta que se pulsa.
fn register_hotkey(host: HWND, id: i32, hk: Hotkey) -> std::result::Result<(), String> {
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
            crate::tr!(
                "another app already uses the shortcut {}; choose a different one in Harusaka Studio > Settings", "el atajo {} ya lo usa otra aplicación; elige otro en Harusaka Studio > Ajustes",
                hk.text()
            )
        } else {
            crate::tr!("the keyboard shortcut couldn’t be registered: {e}", "no se pudo registrar el atajo de teclado: {e}")
        }
    })
}

/// Hueco para una fuente: `time` se comparte entre fuentes del mismo
/// intervalo (de él depende la alineación); `system`, siempre, y
/// `http-json`, entre fuentes iguales (misma clave `http`), al intervalo más
/// corto que se pida.
fn slot_for(keys: &mut Vec<SlotKey>, provider: Provider, every_ms: u32, key: u64) -> usize {
    let found = keys.iter().position(|k| {
        k.provider == provider
            && match provider {
                Provider::System => true,
                Provider::HttpJson => k.key == key,
                Provider::Time => k.every_ms == every_ms && k.key == key,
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
                key,
            });
            keys.len() - 1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_notes() {
        let dir = std::env::temp_dir().join(format!("harusaka-numeros-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(note::path(&dir, 2), "de nadie").unwrap();
        let copy = |widget: &str, note| Placement {
            widget: widget.into(),
            pos: None,
            settings: Map::new(),
            face: Face::default(),
            note,
        };
        let mut desk = vec![
            copy("notes", Some(1)),
            copy("notes", Some(1)),
            copy("clock", None),
            copy("notes", None),
            copy("roto", Some(9)),
        ];
        number_notes(&mut desk, Some(&dir), &[], |w| w == "notes");
        let got: Vec<_> = desk.iter().map(|c| c.note).collect();
        // La repetida recupera la 2, que no era de nadie; la otra, una nueva.
        assert_eq!(got, [Some(1), Some(2), None, Some(3), Some(9)]);
        let before = desk.clone();
        number_notes(&mut desk, Some(&dir), &[], |w| w == "notes");
        assert_eq!(desk, before);
        // Sin carpeta (un solo widget, para desarrollo), sin número.
        let mut one = vec![copy("notes", None)];
        number_notes(&mut one, None, &[], |_| true);
        assert_eq!(one[0].note, None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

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
