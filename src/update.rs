//! Aviso de versiones nuevas de Harusaka y de los widgets instalados.
//!
//! Una vez al día (la primera, unos minutos después de arrancar, si la
//! última comprobación tiene más de un día), un proceso hijo de corta vida
//! (`harusaka.exe --check-update`) pide a GitHub la última versión publicada
//! y la guarda en `%LOCALAPPDATA%\Harusaka\ultima-version.txt`. Después
//! descarga el índice del catálogo de widgets (ver `catalog`) y guarda la
//! versión publicada de cada widget en `catalogo-versiones.json`, junto al
//! anterior. Como el del clima, el hijo se lleva WinHTTP y la pila TLS al
//! salir: en el residente solo quedan un temporizador y este estado.
//!
//! El hijo solo se conecta a `api.github.com` y al catálogo, a URL fijas, y
//! solo escribe esos dos archivos. No envía nada del usuario (ni qué widgets
//! tiene: el índice es el mismo para todos): son las mismas peticiones que
//! hace cualquiera que abra esas páginas.
//!
//! Si hay una versión más nueva de Harusaka, el menú de la bandeja la
//! ofrece y Studio > Ajustes la enseña. La primera vez que se ve cada
//! versión nueva, además, un aviso de Windows (globo de la bandeja). Los
//! widgets con versión nueva no avisan solos (decisión del usuario): el
//! menú de la bandeja ofrece «Actualizar widgets» y Studio los señala en
//! «Instalados». Se puede apagar desde Studio (`"versiones": false` en
//! `escritorio.json`), para las dos cosas; «Buscar ahora» funciona igual.

use std::cell::RefCell;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use serde_json::{Value, json};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

pub const CHECK_FLAG: &str = "--check-update";
/// La página de la última versión, para descargarla.
pub const RELEASES_URL: &str = "https://github.com/darieeldl/harusaka/releases/latest";
const API_HOST: &str = "api.github.com";
const API_URL: &str = "https://api.github.com/repos/darieeldl/harusaka/releases/latest";
/// Archivo con la última versión publicada, en la carpeta de cachés. Su
/// fecha es la de la última comprobación que salió bien.
const FILE: &str = "ultima-version.txt";
/// Versión publicada de cada widget del catálogo: `{"<id>": "x.y.z", …}`.
const WIDGETS_FILE: &str = "catalogo-versiones.json";
/// Tamaño máximo de ese archivo al leerlo.
const MAX_WIDGETS_FILE: u64 = 256 * 1024;
/// Cada cuánto se comprueba.
pub const EVERY_MS: u32 = 24 * 60 * 60 * 1000;
/// Primera comprobación tras arrancar: después del arranque de Windows, y
/// fuera de las mediciones de memoria (a los 60 s).
const FIRST_MS: u32 = 3 * 60 * 1000;
/// Temporizador de la ventana anfitriona (los demás están en `app`).
pub const TIMER_ID: usize = 6;

/// Resultado del hijo, en el `wParam` de `UPDATE_MSG`.
pub const FAILED: usize = 0;
pub const CHECKED: usize = 1;
/// Salió bien y hay una versión nueva que aún no se había visto: se avisa.
pub const NEW: usize = 2;

/// Comprobar solo, una vez al día (`"versiones"` en `escritorio.json`).
static AUTO: AtomicBool = AtomicBool::new(true);

pub fn auto() -> bool {
    AUTO.load(Ordering::Relaxed)
}

pub fn set_auto(on: bool) {
    AUTO.store(on, Ordering::Relaxed);
}

/// Una versión `x.y.z` (sin sufijos: `-beta` no cuenta como publicada).
pub type Version = [u32; 3];

pub fn parse(text: &str) -> Option<Version> {
    let text = text.trim();
    let text = text.strip_prefix('v').unwrap_or(text);
    let mut out = [0; 3];
    for (n, part) in text.split('.').enumerate() {
        if n == 3 || part.is_empty() || part.len() > 6 || !part.bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }
        out[n] = part.parse().ok()?;
    }
    Some(out)
}

pub fn text(v: Version) -> String {
    format!("{}.{}.{}", v[0], v[1], v[2])
}

/// La versión que corre.
pub fn current() -> Version {
    parse(env!("CARGO_PKG_VERSION")).unwrap_or_default()
}

fn path() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    Some(PathBuf::from(base).join("Harusaka").join(FILE))
}

/// La última versión publicada que se vio y cuándo se comprobó.
fn saved() -> Option<(Version, SystemTime)> {
    let path = path()?;
    let meta = std::fs::metadata(&path).ok()?;
    if meta.len() > 64 {
        return None;
    }
    let v = parse(&std::fs::read_to_string(&path).ok()?)?;
    Some((v, meta.modified().ok()?))
}

/// La versión publicada de cada widget del catálogo, según la última
/// comprobación (vacío si no hay ninguna). Se lee cuando hace falta (al abrir
/// el menú o al enviar el estado a Studio): no queda nada en memoria.
pub fn widget_versions() -> std::collections::HashMap<String, Version> {
    let read = || -> Option<std::collections::HashMap<String, Version>> {
        let path = path()?.with_file_name(WIDGETS_FILE);
        if std::fs::metadata(&path).ok()?.len() > MAX_WIDGETS_FILE {
            return None;
        }
        let v: Value = serde_json::from_slice(&std::fs::read(&path).ok()?).ok()?;
        Some(
            v.as_object()?
                .iter()
                .filter_map(|(id, ver)| Some((id.clone(), crate::catalog::version(ver.as_str()?)?)))
                .collect(),
        )
    };
    read().unwrap_or_default()
}

/// La versión del catálogo de un widget instalado con `id` y `version`, si
/// es más nueva.
pub fn widget_newer(
    versions: &std::collections::HashMap<String, Version>,
    id: &str,
    version: &str,
) -> Option<String> {
    let available = *versions.get(id)?;
    let installed = crate::catalog::version(version).unwrap_or_default();
    (available > installed).then(|| text(available))
}

/// La versión publicada más nueva que la que corre, si se conoce una.
pub fn newer() -> Option<Version> {
    saved().map(|(v, _)| v).filter(|&v| v > current())
}

/// Cuánto esperar hasta la próxima comprobación automática.
pub fn first_delay() -> u32 {
    let age = saved()
        .and_then(|(_, at)| SystemTime::now().duration_since(at).ok())
        .unwrap_or(Duration::MAX);
    let left = Duration::from_millis(u64::from(EVERY_MS)).saturating_sub(age);
    (left.as_millis() as u32).max(FIRST_MS)
}

// --- En el residente ---------------------------------------------------------

#[derive(Default)]
struct Checker {
    child: Option<Child>,
    /// La última comprobación falló (sin conexión, GitHub no responde…).
    failed: bool,
}

thread_local! {
    static CHECKER: RefCell<Checker> = RefCell::new(Checker::default());
}

/// Lanza el hijo que comprueba, si no hay uno en marcha.
pub fn start() {
    CHECKER.with(|c| {
        let mut c = c.borrow_mut();
        let busy = c
            .child
            .as_mut()
            .is_some_and(|ch| matches!(ch.try_wait(), Ok(None)));
        if busy {
            return;
        }
        let child = std::env::current_exe().ok().and_then(|exe| {
            Command::new(exe)
                .arg(CHECK_FLAG)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(CREATE_NO_WINDOW.0)
                .spawn()
                .ok()
        });
        c.failed = child.is_none();
        c.child = child;
    });
}

/// El hijo terminó con `code` (ver [`FAILED`], [`CHECKED`] y [`NEW`]).
pub fn finished(code: usize) {
    CHECKER.with(|c| {
        let mut c = c.borrow_mut();
        if let Some(mut ch) = c.child.take() {
            // Ya salió o está saliendo: recoger su estado.
            let _ = ch.wait();
        }
        c.failed = code == FAILED;
    });
}

/// El estado para Studio.
pub fn state() -> Value {
    let (checking, failed) = CHECKER.with(|c| {
        let mut c = c.borrow_mut();
        let running = c
            .child
            .as_mut()
            .is_some_and(|ch| matches!(ch.try_wait(), Ok(None)));
        (running, c.failed)
    });
    let saved = saved();
    let checked = saved
        .and_then(|(_, at)| at.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map(|d| d.as_secs());
    json!({
        "auto": auto(),
        "checking": checking,
        "failed": failed,
        "checked": checked,
        "newer": newer().map(text),
    })
}

// --- En el proceso hijo ------------------------------------------------------

/// En el proceso hijo (`--check-update`): pide la última versión, la guarda
/// y avisa al residente.
pub fn check_here() {
    let before = saved().map(|(v, _)| v);
    let code = match latest().and_then(|v| save(v).map(|_| v)) {
        Ok(v) if v > current() && before != Some(v) => NEW,
        Ok(_) => CHECKED,
        Err(_) => FAILED,
    };
    // Los widgets, aparte: si el catálogo falla, se queda lo de la última vez.
    let _ = check_widgets();
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW};
    unsafe {
        if let Ok(host) = FindWindowW(crate::HOST_CLASS, None) {
            let _ = PostMessageW(Some(host), crate::UPDATE_MSG, WPARAM(code), LPARAM(0));
        }
    }
}

/// La última versión publicada, según GitHub (`tag_name`, p. ej. `v0.2.0`).
fn latest() -> Result<Version, String> {
    let spec = crate::widget::HttpSpec {
        url: API_URL.into(),
        host: API_HOST.into(),
        fields: Vec::new(),
        tpl: Vec::new(),
    };
    let body = unsafe { crate::net::get(&spec)? };
    let json: Value = serde_json::from_slice(&body).map_err(|e| e.to_string())?;
    json.get("tag_name")
        .and_then(Value::as_str)
        .and_then(parse)
        .ok_or_else(|| "sin versión".into())
}

/// Descarga el índice del catálogo y guarda la versión de cada widget.
fn check_widgets() -> Result<(), String> {
    let list = crate::catalog::index()?;
    let versions = widget_map(&list);
    let path = path()
        .ok_or("sin LOCALAPPDATA")?
        .with_file_name(WIDGETS_FILE);
    write_file(&path, &Value::Object(versions).to_string())
}

/// `{"<id>": "x.y.z"}` del índice, solo con `id` y versiones válidos.
fn widget_map(list: &[Value]) -> serde_json::Map<String, Value> {
    let mut out = serde_json::Map::new();
    for w in list {
        let id = w.get("id").and_then(Value::as_str);
        let version = w.get("version").and_then(Value::as_str);
        if let (Some(id), Some(version)) = (id, version)
            && crate::catalog::valid_id(id)
            && crate::catalog::full_version(version)
        {
            out.insert(id.to_owned(), Value::from(version));
        }
    }
    out
}

/// Guarda `v` (aunque no cambie: la fecha del archivo es la de la
/// comprobación). Aparte y con cambio de nombre, como las cachés de red.
fn save(v: Version) -> Result<(), String> {
    let path = path().ok_or("sin LOCALAPPDATA")?;
    write_file(&path, &text(v))
}

fn write_file(path: &std::path::Path, content: &str) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&tmp, content).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert_eq!(parse("v0.2.0"), Some([0, 2, 0]));
        assert_eq!(parse("1.10"), Some([1, 10, 0]));
        assert_eq!(parse(" 3 \n"), Some([3, 0, 0]));
        for bad in [
            "", "v", "1.2.3.4", "1.2-beta", "1..2", "x.1", "1.2.3a", "1234567",
        ] {
            assert_eq!(parse(bad), None, "{bad}");
        }
        // Se comparan como números, no como texto.
        assert!(parse("0.10.0") > parse("0.9.9"));
        assert_eq!(text([1, 2, 3]), "1.2.3");
        assert_eq!(current(), parse(env!("CARGO_PKG_VERSION")).unwrap());
    }

    #[test]
    fn widget_versions_from_the_index() {
        let list = vec![
            json!({ "id": "dev.a.clock", "version": "1.2.0" }),
            json!({ "id": "Malo", "version": "1.0.0" }),
            json!({ "id": "dev.a.sin-version", "version": "1.0" }),
        ];
        let map = widget_map(&list);
        assert_eq!(map.len(), 1);
        assert_eq!(map["dev.a.clock"], "1.2.0");
        let versions = [("dev.a.clock".to_owned(), [1, 2, 0])].into();
        assert_eq!(
            widget_newer(&versions, "dev.a.clock", "1.0.9").as_deref(),
            Some("1.2.0")
        );
        assert_eq!(widget_newer(&versions, "dev.a.clock", "1.2"), None);
        assert_eq!(widget_newer(&versions, "dev.a.otro", "0.1.0"), None);
    }
}
