//! Proveedor `apps`: las aplicaciones del menú Inicio, para el buscador.
//!
//! Se leen de la carpeta virtual de aplicaciones de Windows
//! (`shell:AppsFolder`), que reúne las de escritorio y las de la Store con el
//! mismo nombre que muestra Inicio.
//!
//! Leerlas y abrirlas carga en el proceso el Shell y el repositorio de
//! aplicaciones de la Store, que Windows no descarga después: dejaban el
//! proceso residente ~2 MB por encima tras el primer uso. Por eso lo hace un
//! proceso hijo de corta vida (el mismo ejecutable con `--list-apps`,
//! `--open-app` o `--open-web`), que se lleva esa memoria al salir. La lista
//! vive en el residente solo mientras el buscador está abierto.

use std::io::Write;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};

use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Globalization::{NormalizationKD, NormalizeString};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow, SW_SHOWNORMAL};
use windows::core::*;

use crate::backdrop::ComScope;

/// Aplicaciones como máximo: protege la memoria ante una carpeta enorme.
const MAX_APPS: usize = 4000;
/// Salida de `--list-apps` como máximo.
const MAX_LIST_BYTES: usize = 1024 * 1024;
pub const LIST_FLAG: &str = "--list-apps";
pub const OPEN_APP_FLAG: &str = "--open-app";
pub const OPEN_WEB_FLAG: &str = "--open-web";

pub struct AppItem {
    /// Nombre visible, como en Inicio.
    pub name: String,
    /// Nombre normalizado para comparar (ver [`fold`]).
    key: String,
    /// Nombre de análisis dentro de `shell:AppsFolder` (AUMID o ruta).
    target: String,
}

/// Pide la lista al proceso hijo y la devuelve ordenada por nombre y sin
/// repetidas. Ante un error devuelve la que haya podido leer (quizá
/// ninguna): el buscador sigue sirviendo para la web.
pub fn load() -> Vec<AppItem> {
    let Ok(exe) = std::env::current_exe() else {
        return Vec::new();
    };
    let out = Command::new(exe)
        .arg(LIST_FLAG)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW.0)
        .output();
    let Ok(out) = out else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&out.stdout[..out.stdout.len().min(MAX_LIST_BYTES)]);
    let mut list: Vec<AppItem> = text
        .lines()
        .take(MAX_APPS)
        .filter_map(|l| l.split_once('\t'))
        .map(|(name, target)| AppItem {
            key: fold(name),
            name: name.to_owned(),
            target: target.to_owned(),
        })
        .collect();
    list.sort_by(|a, b| a.key.cmp(&b.key).then_with(|| a.name.cmp(&b.name)));
    list.dedup_by(|a, b| a.name == b.name && a.target == b.target);
    list
}

/// En el proceso hijo (`--list-apps`): escribe una aplicación por línea,
/// `nombre\tdestino`, en la salida estándar.
pub fn print_list() {
    let _com = ComScope::new();
    let mut out = Vec::new();
    let _ = read_folder(&mut out);
    let mut text = String::new();
    for (name, target) in out {
        text.push_str(&name);
        text.push('\t');
        text.push_str(&target);
        text.push('\n');
    }
    let _ = std::io::stdout().lock().write_all(text.as_bytes());
}

/// Lee `shell:AppsFolder`: (nombre, destino) de cada aplicación.
fn read_folder(out: &mut Vec<(String, String)>) -> Result<()> {
    unsafe {
        let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
        let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        let mut batch: [Option<IShellItem>; 32] = Default::default();
        while out.len() < MAX_APPS {
            let mut got = 0;
            if items.Next(&mut batch, Some(&mut got)).is_err() || got == 0 {
                break;
            }
            for item in batch[..got as usize].iter_mut().filter_map(Option::take) {
                let (Ok(name), Ok(target)) = (
                    display_name(&item, SIGDN_NORMALDISPLAY),
                    display_name(&item, SIGDN_PARENTRELATIVEPARSING),
                ) else {
                    continue;
                };
                // Tabuladores y saltos de línea romperían el formato.
                let bad = |s: &str| s.trim().is_empty() || s.contains(['\t', '\n', '\r']);
                if bad(&name) || bad(&target) || out.len() >= MAX_APPS {
                    continue;
                }
                out.push((name, target));
            }
        }
    }
    Ok(())
}

unsafe fn display_name(item: &IShellItem, kind: SIGDN) -> Result<String> {
    unsafe {
        let p = item.GetDisplayName(kind)?;
        let s = p.to_string();
        CoTaskMemFree(Some(p.0 as *const _));
        s.map_err(|_| Error::from(E_FAIL))
    }
}

/// Normaliza para comparar sin mayúsculas ni tildes: descompone con NFKD
/// (Windows), quita las marcas diacríticas y pasa a minúsculas. «Café» y
/// «CAFE» dan lo mismo; la ñ se queda en n, como en el buscador de Windows.
pub fn fold(s: &str) -> String {
    let wide: Vec<u16> = s.encode_utf16().collect();
    let decomposed = normalize_kd(&wide).unwrap_or(wide);
    char::decode_utf16(decomposed)
        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
        .filter(|c| !is_mark(*c))
        .flat_map(char::to_lowercase)
        .collect()
}

fn normalize_kd(src: &[u16]) -> Option<Vec<u16>> {
    if src.is_empty() {
        return Some(Vec::new());
    }
    unsafe {
        // La función pide un tamaño estimado y, si no basta, devuelve el
        // necesario; se reintenta un par de veces.
        let mut cap = NormalizeString(NormalizationKD, src, None);
        for _ in 0..3 {
            if cap <= 0 {
                return None;
            }
            let mut buf = vec![0u16; cap as usize];
            let n = NormalizeString(NormalizationKD, src, Some(&mut buf));
            if n > 0 {
                buf.truncate(n as usize);
                return Some(buf);
            }
            cap = -n; // ERROR_INSUFFICIENT_BUFFER: nueva estimación
        }
        None
    }
}

/// Marcas combinables (tildes, diéresis…) de los bloques habituales.
fn is_mark(c: char) -> bool {
    matches!(c as u32, 0x0300..=0x036F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE20..=0xFE2F)
}

/// Índices de `apps` que casan con `query` (ya normalizada con [`fold`]), los
/// mejores primero: el nombre empieza por la búsqueda, después una palabra
/// del nombre, después cualquier parte. Dentro de cada grupo, por nombre
/// (`apps` ya viene ordenada). Como mucho `max`.
pub fn search(apps: &[AppItem], query: &str, max: usize, out: &mut Vec<usize>) {
    out.clear();
    if query.is_empty() {
        return;
    }
    let mut rank: Vec<(u8, usize)> = apps
        .iter()
        .enumerate()
        .filter_map(|(i, a)| score(&a.key, query).map(|s| (s, i)))
        .collect();
    rank.sort_unstable();
    out.extend(rank.into_iter().take(max).map(|(_, i)| i));
}

fn score(key: &str, query: &str) -> Option<u8> {
    if key.starts_with(query) {
        return Some(0);
    }
    let mut word = false;
    for (i, _) in key.match_indices(query) {
        let prev = key[..i].chars().next_back();
        if prev.is_some_and(|c| !c.is_alphanumeric()) {
            word = true;
            break;
        }
    }
    if word {
        Some(1)
    } else if key.contains(query) {
        Some(2)
    } else {
        None
    }
}

/// Lo que el buscador pide abrir.
#[derive(Debug, PartialEq)]
pub enum Launch {
    /// Identificador de una aplicación de `shell:AppsFolder` (AUMID o ruta).
    App(String),
    /// URL de búsqueda web (`https://`).
    Web(String),
}

/// Abrir una aplicación de la lista.
pub fn app(app: &AppItem) -> Launch {
    Launch::App(app.target.clone())
}

/// Abrir la búsqueda web: `template` es una URL https:// con `{query}`.
pub fn web(template: &str, query: &str) -> Launch {
    Launch::Web(template.replacen("{query}", &encode(query), 1))
}

/// Abre una aplicación o una URL desde un proceso hijo, para no cargar el
/// Shell en el residente. No espera a que termine.
pub fn open(what: &Launch) {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let (flag, arg) = match what {
        Launch::App(id) => (OPEN_APP_FLAG, id),
        Launch::Web(url) => (OPEN_WEB_FLAG, url),
    };
    unsafe {
        // El residente acaba de recibir la tecla: cede al hijo (y a lo que
        // abra) el derecho a ponerse en primer plano.
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }
    let _ = Command::new(exe)
        .arg(flag)
        .arg(arg)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW.0)
        .spawn();
}

/// En el proceso hijo (`--open-app`): abre la aplicación solo si `id` es
/// exactamente el identificador de una de `shell:AppsFolder`. Cualquier otro
/// texto se ignora: el hijo no es un lanzador genérico.
pub fn open_app_here(id: &str) {
    let _com = ComScope::new();
    let mut list = Vec::new();
    let _ = read_folder(&mut list);
    if list.iter().any(|(_, target)| target == id) {
        shell_open(&format!("shell:AppsFolder\\{id}"));
    }
}

/// En el proceso hijo (`--open-web`): abre la URL solo si es `https://` y
/// no tiene espacios ni caracteres de control (la búsqueda va codificada).
pub fn open_web_here(url: &str) {
    if is_web_url(url) {
        let _com = ComScope::new();
        shell_open(url);
    }
}

fn is_web_url(url: &str) -> bool {
    url.len() > "https://".len()
        && url.len() <= 4096
        && url.starts_with("https://")
        && !url.chars().any(|c| c.is_whitespace() || c.is_control())
}

fn shell_open(target: &str) {
    let target = HSTRING::from(target);
    unsafe {
        ShellExecuteW(None, w!("open"), &target, None, None, SW_SHOWNORMAL);
    }
}

/// Codifica para una URL (UTF-8 con `%XX`; el espacio como `+`).
pub fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(name: &str) -> AppItem {
        AppItem {
            name: name.into(),
            key: fold(name),
            target: String::new(),
        }
    }

    #[test]
    fn folding() {
        assert_eq!(fold("Café"), "cafe");
        assert_eq!(fold("CAFÉ Ñandú"), "cafe nandu");
        assert_eq!(fold("Configuración"), "configuracion");
        assert_eq!(fold(""), "");
    }

    #[test]
    fn ranking() {
        let mut apps: Vec<AppItem> = [
            "Calculadora",
            "Microsoft Edge",
            "Paint",
            "Recortes",
            "Visual Studio Code",
            "Código de ejemplo",
            "Configuración",
        ]
        .into_iter()
        .map(item)
        .collect();
        apps.sort_by(|a, b| a.key.cmp(&b.key));
        let names = |q: &str, max| {
            let mut out = Vec::new();
            search(&apps, &fold(q), max, &mut out);
            out.iter()
                .map(|&i| apps[i].name.as_str())
                .collect::<Vec<_>>()
        };
        // Empieza por, después palabra, después en medio.
        assert_eq!(
            names("co", 10),
            [
                "Código de ejemplo",
                "Configuración",
                "Visual Studio Code",
                "Recortes"
            ]
        );
        assert_eq!(names("CODIGO", 10), ["Código de ejemplo"]);
        assert_eq!(names("edge", 10), ["Microsoft Edge"]);
        assert_eq!(names("co", 2), ["Código de ejemplo", "Configuración"]);
        assert!(names("", 10).is_empty());
        assert!(names("zzz", 10).is_empty());
    }

    #[test]
    fn url_encoding() {
        assert_eq!(encode("hola mundo"), "hola+mundo");
        assert_eq!(encode("ñ&?=#/"), "%C3%B1%26%3F%3D%23%2F");
        assert_eq!(encode("a-b_c.d~"), "a-b_c.d~");
    }

    /// El hijo `--open-web` solo abre URL https:// sin espacios ni control,
    /// que es lo que construye `web`.
    #[test]
    fn web_urls() {
        let Launch::Web(url) = web("https://example.com/s?q={query}", "café con leche") else {
            panic!()
        };
        assert_eq!(url, "https://example.com/s?q=caf%C3%A9+con+leche");
        assert!(is_web_url(&url));
        for bad in [
            "",
            "https://",
            "http://example.com",
            "file:///C:/Windows/System32/calc.exe",
            "shell:AppsFolder\\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App",
            "C:\\Windows\\notepad.exe",
            "https://example.com/a b",
            "https://example.com/\n",
        ] {
            assert!(!is_web_url(bad), "{bad:?}");
        }
    }
}
