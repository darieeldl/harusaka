//! Crear widgets: el borrador que edita la página.
//!
//! El borrador es una carpeta de Studio (`%LOCALAPPDATA%\Harusaka\Studio\
//! taller\borrador`) con su `widget.json` y sus imágenes. La página lo cambia
//! con peticiones a `harusaka://localhost/taller/…`, que se atienden en hilos
//! aparte. Dibujarlo, guardarlo entre los widgets y empaquetarlo lo hace
//! `harusaka.exe`, en un proceso hijo que lo valida todo (ver `src/maker.rs`
//! del motor): Studio no escribe en la carpeta de widgets.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::{Value, json};

use crate::official;

/// Como en el formato: imágenes de hasta 1 MB y `widget.json` de hasta 256 KB.
const MAX_IMAGE: usize = 1 << 20;
const MAX_JSON: usize = 256 * 1024;
const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
/// Niveles de carpetas y archivos que se copian de un widget instalado.
const MAX_DEPTH: usize = 8;
const MAX_FILES: usize = 256;

struct Drawn {
    n: u64,
    png: Vec<u8>,
}

/// Una operación a la vez sobre el borrador: el hijo lee sus archivos.
static DRAFT: Mutex<()> = Mutex::new(());
/// El borrador tiene cambios válidos sin guardar entre los widgets: la página
/// espera un momento antes de pedirlo, y mientras se puede cerrar la ventana.
static UNSAVED: AtomicBool = AtomicBool::new(false);
/// Los últimos dibujos, por su número: la página los pide por su dirección.
static DRAWN: Mutex<Vec<Drawn>> = Mutex::new(Vec::new());
/// Dos bastan: el que se ve y el que llega.
const KEEP: usize = 2;

pub fn workshop() -> Result<PathBuf, String> {
    std::env::var_os("LOCALAPPDATA")
        .map(|d| {
            PathBuf::from(d)
                .join("Harusaka")
                .join("Studio")
                .join("taller")
        })
        .ok_or_else(|| "LOCALAPPDATA".into())
}

/// Atiende una petición de la página: lo que va detrás de `/taller/` y su
/// cuerpo. El resultado es siempre JSON, con `ok`.
pub fn answer(what: &str, body: &[u8], widgets: &[(String, PathBuf)]) -> Value {
    let res = match what.strip_prefix("imagen/") {
        Some(name) => put_image(name, body),
        None => serde_json::from_slice::<Value>(body)
            .map_err(|e| e.to_string())
            .and_then(|v| match what {
                "abrir" => open(v["from"].as_str().unwrap_or_default(), widgets),
                "iconos" => icons(),
                "ver" => draw(&v),
                "guardar" => save(&v),
                "compartir" => share(&v),
                _ => Err(what.to_owned()),
            }),
    };
    res.unwrap_or_else(|e| json!({ "ok": false, "error": e }))
}

/// El dibujo número `n`, si aún está.
pub fn drawn(n: &str) -> Option<Vec<u8>> {
    let n: u64 = n.parse().ok()?;
    let d = DRAWN.lock().unwrap_or_else(|e| e.into_inner());
    d.iter().find(|x| x.n == n).map(|x| x.png.clone())
}

/// Una plantilla, dibujada en el idioma y con el color de Harusaka.
pub fn template(name: &str, accent: Option<&str>) -> Option<Vec<u8>> {
    let files = official::files(name)?;
    let dir = workshop().ok()?.join(format!("plantilla-{name}"));
    let _busy = DRAFT.lock().unwrap_or_else(|e| e.into_inner());
    write_files(&dir, &files).ok()?;
    let opts = json!({ "scale": 2, "panel": "#16181D", "accent": accent });
    let res = engine("--render", &dir, &opts);
    let _ = std::fs::remove_dir_all(&dir);
    res.ok().map(|(_, png)| png)
}

/// Las miniaturas ya dibujadas: la página las pide otra vez a cada cambio del
/// escritorio, y cada dibujo es un proceso.
static LOOKS: Mutex<Vec<(String, Vec<u8>)>> = Mutex::new(Vec::new());
const MAX_LOOKS: usize = 64;

/// El widget de `dir` con el panel que tiene esa copia: `"light"` (cristal
/// claro), `"dark"`, un color, `"RRGGBB"`, o un degradado,
/// `"RRGGBB-RRGGBB-abajo"`. La vista previa es del panel oscuro.
pub fn look(dir: &Path, panel: &str, accent: Option<&str>) -> Option<Vec<u8>> {
    let mut opts = json!({ "scale": 1.5, "accent": accent });
    if panel == "light" {
        opts["light"] = json!(true);
    } else if panel != "dark" {
        let mut parts = panel.splitn(3, '-');
        opts["panel"] = json!(format!("#{}", parts.next()?));
        if let (Some(to), Some(toward)) = (parts.next(), parts.next()) {
            opts["fade"] = json!({ "hasta": format!("#{to}"), "hacia": toward });
        }
    }
    let time = std::fs::metadata(dir.join("widget.json")).ok()?.modified();
    let key = format!(
        "{}|{opts}|{:?}|{}",
        dir.display(),
        time.ok(),
        crate::lang::get().code()
    );
    let looks = || LOOKS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, png)) = looks().iter().find(|(k, _)| *k == key) {
        return Some(png.clone());
    }
    let png = engine("--render", dir, &opts).ok()?.1;
    let mut all = looks();
    if all.len() >= MAX_LOOKS {
        all.remove(0);
    }
    all.push((key, png.clone()));
    Some(png)
}

fn write_files(dir: &Path, files: &[(String, &[u8])]) -> Result<(), String> {
    let io = |e: std::io::Error| e.to_string();
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir.join("assets")).map_err(io)?;
    for (name, bytes) in files {
        std::fs::write(dir.join(name), bytes).map_err(io)?;
    }
    Ok(())
}

/// Empieza un borrador: `blank`, `template:<nombre>` o `widget:<carpeta>`
/// (uno instalado, de los del último estado). Devuelve su `widget.json`.
fn open(from: &str, widgets: &[(String, PathBuf)]) -> Result<Value, String> {
    let dir = workshop()?.join("borrador");
    let _busy = DRAFT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(folder) = from.strip_prefix("widget:") {
        let (_, src) = widgets
            .iter()
            .find(|(f, _)| f == folder)
            .ok_or_else(|| folder.to_owned())?;
        write_files(&dir, &[])?;
        let mut left = MAX_FILES;
        copy_dir(
            &src.join("assets"),
            &dir.join("assets"),
            MAX_DEPTH,
            &mut left,
        )?;
        let json = src.join("widget.json");
        if std::fs::metadata(&json).map_or(true, |m| m.len() > MAX_JSON as u64) {
            return Err(json.display().to_string());
        }
        let text = std::fs::read_to_string(json).map_err(|e| e.to_string())?;
        return opened(&text);
    }
    if let Some(name) = from.strip_prefix("template:") {
        let files = official::files(name).ok_or_else(|| name.to_owned())?;
        write_files(&dir, &files)?;
        return opened(std::str::from_utf8(files[0].1).map_err(|e| e.to_string())?);
    }
    write_files(&dir, &[])?;
    Ok(json!({ "ok": true, "widget": null }))
}

fn opened(text: &str) -> Result<Value, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let widget: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    Ok(json!({ "ok": true, "widget": widget }))
}

/// Copia una carpeta sin seguir enlaces.
fn copy_dir(from: &Path, to: &Path, depth: usize, left: &mut usize) -> Result<(), String> {
    let io = |e: std::io::Error| e.to_string();
    let Ok(list) = std::fs::read_dir(from) else {
        return Ok(());
    };
    std::fs::create_dir_all(to).map_err(io)?;
    for e in list {
        let e = e.map_err(io)?;
        let kind = e.file_type().map_err(io)?;
        let to = to.join(e.file_name());
        if kind.is_dir() && depth > 0 {
            copy_dir(&e.path(), &to, depth - 1, left)?;
        } else if kind.is_file() && *left > 0 {
            *left -= 1;
            std::fs::copy(e.path(), to).map_err(io)?;
        }
    }
    Ok(())
}

/// Los iconos de los botones de la música, los del widget «Música».
fn icons() -> Result<Value, String> {
    let assets = workshop()?.join("borrador");
    let _busy = DRAFT.lock().unwrap_or_else(|e| e.into_inner());
    std::fs::create_dir_all(assets.join("assets")).map_err(|e| e.to_string())?;
    for (name, bytes) in official::files("music").unwrap_or_default().iter().skip(1) {
        std::fs::write(assets.join(name), bytes).map_err(|e| e.to_string())?;
    }
    Ok(json!({ "ok": true }))
}

/// Una imagen elegida por el usuario, que la página ya redujo y pasó a PNG.
fn put_image(name: &str, body: &[u8]) -> Result<Value, String> {
    let ok = name
        .strip_prefix("img-")
        .and_then(|n| n.strip_suffix(".png"))
        .is_some_and(|n| {
            (1..=40).contains(&n.len())
                && n.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        });
    if !ok || body.len() > MAX_IMAGE || !body.starts_with(PNG_SIGNATURE) {
        return Err(
            crate::lang::t("that image can’t be used", "esa imagen no se puede usar").into(),
        );
    }
    let assets = workshop()?.join("borrador").join("assets");
    let _busy = DRAFT.lock().unwrap_or_else(|e| e.into_inner());
    std::fs::create_dir_all(&assets).map_err(|e| e.to_string())?;
    std::fs::write(assets.join(name), body).map_err(|e| e.to_string())?;
    Ok(json!({ "ok": true }))
}

/// Escribe el `widget.json` del borrador. Hay que tener `DRAFT`.
fn put_json(dir: &Path, v: &Value) -> Result<(), String> {
    let text = serde_json::to_string_pretty(&v["widget"]).map_err(|e| e.to_string())?;
    if text.len() > MAX_JSON {
        return Err(
            crate::lang::t("the widget is too large", "el widget es demasiado grande").into(),
        );
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("widget.json"), text).map_err(|e| e.to_string())
}

fn draw(v: &Value) -> Result<Value, String> {
    let dir = workshop()?.join("borrador");
    let (mut out, png) = {
        let _busy = DRAFT.lock().unwrap_or_else(|e| e.into_inner());
        UNSAVED.store(false, Ordering::Relaxed);
        put_json(&dir, v)?;
        let drawn = engine("--render", &dir, &v["opts"])?;
        UNSAVED.store(v["unsaved"] == true, Ordering::Relaxed);
        drawn
    };
    let mut d = DRAWN.lock().unwrap_or_else(|e| e.into_inner());
    let n = d.last().map_or(1, |x| x.n + 1);
    d.push(Drawn { n, png });
    let extra = d.len().saturating_sub(KEEP);
    d.drain(..extra);
    out["n"] = n.into();
    Ok(out)
}

/// Con `ask`, si el widget se conecta a sitios nuevos, Harusaka pregunta al
/// usuario. Sin `ask`, la respuesta los trae en `hosts`, sin guardar.
fn save(v: &Value) -> Result<Value, String> {
    if v["ask"] == true {
        // Con una copia, para no parar el borrador mientras se responde.
        let out = with_copy("permiso", v, |dir| {
            engine("--save", dir, &json!({ "ask": true }))
        })?;
        return Ok(out.0);
    }
    let dir = workshop()?.join("borrador");
    let _busy = DRAFT.lock().unwrap_or_else(|e| e.into_inner());
    put_json(&dir, v)?;
    let (out, _) = engine("--save", &dir, &Value::Null)?;
    if out["ok"] == true {
        UNSAVED.store(false, Ordering::Relaxed);
    }
    Ok(out)
}

/// Al cerrar Studio: guarda lo que la página aún no había pedido guardar.
pub fn finish() {
    let _busy = DRAFT.lock().unwrap_or_else(|e| e.into_inner());
    if UNSAVED.load(Ordering::Relaxed)
        && let Ok(shop) = workshop()
    {
        let _ = engine("--save", &shop.join("borrador"), &Value::Null);
    }
}

/// Hace el `.hwidget`: el hijo pregunta dónde. Trabaja con una copia, para
/// que el borrador se pueda seguir usando mientras el diálogo está abierto.
fn share(v: &Value) -> Result<Value, String> {
    with_copy("envio", v, |dir| engine("--export", dir, &Value::Null)).map(|(out, _)| out)
}

/// Llama a `f` con una copia del borrador en la carpeta `name` del taller.
fn with_copy<T>(
    name: &str,
    v: &Value,
    f: impl FnOnce(&Path) -> Result<T, String>,
) -> Result<T, String> {
    let shop = workshop()?;
    let dir = shop.join(name);
    {
        let _busy = DRAFT.lock().unwrap_or_else(|e| e.into_inner());
        write_files(&dir, &[])?;
        let mut left = MAX_FILES;
        copy_dir(
            &shop.join("borrador").join("assets"),
            &dir.join("assets"),
            MAX_DEPTH,
            &mut left,
        )?;
        put_json(&dir, v)?;
    }
    let res = f(&dir);
    let _ = std::fs::remove_dir_all(&dir);
    res
}

fn engine(flag: &str, dir: &Path, opts: &Value) -> Result<(Value, Vec<u8>), String> {
    engine_with(flag, dir, opts, None)
}

/// `harusaka.exe <flag> <carpeta> <opciones> [archivo]`: una línea de JSON y,
/// si dibuja, la imagen detrás.
pub fn engine_with(
    flag: &str,
    dir: &Path,
    opts: &Value,
    file: Option<&str>,
) -> Result<(Value, Vec<u8>), String> {
    let exe = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .with_file_name("harusaka.exe");
    let out = std::process::Command::new(&exe)
        .arg(flag)
        .arg(dir)
        .arg(opts.to_string())
        .args(file)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("{}: {e}", exe.display()))?;
    split(&out.stdout)
}

fn split(out: &[u8]) -> Result<(Value, Vec<u8>), String> {
    let end = out.iter().position(|b| *b == b'\n').unwrap_or(out.len());
    let v: Value = serde_json::from_slice(&out[..end]).map_err(|_| {
        crate::lang::t("Harusaka didn’t answer", "Harusaka no respondió").to_string()
    })?;
    // Que falte un permiso no es un error: la página lo ofrece.
    if v["ok"] == true || v["hosts"].is_array() {
        let png = out.get(end + 1..).unwrap_or_default().to_vec();
        Ok((v, png))
    } else {
        Err(v["error"].as_str().unwrap_or("?").to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_engine_answer() {
        let (v, png) = split(b"{\"ok\":true,\"w\":10}\r\n\x89PNG\n").unwrap();
        assert_eq!(v["w"], 10);
        assert_eq!(png, b"\x89PNG\n");
        assert_eq!(
            split(b"{\"ok\":false,\"error\":\"no\"}\n").unwrap_err(),
            "no"
        );
        assert!(split(b"").is_err());
        let (v, _) = split(b"{\"ok\":false,\"error\":\"no\",\"hosts\":[\"a.com\"]}\n").unwrap();
        assert_eq!(v["hosts"][0], "a.com");
    }

    #[test]
    fn rejects_odd_images_and_folders() {
        for name in ["../a.png", "img-.png", "img-A.png", "img-a/b.png", "a.png"] {
            assert!(put_image(name, PNG_SIGNATURE).is_err(), "{name}");
        }
        assert!(put_image("img-1.png", b"GIF89a").is_err());
        // Solo widgets del último estado.
        assert_eq!(
            answer("abrir", br#"{"from":"widget:C:\\"}"#, &[])["ok"],
            false
        );
        assert_eq!(answer("otra", b"{}", &[])["ok"], false);
        assert!(official::files("weather").is_some());
        assert!(official::files("nada").is_none());
    }
}
