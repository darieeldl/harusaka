//! Proveedor `http-json`: datos de la red (clima, cotizaciones…) para los
//! widgets que tienen permiso.
//!
//! La petición la hace un proceso hijo de corta vida (`harusaka.exe --fetch
//! <carpeta del widget> <fuente>`), nunca el residente:
//!
//! - HTTPS carga en el proceso la pila TLS de Windows (schannel, cripto…),
//!   que no se descarga después; en el hijo, esa memoria se va con él.
//! - Una petición puede tardar o no responder: el residente no espera a
//!   nadie y los widgets nunca se congelan.
//! - El hijo no es un descargador genérico: vuelve a leer y validar el
//!   `widget.json` de la carpeta, y solo pide la URL que declara esa fuente,
//!   si su dominio está en `permissions.network`. Vuelve a analizar la URL
//!   con WinHTTP y comprueba que el dominio es el mismo. No sigue
//!   redirecciones (podrían llevar a otro dominio) ni guarda cookies.
//!
//! El hijo saca de la respuesta solo los campos declarados, ya escritos como
//! texto, los guarda en una caché en disco
//! (`%LOCALAPPDATA%\Harusaka\red\<clave>.txt`) y avisa a la ventana
//! anfitriona. El residente lee ese archivo pequeño: no analiza la
//! respuesta ni tiene código de red. Al arrancar, los widgets enseñan
//! enseguida el último dato guardado.
//!
//! Formato de la caché: `HNET1` y una línea por campo, en el orden
//! declarado. La clave depende de la URL y de los campos (con sus filtros),
//! así que cambiar el widget no reutiliza datos que ya no corresponden.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::SystemTime;

use serde_json::Value;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

use crate::widget::{self, HttpField, HttpSpec};

pub const FETCH_FLAG: &str = "--fetch";
/// Texto de un campo sin dato (aún no hay respuesta, o no está en ella).
pub const NO_DATA: &str = "—";
/// Respuesta de la red, como máximo (§7 del formato).
const MAX_RESPONSE: usize = 256 * 1024;
/// Caracteres de cada valor, como máximo.
const MAX_VALUE: usize = 256;
const CACHE_MAGIC: &str = "HNET1";
/// Un archivo de caché mayor no es nuestro: 32 campos de 256 caracteres
/// caben de sobra.
const MAX_CACHE_BYTES: u64 = 64 * 1024;
/// Ajustes que recibe el hijo, como mucho (8 ajustes caben en ~1 KB).
const MAX_SETTINGS_ARG: usize = 4096;

/// Clave de una fuente: un hash (FNV-1a de 64 bits) de la URL y de los
/// campos con sus filtros. Dos fuentes iguales (p. ej. las copias de un
/// widget) comparten clave, petición y caché.
pub fn key(spec: &HttpSpec) -> u64 {
    let mut text = spec.url.clone();
    for f in &spec.fields {
        text.push('\n');
        text.push_str(&f.name);
        text.push('\t');
        text.push_str(&f.path.join("."));
        text.push('\t');
        if let Some(d) = f.decimals {
            text.push_str(&d.to_string());
        }
        text.push('\t');
        text.push(if f.percent { '%' } else { '-' });
        for (k, v) in &f.map {
            text.push('\t');
            text.push_str(k);
            text.push('=');
            text.push_str(v);
        }
    }
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

fn cache_dir() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    Some(PathBuf::from(base).join("Harusaka").join("red"))
}

fn cache_name(key: u64) -> String {
    format!("{key:016x}.txt")
}

fn cache_path(spec: &HttpSpec) -> Option<PathBuf> {
    Some(cache_dir()?.join(cache_name(key(spec))))
}

/// Borra las cachés que no usa ninguna fuente en marcha (`keep`: sus
/// claves), p. ej. la de una ciudad que ya no tiene ninguna copia. Solo al
/// cargar los widgets. Lo de menos de 2 min se deja: puede ser de un hijo
/// que aún está escribiendo.
pub fn prune_cache(keep: &[u64]) {
    let Some(dir) = cache_dir() else { return };
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return;
    };
    let keep: Vec<String> = keep.iter().map(|&k| cache_name(k)).collect();
    let old = |e: &std::fs::DirEntry| {
        e.metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age.as_secs() >= 120)
    };
    for e in entries.flatten() {
        let name = e.file_name();
        let ours = name.to_str().is_some_and(|n| keep.iter().any(|k| k == n));
        if !ours && e.file_type().is_ok_and(|t| t.is_file()) && old(&e) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// Valores guardados de `spec` y cuándo se guardaron, si hay caché válida.
pub fn read_cache(spec: &HttpSpec) -> Option<(Vec<String>, SystemTime)> {
    let path = cache_path(spec)?;
    let meta = std::fs::metadata(&path).ok()?;
    if meta.len() > MAX_CACHE_BYTES {
        return None;
    }
    let text = std::fs::read_to_string(&path).ok()?;
    Some((
        parse_cache(&text, spec.fields.len())?,
        meta.modified().ok()?,
    ))
}

/// Fecha de la caché de `spec`, sin leerla: para saber si cambió.
pub fn cache_stamp(spec: &HttpSpec) -> Option<SystemTime> {
    std::fs::metadata(cache_path(spec)?).ok()?.modified().ok()
}

fn parse_cache(text: &str, fields: usize) -> Option<Vec<String>> {
    let mut lines = text.split('\n');
    if lines.next()? != CACHE_MAGIC {
        return None;
    }
    let values: Vec<String> = lines.take(fields).map(str::to_owned).collect();
    (values.len() == fields).then_some(values)
}

fn write_cache(spec: &HttpSpec, values: &[String]) -> std::io::Result<()> {
    let path = cache_path(spec).ok_or(std::io::ErrorKind::NotFound)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut text = String::from(CACHE_MAGIC);
    for v in values {
        text.push('\n');
        text.push_str(v);
    }
    // Aparte y con cambio de nombre: el residente nunca lee uno a medias.
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, &path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// Lanza el proceso hijo que pide la fuente `source` del widget de la
/// carpeta `dir`, con los ajustes de la copia (`settings`, en JSON). No
/// espera: avisará con un mensaje al terminar.
pub fn spawn(dir: &Path, source: &str, settings: &str) -> Option<Child> {
    let exe = std::env::current_exe().ok()?;
    Command::new(exe)
        .arg(FETCH_FLAG)
        .arg(dir)
        .arg(source)
        .arg(settings)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW.0)
        .spawn()
        .ok()
}

// --- En el residente ---------------------------------------------------------

/// Una fuente `http-json` en marcha: los valores de la caché y el proceso
/// hijo, si hay uno pidiendo. Lo comparten las fuentes iguales.
pub struct HttpProvider {
    spec: HttpSpec,
    /// Carpeta del widget, para el hijo.
    dir: PathBuf,
    source: String,
    /// Ajustes de la copia, en JSON, para el hijo.
    settings: String,
    every_ms: u32,
    values: Vec<String>,
    nums: Vec<f32>,
    /// Fecha de la caché leída.
    stamp: Option<SystemTime>,
    child: Option<Child>,
}

impl HttpProvider {
    pub fn new(
        spec: HttpSpec,
        dir: PathBuf,
        source: String,
        settings: String,
        every_ms: u32,
    ) -> Self {
        let n = spec.fields.len();
        let mut p = Self {
            spec,
            dir,
            source,
            settings,
            every_ms,
            values: vec![NO_DATA.into(); n],
            nums: vec![f32::NAN; n],
            stamp: None,
            child: None,
        };
        p.reload_cache();
        p
    }

    pub fn get(&self, field: usize) -> &str {
        &self.values[field]
    }

    pub fn num(&self, field: usize) -> f32 {
        self.nums[field]
    }

    /// Vuelve a leer la caché si cambió desde la última vez. Devuelve la
    /// máscara de campos cuyo texto cambió.
    pub fn reload_cache(&mut self) -> u64 {
        let stamp = cache_stamp(&self.spec);
        if stamp.is_none() || stamp == self.stamp {
            return 0;
        }
        let Some((values, stamp)) = read_cache(&self.spec) else {
            return 0;
        };
        self.stamp = Some(stamp);
        let mut mask = 0;
        for (i, v) in values.into_iter().enumerate() {
            if self.values[i] != v {
                mask |= 1 << i;
                self.nums[i] = percent(&v);
                self.values[i] = v;
            }
        }
        mask
    }

    /// Si el dato guardado ya tiene `every` de antigüedad (o no hay), lanza
    /// el hijo que lo pide. Devuelve la máscara (siempre 0: los valores
    /// llegan después, con el aviso del hijo) y cuándo volver a mirar.
    pub fn update(&mut self) -> (u64, u32) {
        let every = std::time::Duration::from_millis(u64::from(self.every_ms));
        let age = self
            .stamp
            .and_then(|s| SystemTime::now().duration_since(s).ok())
            .unwrap_or(every);
        if age < every {
            let wait = (every - age).as_millis() as u32;
            return (0, wait.max(1000));
        }
        // Un hijo anterior que aún no terminó (WinHTTP corta a los ~45 s
        // como mucho): no se lanza otro.
        let busy = self
            .child
            .as_mut()
            .is_some_and(|c| matches!(c.try_wait(), Ok(None)));
        if !busy {
            self.child = spawn(&self.dir, &self.source, &self.settings);
        }
        (0, self.every_ms)
    }

    /// La hora cambió: nada que recalcular (la antigüedad se mide en cada
    /// `update`).
    pub fn invalidate(&mut self) {}
}

/// El valor como porcentaje para `bar` y `ring`, de 0 a 100 (o NaN).
fn percent(v: &str) -> f32 {
    match v.trim().parse::<f32>() {
        Ok(x) if x.is_finite() => x.clamp(0.0, 100.0),
        _ => f32::NAN,
    }
}

// --- Valores ---------------------------------------------------------------

/// El valor de `field` en `json`, ya como texto: la ruta, después
/// `decimals` (solo con números) y por último `map`. Lo que no está, o es
/// una lista o un objeto, es [`NO_DATA`].
pub fn extract(json: &Value, field: &HttpField) -> String {
    let mut v = json;
    for part in &field.path {
        let next = match v {
            Value::Object(o) => o.get(part),
            Value::Array(a) => part.parse::<usize>().ok().and_then(|i| a.get(i)),
            _ => None,
        };
        match next {
            Some(n) => v = n,
            None => return NO_DATA.into(),
        }
    }
    let text = match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => match (field.decimals, n.as_f64()) {
            (Some(d), Some(x)) => round(x, d),
            _ => n.to_string(),
        },
        Value::Bool(b) => b.to_string(),
        Value::Null | Value::Array(_) | Value::Object(_) => return NO_DATA.into(),
    };
    let text = field
        .map
        .iter()
        .find(|(k, _)| *k == text)
        .map_or(text, |(_, v)| v.clone());
    clean(&text)
}

/// `x` con `d` decimales; sin «-0» (un -0,3 redondeado a 0 es «0»).
fn round(x: f64, d: u8) -> String {
    let s = format!("{x:.*}", usize::from(d));
    if s.starts_with('-') && s[1..].bytes().all(|b| b == b'0' || b == b'.') {
        s[1..].to_owned()
    } else {
        s
    }
}

/// Sin caracteres de control (romperían la caché, una línea por campo) y
/// con [`MAX_VALUE`] caracteres como mucho.
fn clean(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MAX_VALUE)
        .collect()
}

// --- En el proceso hijo ------------------------------------------------------

/// Proceso hijo `--fetch <carpeta> <fuente> [ajustes]`: valida el widget,
/// pide la URL, guarda los campos y avisa al residente. Ante cualquier
/// error no escribe nada: el widget sigue con el último dato y se reintenta.
pub fn fetch_here(dir: &Path, source: &str, settings: Option<&str>) {
    // El error solo serviría para diagnosticar: el hijo no tiene dónde
    // enseñarlo, y el widget sigue con el último dato.
    let _ = fetch(dir, source, settings.unwrap_or("{}"));
}

fn fetch(dir: &Path, source: &str, settings: &str) -> Result<(), String> {
    let spec = load_spec(dir, source, settings)?;
    let body = unsafe { get(&spec)? };
    let json: Value = serde_json::from_slice(&body).map_err(|e| format!("JSON no válido: {e}"))?;
    let values: Vec<String> = spec.fields.iter().map(|f| extract(&json, f)).collect();
    write_cache(&spec, &values).map_err(|e| format!("caché: {e}"))?;
    notify_resident();
    Ok(())
}

/// La fuente `source` del `widget.json` de `dir` con los ajustes `settings`
/// (el JSON de los ajustes de una copia), si el widget es válido y la fuente
/// es `http-json`. Los ajustes se validan como en el residente: lo que no
/// encaja con su declaración se cambia por el valor por defecto, y nunca
/// cambian el dominio (la carga y `http_for` lo comprueban).
fn load_spec(dir: &Path, source: &str, settings: &str) -> Result<HttpSpec, String> {
    let path = dir.join("widget.json");
    let len = std::fs::metadata(&path).map_err(|e| e.to_string())?.len();
    if len > widget::MAX_JSON_BYTES {
        return Err("widget.json demasiado grande".into());
    }
    let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let w = widget::load(&text)?;
    if settings.len() > MAX_SETTINGS_ARG {
        return Err("ajustes demasiado largos".into());
    }
    let saved: serde_json::Map<String, Value> =
        serde_json::from_str(settings).map_err(|e| format!("ajustes: {e}"))?;
    let vals = crate::settings::values(&w.settings, &saved);
    let src = w
        .sources
        .iter()
        .position(|s| s.name == source)
        .ok_or("no hay una fuente con ese nombre")?;
    let spec = w
        .http_for(src, &vals)
        .ok_or("no es una fuente http-json o su URL no vale")?;
    // Doble comprobación: la carga y `http_for` ya lo exigen.
    if !widget::host_allowed(&spec.host, &w.network) {
        return Err("dominio sin permiso".into());
    }
    Ok(spec)
}

fn notify_resident() {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW};
    unsafe {
        if let Ok(host) = FindWindowW(crate::HOST_CLASS, None) {
            let _ = PostMessageW(Some(host), crate::NET_MSG, WPARAM(0), LPARAM(0));
        }
    }
}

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

/// GET de la URL de `spec` con WinHTTP. Solo HTTPS al puerto 443 y al
/// dominio ya comprobado; sin redirecciones ni cookies; respuesta 200 de
/// hasta [`MAX_RESPONSE`] bytes, tal como llega: sin pedir compresión, el
/// límite se aplica a lo que de verdad se recibe.
pub(crate) unsafe fn get(spec: &HttpSpec) -> Result<Vec<u8>, String> {
    use windows::Win32::Networking::WinHttp::*;
    use windows::core::{HSTRING, PCWSTR, w};
    let wide: Vec<u16> = spec.url.encode_utf16().collect();
    let mut parts = URL_COMPONENTS {
        dwStructSize: size_of::<URL_COMPONENTS>() as u32,
        dwSchemeLength: u32::MAX,
        dwHostNameLength: u32::MAX,
        dwUserNameLength: u32::MAX,
        dwPasswordLength: u32::MAX,
        dwUrlPathLength: u32::MAX,
        dwExtraInfoLength: u32::MAX,
        ..Default::default()
    };
    unsafe {
        WinHttpCrackUrl(&wide, 0, &mut parts).map_err(|e| e.to_string())?;
        let slice = |p: windows::core::PWSTR, n: u32| -> String {
            if p.is_null() || n == 0 {
                String::new()
            } else {
                String::from_utf16_lossy(std::slice::from_raw_parts(p.0, n as usize))
            }
        };
        let host = slice(parts.lpszHostName, parts.dwHostNameLength).to_ascii_lowercase();
        if parts.nScheme != WINHTTP_INTERNET_SCHEME_HTTPS
            || parts.nPort != INTERNET_DEFAULT_HTTPS_PORT
            || parts.dwUserNameLength != 0
            || parts.dwPasswordLength != 0
            || host != spec.host
        {
            return Err("la URL no coincide con la comprobada".into());
        }
        let object = slice(parts.lpszUrlPath, parts.dwUrlPathLength)
            + &slice(parts.lpszExtraInfo, parts.dwExtraInfoLength);
        let object = if object.is_empty() {
            "/".into()
        } else {
            object
        };

        let session = Handle::new(WinHttpOpen(
            w!("Harusaka"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ))?;
        // Resolver, conectar, enviar y recibir: 10, 10, 10 y 15 s.
        WinHttpSetTimeouts(session.0, 10_000, 10_000, 10_000, 15_000).map_err(|e| e.to_string())?;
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
            &HSTRING::from(host.as_str()),
            INTERNET_DEFAULT_HTTPS_PORT,
            0,
        ))?;
        let request = Handle::new(WinHttpOpenRequest(
            connect.0,
            w!("GET"),
            &HSTRING::from(object.as_str()),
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
        .map_err(|e| e.to_string())?;
        let _ = set(
            &request,
            WINHTTP_OPTION_DISABLE_FEATURE,
            WINHTTP_DISABLE_COOKIES,
        );
        let headers: Vec<u16> = "Accept: application/json\r\n".encode_utf16().collect();
        WinHttpSendRequest(request.0, Some(&headers), None, 0, 0, 0).map_err(|e| e.to_string())?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(|e| e.to_string())?;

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
        .map_err(|e| e.to_string())?;
        if status != 200 {
            return Err(format!("respuesta {status}"));
        }

        let mut body = Vec::new();
        loop {
            let mut avail = 0u32;
            WinHttpQueryDataAvailable(request.0, &mut avail).map_err(|e| e.to_string())?;
            if avail == 0 {
                break;
            }
            if body.len() + avail as usize > MAX_RESPONSE {
                return Err(format!("la respuesta supera {} KB", MAX_RESPONSE / 1024));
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
            .map_err(|e| e.to_string())?;
            body.truncate(start + read as usize);
        }
        Ok(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn field(path: &str) -> HttpField {
        HttpField {
            name: "x".into(),
            path: path.split('.').map(str::to_owned).collect(),
            decimals: None,
            percent: false,
            map: Vec::new(),
        }
    }

    #[test]
    fn extracting_values() {
        let j = json!({
            "current": { "temperature_2m": 18.36, "weather_code": 3, "name": "Lima\nPerú", "ok": true },
            "daily": { "max": [21.4, 22.0] },
            "nada": null
        });
        assert_eq!(extract(&j, &field("current.temperature_2m")), "18.36");
        assert_eq!(extract(&j, &field("current.weather_code")), "3");
        assert_eq!(extract(&j, &field("daily.max.1")), "22.0");
        assert_eq!(extract(&j, &field("current.ok")), "true");
        // Los saltos de línea no rompen la caché.
        assert_eq!(extract(&j, &field("current.name")), "Lima Perú");
        // Lo que no está, o no es un valor simple, no tiene dato.
        for missing in [
            "current.x",
            "daily.max.5",
            "daily.max.a",
            "daily",
            "nada",
            "current.temperature_2m.0",
        ] {
            assert_eq!(extract(&j, &field(missing)), NO_DATA, "{missing}");
        }
        // decimals redondea; map sustituye el texto resultante.
        let mut f = field("current.temperature_2m");
        f.decimals = Some(0);
        assert_eq!(extract(&j, &f), "18");
        f.decimals = Some(1);
        assert_eq!(extract(&j, &f), "18.4");
        let mut f = field("current.weather_code");
        f.map = vec![
            ("3".into(), "Nublado".into()),
            ("0".into(), "Despejado".into()),
        ];
        assert_eq!(extract(&j, &f), "Nublado");
        let mut f = field("daily.max.0");
        f.map = vec![("3".into(), "Nublado".into())];
        assert_eq!(
            extract(&j, &f),
            "21.4",
            "sin entrada en map, se queda igual"
        );
        // Un texto enorme se corta.
        let long = json!({ "t": "a".repeat(1000) });
        assert_eq!(extract(&long, &field("t")).chars().count(), MAX_VALUE);
    }

    #[test]
    fn rounding() {
        assert_eq!(round(-0.3, 0), "0");
        assert_eq!(round(-0.04, 1), "0.0");
        assert_eq!(round(-1.6, 0), "-2");
        assert_eq!(round(2.5, 2), "2.50");
    }

    #[test]
    fn cache_format_and_keys() {
        let spec = HttpSpec {
            url: "https://api.ejemplo.com/v1?a=1".into(),
            host: "api.ejemplo.com".into(),
            fields: vec![field("a.b"), field("c")],
            tpl: Vec::new(),
        };
        assert_eq!(
            parse_cache("HNET1\n18\nNublado", 2),
            Some(vec!["18".into(), "Nublado".into()])
        );
        assert_eq!(parse_cache("HNET1\n18", 2), None, "faltan campos");
        assert_eq!(parse_cache("OTRO\n18\nx", 2), None);
        // La clave cambia si cambia la URL o un filtro.
        let mut other = spec.clone();
        other.fields[0].decimals = Some(0);
        assert_ne!(key(&spec), key(&other));
        let mut other = spec.clone();
        other.url.push('2');
        assert_ne!(key(&spec), key(&other));
        assert_eq!(key(&spec), key(&spec.clone()));
    }
}
