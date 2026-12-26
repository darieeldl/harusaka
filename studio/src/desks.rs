//! Escritorios compartidos: lo que pide la página en `/escritorios/…`.
//!
//! Todo lo hace `harusaka.exe` en un proceso hijo (ver `src/share.rs` del
//! motor): hacer el archivo, abrir y comprobar el de otra persona, y guardarlo.
//! El que se abre queda en una carpeta de Studio
//! (`%LOCALAPPDATA%\Harusaka\Studio\taller\recibido`) hasta que se usa otro.

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{Value, json};

use crate::maker::{engine_with, look, workshop};

/// Una operación a la vez sobre lo recibido.
static RECEIVED: Mutex<()> = Mutex::new(());

type Answer = Option<(&'static str, Cow<'static, [u8]>)>;

fn received() -> Result<PathBuf, String> {
    Ok(workshop()?.join("recibido"))
}

/// Atiende `/escritorios/<what>`: las imágenes, o una operación, con su
/// resultado en JSON.
pub fn serve(what: &str, body: &[u8], panel: Option<&str>, accent: Option<&str>) -> Answer {
    if let Some(name) = what.strip_suffix(".jpg") {
        return wallpaper(name).map(|jpg| ("image/jpeg", Cow::Owned(jpg)));
    }
    if let Some(n) = what
        .strip_prefix("w/")
        .and_then(|w| w.strip_suffix(".png"))
        .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    {
        let dir = received().ok()?.join("w").join(n);
        let png = look(&dir, panel.unwrap_or("dark"), accent)?;
        return Some(("image/png", Cow::Owned(png)));
    }
    let v = serde_json::from_slice(body)
        .map_err(|e| e.to_string())
        .and_then(|v| run(what, &v))
        .unwrap_or_else(|e| json!({ "ok": false, "error": e }));
    Some(("application/json", Cow::Owned(v.to_string().into_bytes())))
}

fn run(what: &str, v: &Value) -> Result<Value, String> {
    let engine = |flag, dir: &Path, file| engine_with(flag, dir, v, file).map(|(out, _)| out);
    match what {
        "compartir" => engine("--desk-pack", Path::new("-"), None),
        // Solo si el fondo de ahora se puede compartir.
        "fondo" => engine("--desk-thumb", Path::new("-"), None),
        "abrir" => {
            let _busy = RECEIVED.lock().unwrap_or_else(|e| e.into_inner());
            engine("--desk-open", &received()?, v["file"].as_str())
        }
        "usar" => {
            let _busy = RECEIVED.lock().unwrap_or_else(|e| e.into_inner());
            engine("--desk-take", &received()?, None)
        }
        _ => Err(what.to_owned()),
    }
}

/// `fondo`, el de ahora; `fondo-<id>`, el de un escritorio guardado, y
/// `recibido`.
fn wallpaper(name: &str) -> Option<Vec<u8>> {
    let opts = match name {
        "recibido" => return std::fs::read(received().ok()?.join("fondo.jpg")).ok(),
        "fondo" => json!({}),
        n => json!({ "id": n.strip_prefix("fondo-")? }),
    };
    let (_, jpg) = engine_with("--desk-thumb", Path::new("-"), &opts, None).ok()?;
    Some(jpg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_serves_its_own_names() {
        assert!(serve("w/../x.png", b"", None, None).is_none_or(|(k, _)| k == "application/json"));
        assert!(serve("otro.jpg", b"", None, None).is_none());
        let (_, v) = serve("otra", b"{}", None, None).unwrap();
        let v: serde_json::Value = serde_json::from_slice(&v).unwrap();
        assert_eq!(v["ok"], false);
    }
}
