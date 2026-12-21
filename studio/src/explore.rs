//! «Explorar»: el catálogo de widgets de la comunidad.
//!
//! El catálogo es el repositorio `darieeldl/harusaka-widgets`: cada widget
//! aceptado se publica en su release `catalogo`, junto con `indice.json`, el
//! índice que se descarga aquí. Todo es anónimo: Studio no envía nada del
//! usuario ni guarda cuentas o tokens.
//!
//! Lo hace Studio, que no es residente, con WinHTTP del sistema y en hilos
//! aparte para no parar la ventana:
//! - el índice, al abrir «Explorar» (hasta [`MAX_INDEX`]);
//! - las vistas previas, en una caché en disco (`%LOCALAPPDATA%\Harusaka\
//!   Studio\explorar`), que guarda solo las del índice actual;
//! - los paquetes, al pulsar «Instalar»: se comprueba el tamaño y la huella
//!   SHA-256 del índice, se guarda en una carpeta temporal y se instala con
//!   `harusaka.exe --install <archivo>`, el instalador de siempre, que lo
//!   vuelve a validar y pide confirmación con los permisos del widget.
//!
//! Solo se piden URL del catálogo; GitHub las redirige a su servidor de
//! archivos, y solo se siguen redirecciones HTTPS a [`HOSTS`].

use std::path::PathBuf;
use std::sync::Mutex;

use serde_json::{Value, json};

/// El índice del catálogo.
pub const INDEX_URL: &str =
    "https://github.com/darieeldl/harusaka-widgets/releases/download/catalogo/indice.json";
/// Paquetes y vistas previas: solo de la release del catálogo.
const ASSETS: &str = "https://github.com/darieeldl/harusaka-widgets/releases/download/catalogo/";
/// Código de cada widget y página para proponer uno.
const REPO: &str = "https://github.com/darieeldl/harusaka-widgets";
/// Servidores a los que se conecta: GitHub y aquellos a los que redirige
/// las descargas de una release.
const HOSTS: [&str; 3] = [
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
];
const MAX_REDIRECTS: usize = 4;
const MAX_INDEX: usize = 1 << 20;
const MAX_WIDGETS: usize = 2000;
/// Como en el formato: `preview.png` de hasta 1 MB y paquetes de hasta 4 MB.
const MAX_PREVIEW: usize = 1 << 20;
const MAX_PACKAGE: usize = 4 << 20;
/// La versión del índice que se entiende.
const CATALOG_VERSION: u64 = 1;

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
    let body = get(INDEX_URL, MAX_INDEX, "application/json")?;
    let v: Value = serde_json::from_slice(&body).map_err(|_| "el índice no es JSON válido")?;
    let (entries, list) = parse(&v)?;
    prune_previews(&entries);
    *CATALOG.lock().unwrap_or_else(|e| e.into_inner()) = entries;
    Ok(json!({ "widgets": list }).to_string())
}

/// Revisa el índice: solo lo que se entiende y con límites. Lo que va a la
/// página se reescribe campo a campo, nunca el texto recibido tal cual.
fn parse(v: &Value) -> Result<(Vec<Entry>, Vec<Value>), String> {
    if v.get("catalog").and_then(Value::as_u64) != Some(CATALOG_VERSION) {
        return Err("el catálogo es de una versión más nueva: actualiza Harusaka".into());
    }
    let list = v
        .get("widgets")
        .and_then(Value::as_array)
        .ok_or("el índice no tiene lista de widgets")?;
    let mut entries = Vec::new();
    let mut out = Vec::new();
    for w in list.iter().take(MAX_WIDGETS) {
        if let Some((e, page)) = parse_widget(w)
            && !entries.iter().any(|x: &Entry| x.id == e.id)
        {
            entries.push(e);
            out.push(page);
        }
    }
    Ok((entries, out))
}

fn parse_widget(w: &Value) -> Option<(Entry, Value)> {
    let text = |k: &str, max: usize| -> Option<String> {
        let s = w.get(k)?.as_str()?.trim();
        (!s.is_empty()).then(|| s.chars().take(max).collect())
    };
    let id = text("id", 100).filter(|i| valid_id(i))?;
    let version = text("version", 20).filter(|v| version_ok(v))?;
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
        "name": name,
        "version": version,
        "description": text("description", 300),
        "author": text("author", 64),
        "license": text("license", 64),
        "homepage": homepage,
        "source": source,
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

/// Como `widget::valid_id` del motor: dominio invertido en minúsculas.
fn valid_id(id: &str) -> bool {
    let parts: Vec<&str> = id.split('.').collect();
    id.len() <= 100
        && parts.len() >= 2
        && parts.iter().all(|p| {
            !p.is_empty()
                && p.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
        })
}

/// `x.y.z` con cifras (lo que exige el catálogo para comparar versiones).
fn version_ok(v: &str) -> bool {
    let parts: Vec<&str> = v.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.len() <= 6 && p.bytes().all(|b| b.is_ascii_digit()))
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
    let png = get(&url, MAX_PREVIEW, "image/png").ok()?;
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
/// instala con `harusaka` (`--install`), esperando a que termine. El
/// instalador enseña sus propios avisos (confirmación, errores del paquete).
pub fn install(id: &str, harusaka: &std::path::Path) -> Result<(), String> {
    let (url, sha, bytes, name) = {
        let catalog = CATALOG.lock().map_err(|_| "catálogo no disponible")?;
        let e = catalog
            .iter()
            .find(|e| e.id == id)
            .ok_or("ese widget ya no está en el catálogo")?;
        (
            e.package.clone(),
            e.sha256,
            e.bytes,
            format!("{}-{}.hwidget", e.id, e.version),
        )
    };
    let _one = INSTALLING.lock().unwrap_or_else(|e| e.into_inner());
    let data = get(&url, MAX_PACKAGE, "application/octet-stream")?;
    if data.len() != bytes || sha256(&data)? != sha {
        return Err("el archivo descargado no coincide con el del catálogo".into());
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
        .status();
    let _ = std::fs::remove_dir_all(&dir);
    match status {
        Ok(_) => Ok(()),
        Err(_) => Err(format!("No se encontró {}", harusaka.display())),
    }
}

fn sha256(data: &[u8]) -> Result<[u8; 32], String> {
    use windows::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
    let mut out = [0u8; 32];
    let status = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut out) };
    status
        .ok()
        .map(|_| out)
        .map_err(|e| format!("no se pudo calcular la huella: {e}"))
}

// --- Red ---------------------------------------------------------------------------

/// Manejador de WinHTTP que se cierra al soltarlo.
struct Handle(*mut core::ffi::c_void);

impl Handle {
    fn new(h: *mut core::ffi::c_void) -> Result<Self, String> {
        if h.is_null() {
            Err(windows::core::Error::from_thread().to_string())
        } else {
            Ok(Self(h))
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::Networking::WinHttp::WinHttpCloseHandle(self.0);
        }
    }
}

/// `(servidor, ruta)` de una URL HTTPS al puerto 443 de uno de [`HOSTS`].
fn split_url(url: &str) -> Option<(String, String)> {
    let rest = url.strip_prefix("https://")?;
    if !is_web_link(url) {
        return None;
    }
    let (host, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let host = host.to_ascii_lowercase();
    HOSTS
        .contains(&host.as_str())
        .then(|| (host, path.to_owned()))
}

/// GET con WinHTTP: solo HTTPS a [`HOSTS`], sin cookies, siguiendo a mano
/// hasta [`MAX_REDIRECTS`] redirecciones que se comprueban igual. Respuesta
/// 200 de hasta `max` bytes.
fn get(url: &str, max: usize, accept: &str) -> Result<Vec<u8>, String> {
    let mut url = url.to_owned();
    for _ in 0..=MAX_REDIRECTS {
        let (host, path) = split_url(&url).ok_or("dirección no permitida")?;
        match unsafe { request(&host, &path, max, accept)? } {
            Reply::Body(b) => return Ok(b),
            Reply::Redirect(to) => url = to,
        }
    }
    Err("demasiadas redirecciones".into())
}

enum Reply {
    Body(Vec<u8>),
    Redirect(String),
}

unsafe fn request(host: &str, path: &str, max: usize, accept: &str) -> Result<Reply, String> {
    use windows::Win32::Networking::WinHttp::*;
    use windows::core::{HSTRING, PCWSTR, w};
    let err = |e: windows::core::Error| match e.code().0 as u32 & 0xFFFF {
        12002 => "tardó demasiado en responder. ¿Hay conexión a internet?".to_owned(),
        12007 | 12029 => "no hay conexión a internet".to_owned(),
        _ => e.message(),
    };
    unsafe {
        let session = Handle::new(WinHttpOpen(
            w!("Harusaka Studio"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ))?;
        // Resolver, conectar, enviar y recibir: 10, 10, 10 y 20 s.
        WinHttpSetTimeouts(session.0, 10_000, 10_000, 10_000, 20_000).map_err(err)?;
        let set = |h: &Handle, option: u32, value: u32| {
            WinHttpSetOption(Some(h.0), option, Some(&value.to_ne_bytes()))
        };
        let _ = set(
            &session,
            WINHTTP_OPTION_SECURE_PROTOCOLS,
            WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2 | WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3,
        );
        let connect = Handle::new(WinHttpConnect(
            session.0,
            &HSTRING::from(host),
            INTERNET_DEFAULT_HTTPS_PORT,
            0,
        ))?;
        let request = Handle::new(WinHttpOpenRequest(
            connect.0,
            w!("GET"),
            &HSTRING::from(path),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        set(
            &request,
            WINHTTP_OPTION_REDIRECT_POLICY,
            WINHTTP_OPTION_REDIRECT_POLICY_NEVER,
        )
        .map_err(err)?;
        let _ = set(
            &request,
            WINHTTP_OPTION_DISABLE_FEATURE,
            WINHTTP_DISABLE_COOKIES,
        );
        let headers: Vec<u16> = format!("Accept: {accept}\r\n").encode_utf16().collect();
        WinHttpSendRequest(request.0, Some(&headers), None, 0, 0, 0).map_err(err)?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(err)?;

        let mut status = 0u32;
        let mut len = size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&mut status as *mut u32).cast()),
            &mut len,
            std::ptr::null_mut(),
        )
        .map_err(err)?;
        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            let mut buf = vec![0u16; 2048];
            let mut len = (buf.len() * 2) as u32;
            WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_LOCATION,
                PCWSTR::null(),
                Some(buf.as_mut_ptr().cast()),
                &mut len,
                std::ptr::null_mut(),
            )
            .map_err(err)?;
            buf.truncate(len as usize / 2);
            return Ok(Reply::Redirect(String::from_utf16_lossy(&buf)));
        }
        if status != 200 {
            return Err(format!("el servidor respondió {status}"));
        }

        let mut body = Vec::new();
        loop {
            let mut avail = 0u32;
            WinHttpQueryDataAvailable(request.0, &mut avail).map_err(err)?;
            if avail == 0 {
                break;
            }
            if body.len() + avail as usize > max {
                return Err(format!("el archivo supera {} KB", max / 1024));
            }
            let start = body.len();
            body.resize(start + avail as usize, 0);
            let mut read = 0u32;
            WinHttpReadData(
                request.0,
                body[start..].as_mut_ptr().cast(),
                avail,
                &mut read,
            )
            .map_err(err)?;
            body.truncate(start + read as usize);
        }
        Ok(Reply::Body(body))
    }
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
            "package": {
                "url": format!("{ASSETS}{id}-1.0.1.hwidget"),
                "sha256": "baf06a3481e2a05e011badccf9cbb4e2f7db549b052d2ef296bc323b41ece81b",
                "bytes": 3658
            }
        })
    }

    #[test]
    fn reads_the_index() {
        let v = json!({ "catalog": 1, "widgets": [widget("dev.a.clock"), widget("dev.a.clock"), widget("dev.b.x")] });
        let (entries, page) = parse(&v).unwrap();
        assert_eq!(entries.len(), 2, "sin repetidos");
        assert_eq!(page[0]["name"], "Clock");
        assert_eq!(page[0]["network"][0], "api.open-meteo.com");
        assert_eq!(entries[0].sha256[0], 0xba);
        assert!(parse(&json!({ "catalog": 2, "widgets": [] })).is_err());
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
        let (e, page) = parse_widget(&w).unwrap();
        assert!(e.preview.is_none());
        assert_eq!(page["homepage"], Value::Null);
    }

    #[test]
    fn only_allowed_hosts() {
        assert_eq!(
            split_url("https://github.com/a/b").map(|p| p.0),
            Some("github.com".into())
        );
        assert!(split_url("https://release-assets.githubusercontent.com/x?y=1").is_some());
        assert!(split_url("http://github.com/a").is_none());
        assert!(split_url("https://github.com.evil.example/a").is_none());
        assert!(split_url("https://github.com:444/a").is_none());
        assert!(split_url("https://user@github.com/a").is_none());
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
