//! Harusaka Studio, visto desde el residente.
//!
//! Studio (`harusaka-studio.exe`, carpeta `studio/`) es un programa aparte
//! con WebView2 que se abre y se cierra bajo demanda. No escribe los
//! archivos de Harusaka: pide el estado y envía órdenes con `WM_COPYDATA`, y
//! el residente las valida y las ejecuta, igual que las del menú de un
//! widget. Así `escritorio.json` tiene un único escritor.
//!
//! - Studio → residente, `dwData` = [`COPY_COMMAND`]: una orden en JSON
//!   (ver [`Command`]), con la ventana de Studio en `wParam`.
//! - Residente → Studio, `dwData` = [`COPY_STATE`]: el estado en JSON, como
//!   respuesta a `{"cmd": "state"}`.
//! - Residente → Studio, `dwData` = [`COPY_FOCUS`]: enseñar una copia elegida.
//! - Residente → Studio, [`CHANGED_MSG`]: algo cambió (se movió un widget, se
//!   recargó…); Studio vuelve a pedir el estado.

use serde_json::Value;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, FindWindowW, PostMessageW, SMTO_ABORTIFHUNG,
    SendMessageTimeoutW, WM_APP, WM_COPYDATA,
};
use windows::core::{PCWSTR, w};

use crate::desk::Fade;
use crate::desks;
use crate::lang::Lang;
use crate::search::Look;

/// Clase de la ventana de Studio.
pub const STUDIO_CLASS: PCWSTR = w!("HarusakaStudio");
/// Ejecutable de Studio, junto a `harusaka.exe`.
const STUDIO_EXE: &str = "harusaka-studio.exe";
/// Orden de Studio («HST1»).
pub const COPY_COMMAND: usize = 0x4853_5431;
/// Estado para Studio («HST2»).
pub const COPY_STATE: usize = 0x4853_5432;
/// Copia que Studio debe enseñar elegida («HST3»), en JSON:
/// `{"widget": "clock", "copy": 1}`. Lo mismo va como argumento tras
/// [`FOCUS_FLAG`] si Studio no estaba abierto.
pub const COPY_FOCUS: usize = 0x4853_5433;
pub const FOCUS_FLAG: &str = "--focus";
/// Aviso a Studio de que el estado cambió (mensaje de su ventana).
pub const CHANGED_MSG: u32 = WM_APP + 1;
/// Tamaño máximo de una orden.
pub const MAX_COMMAND: usize = 4096;

/// Una orden de Studio. Las copias se nombran por índice y carpeta del
/// widget, para no tocar otra si el escritorio cambió entre medias.
#[derive(Debug, PartialEq)]
pub enum Command {
    State,
    /// Cambiar un ajuste de una copia (`value`: un lugar o el id de una
    /// opción; lo valida la declaración del widget).
    Set {
        copy: usize,
        widget: String,
        setting: String,
        value: Value,
    },
    /// Añadir una copia más del widget (de la copia `copy`, o de la última).
    Add {
        widget: String,
        copy: Option<usize>,
    },
    Remove {
        copy: usize,
        widget: String,
    },
    /// Mover una copia a `(x, y)`, en píxeles de pantalla.
    Move {
        copy: usize,
        widget: String,
        x: i32,
        y: i32,
    },
    Lock(bool),
    /// Iniciar con Windows (ver `autostart`).
    Autostart(bool),
    /// Cambiar el atajo de un widget de acción (`keys` como en
    /// `action.hotkey`, p. ej. "Ctrl+Alt+K"), o volver al suyo con `None`.
    Hotkey {
        widget: String,
        keys: Option<String>,
    },
    /// Quitar el widget entero (Studio ya pidió confirmación).
    Uninstall {
        widget: String,
    },
    /// Buscar ahora si hay una versión nueva (ver `update`).
    CheckUpdate,
    /// Buscar versiones nuevas solo, una vez al día.
    AutoUpdate(bool),
    /// Cuánto se ve el panel de una copia (0–100); con `all`, de todas
    /// («Aplicar a todos»).
    Opacity {
        copy: usize,
        widget: String,
        value: u8,
        all: bool,
    },
    /// El tono del panel de una copia (`"claro"` u `"oscuro"`); con `all`,
    /// de todas.
    Tone {
        copy: usize,
        widget: String,
        light: bool,
        all: bool,
    },
    /// Un color liso para el panel de una copia, 0xRRGGBB (de `"#RRGGBB"`), en
    /// vez del cristal, o el degradado que empieza en él; con `all`, de todas.
    Panel {
        copy: usize,
        widget: String,
        rgb: u32,
        fade: Option<Fade>,
        all: bool,
    },
    /// «Sincronizar» el fondo y el tono de todas las copias; al encenderlo,
    /// con los de la copia `copy`.
    SameOpacity {
        on: bool,
        copy: usize,
        widget: String,
    },
    /// El color de Harusaka, 0xRRGGBB (de `"#RRGGBB"`).
    Color(u32),
    /// El estilo del buscador.
    SearchLook(Look),
    /// Las imágenes animadas se mueven.
    Animations(bool),
    /// El idioma de Harusaka (`"en"` o `"es"`).
    Language(Lang),
    /// Guardar cómo está el escritorio como uno nuevo, y seguir en él.
    DeskSave {
        name: String,
    },
    /// Poner un escritorio guardado (ver `desks`).
    DeskUse {
        id: String,
    },
    DeskRename {
        id: String,
        name: String,
    },
    /// Borrar uno guardado, que no sea el que está puesto.
    DeskRemove {
        id: String,
    },
}

pub fn parse_command(data: &[u8]) -> Option<Command> {
    if data.len() > MAX_COMMAND {
        return None;
    }
    let v: Value = serde_json::from_slice(data).ok()?;
    let text = |k: &str| v.get(k)?.as_str().map(str::to_owned);
    let index = |k: &str| usize::try_from(v.get(k)?.as_u64()?).ok();
    // `"all"`: opcional, pero si está tiene que ser un booleano.
    let all = || match v.get("all") {
        None => Some(false),
        Some(a) => a.as_bool(),
    };
    let coord = |k: &str| i32::try_from(v.get(k)?.as_i64()?).ok();
    let desk = || text("id").filter(|id| desks::valid_id(id));
    let name = || desks::clean_name(v.get("name")?.as_str()?);
    Some(match v.get("cmd")?.as_str()? {
        "state" => Command::State,
        "set" => Command::Set {
            copy: index("copy")?,
            widget: text("widget")?,
            setting: text("setting")?,
            value: v.get("value")?.clone(),
        },
        "add" => Command::Add {
            widget: text("widget")?,
            copy: index("copy"),
        },
        "remove" => Command::Remove {
            copy: index("copy")?,
            widget: text("widget")?,
        },
        "move" => Command::Move {
            copy: index("copy")?,
            widget: text("widget")?,
            x: coord("x")?,
            y: coord("y")?,
        },
        "lock" => Command::Lock(v.get("on")?.as_bool()?),
        "autostart" => Command::Autostart(v.get("on")?.as_bool()?),
        "check-update" => Command::CheckUpdate,
        "auto-update" => Command::AutoUpdate(v.get("on")?.as_bool()?),
        "hotkey" => Command::Hotkey {
            widget: text("widget")?,
            keys: match v.get("keys")? {
                Value::Null => None,
                k => Some(k.as_str()?.to_owned()),
            },
        },
        "uninstall" => Command::Uninstall {
            widget: text("widget")?,
        },
        "opacity" => Command::Opacity {
            copy: index("copy")?,
            widget: text("widget")?,
            value: crate::desk::opacity(v.get("value")?)?,
            all: all()?,
        },
        "tone" => Command::Tone {
            copy: index("copy")?,
            widget: text("widget")?,
            light: crate::desk::parse_tone(v.get("value")?.as_str()?)?,
            all: all()?,
        },
        "panel" => Command::Panel {
            copy: index("copy")?,
            widget: text("widget")?,
            rgb: crate::desk::parse_color(v.get("value")?.as_str()?)?,
            fade: match v.get("fade") {
                None => None,
                Some(f) => Some(Fade::parse(f)?),
            },
            all: all()?,
        },
        "color" => Command::Color(crate::desk::parse_color(v.get("value")?.as_str()?)?),
        "search-look" => Command::SearchLook(Look::parse(v.get("value")?.as_str()?)?),
        "animations" => Command::Animations(v.get("on")?.as_bool()?),
        "language" => Command::Language(Lang::parse(v.get("value")?.as_str()?)?),
        "desk-save" => Command::DeskSave { name: name()? },
        "desk-use" => Command::DeskUse { id: desk()? },
        "desk-rename" => Command::DeskRename {
            id: desk()?,
            name: name()?,
        },
        "desk-remove" => Command::DeskRemove { id: desk()? },
        "same-opacity" => Command::SameOpacity {
            on: v.get("on")?.as_bool()?,
            copy: index("copy")?,
            widget: text("widget")?,
        },
        _ => return None,
    })
}

/// Abre Studio (o lo trae delante si ya está abierto: lo hace Studio).
pub fn spawn() -> Result<(), String> {
    spawn_with(&[])
}

fn spawn_with(args: &[&str]) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let studio = exe.with_file_name(STUDIO_EXE);
    if !studio.is_file() {
        return Err(crate::tr!(
            "{} wasn’t found",
            "No se encontró {}",
            studio.display()
        ));
    }
    // El residente acaba de recibir el clic: cede a Studio el primer plano.
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }
    std::process::Command::new(studio)
        .args(args)
        .spawn()
        .map(drop)
        .map_err(|e| e.to_string())
}

/// Abre Studio con la copia `copy` del widget `widget` elegida en «Mis
/// widgets» (p. ej. para elegir su zona horaria). Si ya está abierto, se lo
/// pide (`COPY_FOCUS`) y Studio se trae delante.
pub fn focus(widget: &str, copy: usize) -> Result<(), String> {
    let msg = serde_json::json!({ "widget": widget, "copy": copy }).to_string();
    if let Ok(studio) = unsafe { FindWindowW(STUDIO_CLASS, None) } {
        unsafe {
            let _ = AllowSetForegroundWindow(ASFW_ANY);
        }
        send(studio, COPY_FOCUS, &msg);
        return Ok(());
    }
    spawn_with(&[FOCUS_FLAG, &msg])
}

/// Abre Studio en la página `page` («instalados»…), o lleva allí al que ya
/// está abierto. Va por el mismo camino que [`focus`].
pub fn open_page(page: &str) -> Result<(), String> {
    open_with(serde_json::json!({ "page": page }).to_string())
}

/// Abre Studio con un escritorio compartido (`.hdesk`), para verlo antes de
/// usarlo.
pub fn open_desk(file: &std::path::Path) -> Result<(), String> {
    open_with(serde_json::json!({ "desk": file }).to_string())
}

fn open_with(msg: String) -> Result<(), String> {
    if let Ok(studio) = unsafe { FindWindowW(STUDIO_CLASS, None) } {
        unsafe {
            let _ = AllowSetForegroundWindow(ASFW_ANY);
        }
        send(studio, COPY_FOCUS, &msg);
        return Ok(());
    }
    spawn_with(&[FOCUS_FLAG, &msg])
}

/// Avisa a Studio, si está abierto, de que el estado cambió.
pub fn notify() {
    unsafe {
        if let Ok(studio) = FindWindowW(STUDIO_CLASS, None) {
            let _ = PostMessageW(Some(studio), CHANGED_MSG, WPARAM(0), LPARAM(0));
        }
    }
}

/// Envía el estado a la ventana de Studio `to`. Con tiempo máximo: si Studio
/// no responde, el residente no se queda esperando.
pub fn send_state(to: HWND, state: &str) {
    // Solo a la ventana de Studio, no a cualquiera que la nombre en `wParam`.
    let is_studio = unsafe { FindWindowW(STUDIO_CLASS, None) }.is_ok_and(|s| s == to);
    if is_studio {
        send(to, COPY_STATE, state);
    }
}

/// Envía `data` a la ventana de Studio `to` con `WM_COPYDATA`. Con tiempo
/// máximo: si Studio no responde, el residente no se queda esperando.
fn send(to: HWND, kind: usize, data: &str) {
    let cds = COPYDATASTRUCT {
        dwData: kind,
        cbData: data.len() as u32,
        lpData: data.as_ptr() as *mut _,
    };
    unsafe {
        SendMessageTimeoutW(
            to,
            WM_COPYDATA,
            WPARAM(0),
            LPARAM(&cds as *const _ as isize),
            SMTO_ABORTIFHUNG,
            2000,
            None,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_commands() {
        let p = |s: &str| parse_command(s.as_bytes());
        assert_eq!(p(r#"{"cmd": "state"}"#), Some(Command::State));
        assert_eq!(
            p(r#"{"cmd": "lock", "on": true}"#),
            Some(Command::Lock(true))
        );
        assert_eq!(
            p(r#"{"cmd": "autostart", "on": false}"#),
            Some(Command::Autostart(false))
        );
        assert_eq!(p(r#"{"cmd": "autostart", "on": "sí"}"#), None);
        assert_eq!(
            p(r#"{"cmd": "animations", "on": false}"#),
            Some(Command::Animations(false))
        );
        assert_eq!(p(r#"{"cmd": "check-update"}"#), Some(Command::CheckUpdate));
        assert_eq!(
            p(r#"{"cmd": "desk-save", "name": " Noche "}"#),
            Some(Command::DeskSave {
                name: "Noche".into()
            })
        );
        assert_eq!(p(r#"{"cmd": "desk-save", "name": " "}"#), None);
        assert_eq!(
            p(r#"{"cmd": "desk-use", "id": "19a2"}"#),
            Some(Command::DeskUse { id: "19a2".into() })
        );
        assert_eq!(p(r#"{"cmd": "desk-remove", "id": "../x"}"#), None);
        assert_eq!(
            p(r#"{"cmd": "auto-update", "on": false}"#),
            Some(Command::AutoUpdate(false))
        );
        assert_eq!(p(r#"{"cmd": "auto-update"}"#), None);
        assert_eq!(
            p(r#"{"cmd": "add", "widget": "clock"}"#),
            Some(Command::Add {
                widget: "clock".into(),
                copy: None
            })
        );
        assert_eq!(
            p(r#"{"cmd": "move", "copy": 1, "widget": "clock", "x": -20, "y": 40}"#),
            Some(Command::Move {
                copy: 1,
                widget: "clock".into(),
                x: -20,
                y: 40
            })
        );
        assert!(matches!(
            p(
                r#"{"cmd": "set", "copy": 0, "widget": "weather", "setting": "units", "value": "imperial"}"#
            ),
            Some(Command::Set { .. })
        ));
        assert_eq!(
            p(r#"{"cmd": "hotkey", "widget": "search", "keys": "Ctrl+Alt+K"}"#),
            Some(Command::Hotkey {
                widget: "search".into(),
                keys: Some("Ctrl+Alt+K".into())
            })
        );
        assert_eq!(
            p(r#"{"cmd": "hotkey", "widget": "search", "keys": null}"#),
            Some(Command::Hotkey {
                widget: "search".into(),
                keys: None
            })
        );
        assert_eq!(
            p(r#"{"cmd": "opacity", "copy": 2, "widget": "clock", "value": 40}"#),
            Some(Command::Opacity {
                copy: 2,
                widget: "clock".into(),
                value: 40,
                all: false
            })
        );
        assert_eq!(
            p(r#"{"cmd": "opacity", "copy": 0, "widget": "clock", "value": 0, "all": true}"#),
            Some(Command::Opacity {
                copy: 0,
                widget: "clock".into(),
                value: 0,
                all: true
            })
        );
        assert_eq!(
            p(r#"{"cmd": "same-opacity", "on": true, "copy": 1, "widget": "system"}"#),
            Some(Command::SameOpacity {
                on: true,
                copy: 1,
                widget: "system".into()
            })
        );
        assert_eq!(
            p(r##"{"cmd": "color", "value": "#4DB2EC"}"##),
            Some(Command::Color(0x4DB2EC))
        );
        assert_eq!(
            p(r#"{"cmd": "search-look", "value": "mixto"}"#),
            Some(Command::SearchLook(Look::Mixed))
        );
        assert_eq!(
            p(r#"{"cmd": "language", "value": "es"}"#),
            Some(Command::Language(Lang::Es))
        );
        assert_eq!(
            p(r#"{"cmd": "tone", "copy": 1, "widget": "clock", "value": "claro"}"#),
            Some(Command::Tone {
                copy: 1,
                widget: "clock".into(),
                light: true,
                all: false
            })
        );
        assert_eq!(
            p(
                r##"{"cmd": "panel", "copy": 1, "widget": "clock", "value": "#F6D3DF", "all": true}"##
            ),
            Some(Command::Panel {
                copy: 1,
                widget: "clock".into(),
                rgb: 0xF6D3DF,
                fade: None,
                all: true
            })
        );
        assert_eq!(
            p(
                r##"{"cmd": "panel", "copy": 1, "widget": "clock", "value": "#1F2A44",
                "fade": {"hasta": "#4A2B57", "hacia": "arriba"}}"##
            ),
            Some(Command::Panel {
                copy: 1,
                widget: "clock".into(),
                rgb: 0x1F2A44,
                fade: Some(Fade {
                    to: 0x4A2B57,
                    toward: crate::desk::Toward::Side(0, -1),
                }),
                all: false
            })
        );
        for bad in [
            r##"{"cmd": "panel", "copy": 1, "widget": "clock", "value": "#1F2A44", "fade": {"hasta": "#4A2B57"}}"##,
            r#"{"cmd": "panel", "copy": 1, "widget": "clock", "value": "rosa"}"#,
            r#"{"cmd": "panel", "copy": 1, "widget": "clock"}"#,
            r#"{"cmd": "tone", "copy": 1, "widget": "clock", "value": true}"#,
            r#"{"cmd": "tone", "copy": 1, "widget": "clock", "value": "claro", "all": "no"}"#,
            r#"{"cmd": "language", "value": "fr"}"#,
            r#"{"cmd": "language"}"#,
            r#"{"cmd": "search-look", "value": "otro"}"#,
            r#"{"cmd": "search-look"}"#,
            r#"{"cmd": "color", "value": "azul"}"#,
            r#"{"cmd": "color", "value": 5091052}"#,
            r#"{"cmd": "opacity", "copy": 0, "widget": "clock", "value": 101}"#,
            r#"{"cmd": "opacity", "copy": 0, "widget": "clock", "value": 4.5}"#,
            r#"{"cmd": "opacity", "copy": 0, "widget": "clock", "value": 40, "all": 1}"#,
            r#"{"cmd": "same-opacity", "on": true}"#,
            r#"{"cmd": "nope"}"#,
            r#"{"cmd": "hotkey", "widget": "search"}"#,
            r#"{"cmd": "hotkey", "widget": "search", "keys": 3}"#,
            r#"{"cmd": "remove", "copy": -1, "widget": "clock"}"#,
            r#"{"cmd": "set", "copy": 0, "widget": "w"}"#,
            "no",
        ] {
            assert_eq!(p(bad), None, "{bad}");
        }
        assert_eq!(parse_command(&vec![b' '; MAX_COMMAND + 1]), None);
    }
}
