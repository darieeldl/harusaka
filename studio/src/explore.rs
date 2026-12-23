//! El catálogo de widgets de la comunidad (ver `src/catalog.rs`
//! del motor, que descarga el índice y lo comparte con el aviso diario de
//! versiones nuevas de Harusaka). Todo es anónimo: Studio no envía nada del
//! usuario ni guarda cuentas o tokens.
//!
//! Lo hace Studio, que no es residente, en hilos aparte para no parar la
//! ventana:
//! - el índice, al ver todos los widgets o al actualizar un widget;
//! - las vistas previas, en una caché en disco (`%LOCALAPPDATA%\Harusaka\
//!   Studio\explorar`), que guarda solo las del índice actual;
//! - los paquetes, al pulsar «Instalar» o «Actualizar»: se comprueba el
//!   tamaño y la huella SHA-256 del índice, se guarda en una carpeta temporal
//!   y se instala con `harusaka.exe --install <archivo> --update`, el
//!   instalador de siempre. Lo vuelve a validar y pide confirmación con los
//!   permisos del widget; sin preguntar solo si es una versión más nueva de
//!   un widget instalado que no pide sitios de internet nuevos (ver
//!   `package` del motor).

use std::path::PathBuf;
use std::sync::Mutex;

use serde_json::{Value, json};

use crate::catalog::{self, ASSETS, REPO};
use crate::lang::Lang;

/// Como en el formato: `preview.png` de hasta 1 MB y paquetes de hasta 4 MB.
const MAX_PREVIEW: usize = 1 << 20;
const MAX_PACKAGE: usize = 4 << 20;

/// Lo que hace falta de cada widget del índice para descargarlo.
struct Entry {
    id: String,
    version: String,
    preview: Option<String>,
    package: String,
    sha256: [u8; 32],
    bytes: usize,
}

/// El último índice descargado.
static CATALOG: Mutex<Vec<Entry>> = Mutex::new(Vec::new());
/// Una instalación a la vez: el diálogo de confirmación es de Windows.
static INSTALLING: Mutex<()> = Mutex::new(());

/// Descarga el índice y devuelve la lista para la página, ya revisada.
pub fn load() -> Result<String, String> {
    let (entries, list) = parse(&catalog::index()?);
    prune_previews(&entries);
    *CATALOG.lock().unwrap_or_else(|e| e.into_inner()) = entries;
    Ok(json!({ "widgets": list }).to_string())
}

/// Revisa el índice: solo lo que se entiende y con límites. Lo que va a la
/// página se reescribe campo a campo, nunca el texto recibido tal cual.
fn parse(list: &[Value]) -> (Vec<Entry>, Vec<Value>) {
    let mut entries = Vec::new();
    let mut out = Vec::new();
    for w in list {
        if let Some((e, page)) = parse_widget(w)
            && !entries.iter().any(|x: &Entry| x.id == e.id)
        {
            entries.push(e);
            out.push(page);
        }
    }
    (entries, out)
}

fn parse_widget(w: &Value) -> Option<(Entry, Value)> {
    let text = |k: &str, max: usize| -> Option<String> {
        let s = w.get(k)?.as_str()?.trim();
        (!s.is_empty()).then(|| s.chars().take(max).collect())
    };
    let id = text("id", 100).filter(|i| catalog::valid_id(i))?;
    let version = text("version", 20).filter(|v| catalog::full_version(v))?;
    let name = text("name", 64)?;
    let pkg = w.get("package")?;
    let package = pkg
        .get("url")?
        .as_str()
        .filter(|u| is_asset(u, ".hwidget"))?
        .to_owned();
    let sha256 = hex32(pkg.get("sha256")?.as_str()?)?;
    let bytes = usize::try_from(pkg.get("bytes")?.as_u64()?).ok()?;
    if bytes == 0 || bytes > MAX_PACKAGE {
        return None;
    }
    let preview = w
        .get("preview")
        .and_then(Value::as_str)
        .filter(|u| is_asset(u, ".png"))
        .map(str::to_owned);
    let homepage = text("homepage", 300).filter(|u| is_web_link(u));
    let source = text("source", 300).filter(|u| u.starts_with(REPO) && is_web_link(u));
    let discussion = text("discussion", 300).filter(|u| is_discussion(u));
    // Los votos (⬆) de su hilo, que el catálogo copia una vez al día. Sin un
    // hilo válido no hay votos que enseñar.
    let votes = w
        .get("votes")
        .and_then(Value::as_u64)
        .filter(|n| discussion.is_some() && *n <= 10_000_000)
        .unwrap_or(0);
    let network: Vec<String> = w
        .get("network")
        .and_then(Value::as_array)
        .map(|l| {
            l.iter()
                .filter_map(Value::as_str)
                .filter(|d| {
                    d.len() <= 253
                        && d.bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
                })
                .take(16)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let size = w.get("size").and_then(|s| {
        let w = s.get("w")?.as_f64()?;
        let h = s.get("h")?.as_f64()?;
        (w > 0.0 && h > 0.0 && w < 10_000.0 && h < 10_000.0).then(|| json!({ "w": w, "h": h }))
    });
    let page = json!({
        "id": id,
        "translations": translations(w),
        "name": name,
        "version": version,
        "description": text("description", 300),
        "author": text("author", 64),
        "license": text("license", 64),
        "homepage": homepage,
        "source": source,
        "discussion": discussion,
        "votes": votes,
        "size": size,
        "action": w.get("action").and_then(Value::as_bool).unwrap_or(false),
        "network": network,
        "preview": preview.is_some(),
        "bytes": bytes,
    });
    let entry = Entry {
        id,
        version,
        preview,
        package,
        sha256,
        bytes,
    };
    Some((entry, page))
}

/// El nombre y la descripción en los idiomas de Harusaka, si el widget los
/// trae: `{ "es": { "name": …, "description": … } }`.
fn translations(w: &Value) -> Value {
    let mut out = serde_json::Map::new();
    for lang in [Lang::En, Lang::Es] {
        let Some(t) = w.get("translations").and_then(|t| t.get(lang.code())) else {
            continue;
        };
        let mut texts = serde_json::Map::new();
        for (k, max) in [("name", 64), ("description", 300)] {
            let text = t.get(k).and_then(Value::as_str).map(str::trim);
            if let Some(s) = text.filter(|s| !s.is_empty()) {
                texts.insert(k.into(), s.chars().take(max).collect::<String>().into());
            }
        }
        out.insert(lang.code().into(), texts.into());
    }
    out.into()
}

/// Un archivo de la release del catálogo, con un nombre sencillo.
fn is_asset(url: &str, ext: &str) -> bool {
    url.strip_prefix(ASSETS).is_some_and(|name| {
        name.ends_with(ext)
            && name.len() <= 160
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    })
}

/// El hilo de opiniones del widget: solo una discusión del repositorio del
/// catálogo (`<REPO>/discussions/<número>`).
fn is_discussion(url: &str) -> bool {
    url.strip_prefix(REPO)
        .and_then(|r| r.strip_prefix("/discussions/"))
        .is_some_and(|n| !n.is_empty() && n.len() <= 9 && n.bytes().all(|b| b.is_ascii_digit()))
}

fn is_web_link(url: &str) -> bool {
    url.starts_with("https://") && !url.chars().any(|c| c.is_whitespace() || c.is_control())
}

fn hex32(s: &str) -> Option<[u8; 32]> {
    if s.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(s.get(i * 2..i * 2 + 2)?, 16).ok()?;
    }
    Some(out)
}

// --- Vistas previas -----------------------------------------------------------

fn cache_dir() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    Some(
        PathBuf::from(base)
            .join("Harusaka")
            .join("Studio")
            .join("explorar"),
    )
}

fn preview_name(e: &Entry) -> String {
    format!("{}-{}.png", e.id, e.version)
}

/// Borra de la caché las vistas previas que ya no están en el índice.
fn prune_previews(entries: &[Entry]) {
    let Some(dir) = cache_dir() else { return };
    let keep: Vec<String> = entries.iter().map(preview_name).collect();
    let Ok(list) = std::fs::read_dir(&dir) else {
        return;
    };
    for f in list.filter_map(|f| f.ok()) {
        let name = f.file_name().to_string_lossy().into_owned();
        if !keep.contains(&name) {
            let _ = std::fs::remove_file(f.path());
        }
    }
}

/// La vista previa del widget `id` del índice: de la caché, o se descarga.
pub fn preview(id: &str) -> Option<Vec<u8>> {
    let (url, name) = {
        let catalog = CATALOG.lock().ok()?;
        let e = catalog.iter().find(|e| e.id == id)?;
        (e.preview.clone()?, preview_name(e))
    };
    let dir = cache_dir()?;
    let file = dir.join(&name);
    if let Ok(png) = std::fs::read(&file) {
        return Some(png);
    }
    let png = catalog::get(&url, MAX_PREVIEW, "image/png").ok()?;
    if !png.starts_with(b"\x89PNG\r\n\x1a\n") {
        return None;
    }
    // Primero a un nombre provisional: otra petición nunca lee una a medias.
    let _ = std::fs::create_dir_all(&dir);
    static PART: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = PART.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let part = dir.join(format!("{name}.{}-{n}.part", std::process::id()));
    if std::fs::write(&part, &png).is_ok() && std::fs::rename(&part, &file).is_err() {
        let _ = std::fs::remove_file(&part);
    }
    Some(png)
}

// --- Instalar -------------------------------------------------------------------

/// Descarga el paquete del widget `id`, lo comprueba contra el índice y lo
/// instala con `harusaka` (`--install <archivo> --update`), esperando a que
/// termine. El instalador enseña sus propios avisos (confirmación, errores
/// del paquete). Si aún no hay índice (actualizar uno sin
/// haber visto el catálogo), se descarga antes.
pub fn install(id: &str, harusaka: &std::path::Path) -> Result<(), String> {
    let find = || -> Option<(String, [u8; 32], usize, String)> {
        let catalog = CATALOG.lock().ok()?;
        let e = catalog.iter().find(|e| e.id == id)?;
        Some((
            e.package.clone(),
            e.sha256,
            e.bytes,
            format!("{}-{}.hwidget", e.id, e.version),
        ))
    };
    let found = match find() {
        Some(f) => Some(f),
        None => {
            load()?;
            find()
        }
    };
    let (url, sha, bytes, name) = found.ok_or(crate::lang::t(
        "that widget is no longer in the catalog",
        "ese widget ya no está en el catálogo",
    ))?;
    let _one = INSTALLING.lock().unwrap_or_else(|e| e.into_inner());
    let data = catalog::get(&url, MAX_PACKAGE, "application/octet-stream")?;
    if data.len() != bytes || sha256(&data)? != sha {
        return Err(crate::lang::t(
            "the downloaded file doesn’t match the one in the catalog",
            "el archivo descargado no coincide con el del catálogo",
        )
        .into());
    }
    // Una carpeta propia en la temporal, vaciada antes de cada instalación
    // (con el candado puesto, nadie más la usa).
    let dir = std::env::temp_dir().join("harusaka-explorar");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file = dir.join(name);
    std::fs::write(&file, &data).map_err(|e| e.to_string())?;
    let status = std::process::Command::new(harusaka)
        .arg("--install")
        .arg(&file)
        .arg("--update")
        .status();
    let _ = std::fs::remove_dir_all(&dir);
    match status {
        Ok(_) => Ok(()),
        Err(_) => Err(crate::tr!(
            "{} wasn’t found",
            "No se encontró {}",
            harusaka.display()
        )),
    }
}

fn sha256(data: &[u8]) -> Result<[u8; 32], String> {
    use windows::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
    let mut out = [0u8; 32];
    let status = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut out) };
    status.ok().map(|_| out).map_err(|e| {
        crate::tr!(
            "the checksum couldn’t be calculated: {e}",
            "no se pudo calcular la huella: {e}"
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn widget(id: &str) -> Value {
        json!({
            "id": id,
            "name": "Clock",
            "version": "1.0.1",
            "description": "La hora.",
            "author": "Harusaka",
            "license": "Apache-2.0",
            "homepage": null,
            "format": 1,
            "size": { "w": 260.0, "h": 120.0 },
            "action": false,
            "network": ["api.open-meteo.com"],
            "preview": format!("{ASSETS}{id}-1.0.1.png"),
            "source": format!("{REPO}/tree/main/widgets/{id}"),
            "discussion": format!("{REPO}/discussions/7"),
            "votes": 12,
            "package": {
                "url": format!("{ASSETS}{id}-1.0.1.hwidget"),
                "sha256": "baf06a3481e2a05e011badccf9cbb4e2f7db549b052d2ef296bc323b41ece81b",
                "bytes": 3658
            }
        })
    }

    #[test]
    fn reads_the_index() {
        let v = [
            widget("dev.a.clock"),
            widget("dev.a.clock"),
            widget("dev.b.x"),
        ];
        let (entries, page) = parse(&v);
        assert_eq!(entries.len(), 2, "sin repetidos");
        assert_eq!(page[0]["name"], "Clock");
        assert_eq!(page[0]["network"][0], "api.open-meteo.com");
        assert_eq!(page[0]["discussion"], format!("{REPO}/discussions/7"));
        assert_eq!(page[0]["votes"], 12);
        assert_eq!(entries[0].sha256[0], 0xba);
    }

    #[test]
    fn skips_bad_widgets() {
        let bad = |f: &dyn Fn(&mut Value)| {
            let mut w = widget("dev.a.clock");
            f(&mut w);
            parse_widget(&w).is_none()
        };
        assert!(bad(&|w| w["id"] = json!("Mayus.Id")));
        assert!(bad(&|w| w["version"] = json!("1.0")));
        assert!(bad(
            &|w| w["package"]["url"] = json!("https://evil.example/x.hwidget")
        ));
        assert!(bad(
            &|w| w["package"]["url"] = json!(format!("{ASSETS}../x.hwidget"))
        ));
        assert!(bad(&|w| w["package"]["sha256"] = json!("abc")));
        assert!(bad(&|w| w["package"]["bytes"] = json!(5 << 20)));
        // Lo opcional que no vale se quita, sin descartar el widget.
        let mut w = widget("dev.a.clock");
        w["preview"] = json!("https://evil.example/p.png");
        w["homepage"] = json!("javascript:alert(1)");
        w["discussion"] = json!("https://github.com/otro/repo/discussions/7");
        w["votes"] = json!(-3);
        let (e, page) = parse_widget(&w).unwrap();
        assert!(e.preview.is_none());
        assert_eq!(page["homepage"], Value::Null);
        assert_eq!(page["discussion"], Value::Null);
        assert_eq!(page["votes"], 0);
        for bad in [
            "/discussions/",
            "/discussions/7?x",
            "/discussions/../issues",
            "/issues/7",
        ] {
            assert!(!is_discussion(&format!("{REPO}{bad}")), "{bad}");
        }
        assert!(is_discussion(&format!("{REPO}/discussions/12")));
    }

    #[test]
    fn hashes() {
        let h = sha256(b"abc").unwrap();
        assert_eq!(
            h,
            hex32("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad").unwrap()
        );
    }
}
