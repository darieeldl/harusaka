//! El catálogo de widgets de la comunidad: el repositorio
//! `darieeldl/harusaka-widgets`, cuyos widgets aceptados se publican en su
//! release `catalogo` junto con `indice.json`, el índice.
//!
//! Lo comparten dos programas, sin depender de nada más de ninguno:
//! - Harusaka, en el proceso hijo `--check-update`, que una vez al día
//!   apunta la versión publicada de cada widget (ver `update`);
//! - Studio, en «Widgets» (lo incluye con `#[path]`, ver `studio/src/explore.rs`).
//!
//! Todo es anónimo: solo se descargan archivos públicos, sin cuentas ni
//! tokens. Se usa WinHTTP del sistema y solo se piden URL del catálogo;
//! GitHub las redirige a su servidor de archivos, y solo se siguen
//! redirecciones HTTPS a [`HOSTS`], comprobadas a mano.

use serde_json::Value;

/// El índice del catálogo.
pub const INDEX_URL: &str =
    "https://github.com/darieeldl/harusaka-widgets/releases/download/catalogo/indice.json";
/// Paquetes y vistas previas: solo de la release del catálogo (Studio).
#[allow(dead_code)]
pub const ASSETS: &str =
    "https://github.com/darieeldl/harusaka-widgets/releases/download/catalogo/";
/// Código de cada widget y página para proponer uno (Studio).
#[allow(dead_code)]
pub const REPO: &str = "https://github.com/darieeldl/harusaka-widgets";
/// Servidores a los que se conecta: GitHub y aquellos a los que redirige
/// las descargas de una release.
pub const HOSTS: [&str; 3] = [
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
];
const MAX_REDIRECTS: usize = 4;
const MAX_INDEX: usize = 1 << 20;
/// Widgets del índice que se leen, como máximo.
pub const MAX_WIDGETS: usize = 2000;
/// La versión del índice que se entiende.
const CATALOG_VERSION: u64 = 1;

/// Descarga el índice y devuelve su lista de widgets, sin revisar cada uno
/// (eso lo hace quien la usa, con lo que necesita).
pub fn index() -> Result<Vec<Value>, String> {
    let body = get(INDEX_URL, MAX_INDEX, "application/json")?;
    let v: Value = serde_json::from_slice(&body)
        .map_err(|_| crate::lang::t("the index isn’t valid JSON", "el índice no es JSON válido"))?;
    if v.get("catalog").and_then(Value::as_u64) != Some(CATALOG_VERSION) {
        return Err(crate::lang::t(
            "the catalog is for a newer version: update Harusaka",
            "el catálogo es de una versión más nueva: actualiza Harusaka",
        )
        .into());
    }
    let mut list = match v.get("widgets") {
        Some(Value::Array(l)) => l.clone(),
        _ => {
            return Err(crate::lang::t(
                "the index has no widget list",
                "el índice no tiene lista de widgets",
            )
            .into());
        }
    };
    list.truncate(MAX_WIDGETS);
    Ok(list)
}

/// Como `widget::valid_id` del motor: dominio invertido en minúsculas.
pub fn valid_id(id: &str) -> bool {
    let parts: Vec<&str> = id.split('.').collect();
    id.len() <= 100
        && parts.len() >= 2
        && parts.iter().all(|p| {
            !p.is_empty()
                && p.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
        })
}

/// Una versión `x.y.z`, como número para compararla. El catálogo las exige
/// con tres partes; las de un widget instalado pueden tener menos (`1.2` es
/// `1.2.0`).
pub fn version(v: &str) -> Option<[u32; 3]> {
    let mut out = [0; 3];
    for (n, part) in v.trim().split('.').enumerate() {
        if n == 3 || part.is_empty() || part.len() > 6 || !part.bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }
        out[n] = part.parse().ok()?;
    }
    Some(out)
}

/// `x.y.z` con las tres partes, como exige el catálogo.
pub fn full_version(v: &str) -> bool {
    v.split('.').count() == 3 && version(v).is_some()
}

// --- Red ---------------------------------------------------------------------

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

fn is_web_link(url: &str) -> bool {
    url.starts_with("https://") && !url.chars().any(|c| c.is_whitespace() || c.is_control())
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
/// 200 de hasta `max` bytes, tal como llega (sin pedir compresión).
pub fn get(url: &str, max: usize, accept: &str) -> Result<Vec<u8>, String> {
    let mut url = url.to_owned();
    for _ in 0..=MAX_REDIRECTS {
        let (host, path) = split_url(&url).ok_or(crate::lang::t(
            "address not allowed",
            "dirección no permitida",
        ))?;
        match unsafe { request(&host, &path, max, accept)? } {
            Reply::Body(b) => return Ok(b),
            Reply::Redirect(to) => url = to,
        }
    }
    Err(crate::lang::t("too many redirects", "demasiadas redirecciones").into())
}

enum Reply {
    Body(Vec<u8>),
    Redirect(String),
}

unsafe fn request(host: &str, path: &str, max: usize, accept: &str) -> Result<Reply, String> {
    use windows::Win32::Networking::WinHttp::*;
    use windows::core::{HSTRING, PCWSTR, w};
    let err = |e: windows::core::Error| match e.code().0 as u32 & 0xFFFF {
        12002 => crate::lang::t(
            "it took too long to respond. Are you connected to the internet?",
            "tardó demasiado en responder. ¿Hay conexión a internet?",
        )
        .to_owned(),
        12007 | 12029 => crate::lang::t(
            "there’s no internet connection",
            "no hay conexión a internet",
        )
        .to_owned(),
        _ => e.message(),
    };
    unsafe {
        let session = Handle::new(WinHttpOpen(
            w!("Harusaka"),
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
            return Err(crate::tr!(
                "the server responded {status}",
                "el servidor respondió {status}"
            ));
        }

        let mut body = Vec::new();
        loop {
            let mut avail = 0u32;
            WinHttpQueryDataAvailable(request.0, &mut avail).map_err(err)?;
            if avail == 0 {
                break;
            }
            if body.len() + avail as usize > max {
                return Err(crate::tr!(
                    "the file is over {} KB",
                    "el archivo supera {} KB",
                    max / 1024
                ));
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
    fn versions_and_ids() {
        assert_eq!(version("1.10.0"), Some([1, 10, 0]));
        assert_eq!(version("2"), Some([2, 0, 0]));
        assert!(version("1.10.0") > version("1.9.9"));
        for bad in ["", "1..2", "1.2.3.4", "1.2-beta", "v1.0.0"] {
            assert_eq!(version(bad), None, "{bad}");
        }
        assert!(full_version("1.0.1"));
        assert!(!full_version("1.0"));
        assert!(valid_id("dev.harusaka.clock"));
        assert!(!valid_id("Dev.x"));
        assert!(!valid_id("clock"));
    }
}
