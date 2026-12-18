//! Escritorio: qué copias hay de cada widget y dónde está cada una.
//!
//! Se guarda en `escritorio.json`, dentro de la carpeta de widgets (los
//! archivos sueltos no son widgets):
//!
//! ```json
//! {"copias": [{"widget": "clock", "x": 1650, "y": 40}, {"widget": "clock"}]}
//! ```
//!
//! `widget` es el nombre de la carpeta del widget; `x` e `y`, la esquina
//! superior izquierda en píxeles de pantalla. Una copia sin posición (nunca
//! movida) se apila sola a la derecha, como antes de existir este archivo.

use std::path::Path;

use serde_json::{Value, json};

use crate::library::MAX_WIDGETS;

/// Nombre del archivo, dentro de la carpeta de widgets.
pub const FILE: &str = "escritorio.json";
/// Un archivo mayor no es nuestro (32 copias caben en unos 2 KB).
const MAX_FILE_BYTES: u64 = 64 * 1024;

/// Una copia de un widget en el escritorio.
#[derive(Clone, Debug, PartialEq)]
pub struct Placement {
    /// Carpeta del widget.
    pub widget: String,
    /// Esquina superior izquierda, o `None` si se apila sola.
    pub pos: Option<(i32, i32)>,
}

/// Lee el archivo. `Ok(None)` si no existe; las copias mal escritas se
/// ignoran una a una, y solo falla si el archivo entero no se puede usar.
pub fn read(path: &Path) -> Result<Option<Vec<Placement>>, String> {
    let ctx = |e: String| format!("{}:\n{e}", path.display());
    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(ctx(e.to_string())),
    };
    if meta.len() > MAX_FILE_BYTES {
        return Err(ctx(format!(
            "supera el límite de {} KB",
            MAX_FILE_BYTES / 1024
        )));
    }
    let src = std::fs::read_to_string(path).map_err(|e| ctx(e.to_string()))?;
    parse(&src).map(Some).map_err(ctx)
}

fn parse(src: &str) -> Result<Vec<Placement>, String> {
    let v: Value = serde_json::from_str(src).map_err(|e| format!("JSON no válido: {e}"))?;
    let list = v
        .get("copias")
        .and_then(Value::as_array)
        .ok_or("falta la lista «copias»")?;
    let coord = |c: &Value, k: &str| c.get(k)?.as_i64()?.try_into().ok();
    Ok(list
        .iter()
        .filter_map(|c| {
            let widget = c.get("widget")?.as_str()?;
            if widget.is_empty() {
                return None;
            }
            let pos = coord(c, "x").zip(coord(c, "y"));
            Some(Placement {
                widget: widget.to_owned(),
                pos,
            })
        })
        .take(MAX_WIDGETS)
        .collect())
}

/// Escribe el archivo entero. Primero a un temporal y luego se renombra:
/// un corte a mitad no deja un archivo a medias.
pub fn write(path: &Path, copies: &[Placement]) -> std::io::Result<()> {
    let list: Vec<Value> = copies
        .iter()
        .map(|c| match c.pos {
            Some((x, y)) => json!({ "widget": c.widget, "x": x, "y": y }),
            None => json!({ "widget": c.widget }),
        })
        .collect();
    let text = serde_json::to_string_pretty(&json!({ "copias": list }))?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

/// Copias que se colocan: las guardadas de los widgets que existen, en su
/// orden, y una más (sin posición) por cada widget que no tenga ninguna, que
/// es uno recién instalado: quitar la última copia desinstala el widget. Sin
/// archivo, una copia de cada widget, como antes. Como mucho `MAX_WIDGETS`.
///
/// `widgets` son las carpetas de los widgets de escritorio, en el orden de
/// la carpeta (también los que no se pudieron leer: sus copias se conservan
/// para cuando se arreglen).
pub fn plan(saved: Option<&[Placement]>, widgets: &[&str]) -> Vec<Placement> {
    let mut out: Vec<Placement> = saved
        .unwrap_or_default()
        .iter()
        .filter(|c| widgets.contains(&c.widget.as_str()))
        .cloned()
        .collect();
    for w in widgets {
        if !out.iter().any(|c| c.widget == *w) {
            out.push(Placement {
                widget: (*w).to_owned(),
                pos: None,
            });
        }
    }
    out.truncate(MAX_WIDGETS);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(widget: &str, pos: Option<(i32, i32)>) -> Placement {
        Placement {
            widget: widget.into(),
            pos,
        }
    }

    #[test]
    fn parses_and_skips_bad_entries() {
        let src = r#"{"copias": [
            {"widget": "clock", "x": 10, "y": -20},
            {"widget": "clock"},
            {"widget": "system", "x": 5},
            {"widget": ""},
            {"x": 1, "y": 2},
            {"widget": "big", "x": 99999999999, "y": 0},
            "texto"
        ]}"#;
        assert_eq!(
            parse(src).unwrap(),
            [
                p("clock", Some((10, -20))),
                p("clock", None),
                p("system", None),
                p("big", None),
            ]
        );
        assert!(parse("{}").is_err());
        assert!(parse("no es json").is_err());
    }

    #[test]
    fn caps_copies() {
        let many: Vec<Value> = (0..40).map(|_| json!({ "widget": "clock" })).collect();
        let src = json!({ "copias": many }).to_string();
        assert_eq!(parse(&src).unwrap().len(), MAX_WIDGETS);
    }

    #[test]
    fn plans_copies() {
        // Sin archivo: una por widget, apiladas.
        assert_eq!(
            plan(None, &["clock", "system"]),
            [p("clock", None), p("system", None)]
        );
        let saved = [
            p("system", Some((1, 2))),
            p("gone", Some((3, 4))),
            p("system", None),
        ];
        // Se conservan las guardadas en su orden, se descartan las de
        // widgets que ya no están y se añade una por cada widget nuevo.
        assert_eq!(
            plan(Some(&saved), &["clock", "system"]),
            [
                p("system", Some((1, 2))),
                p("system", None),
                p("clock", None)
            ]
        );
        let full: Vec<Placement> = (0..MAX_WIDGETS).map(|_| p("clock", None)).collect();
        assert_eq!(plan(Some(&full), &["clock", "new"]).len(), MAX_WIDGETS);
    }

    #[test]
    fn writes_and_reads_back() {
        let dir = std::env::temp_dir().join(format!("harusaka-desk-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(FILE);
        assert_eq!(read(&path).unwrap(), None);
        let copies = [p("clock", Some((-5, 7))), p("system", None)];
        write(&path, &copies).unwrap();
        assert_eq!(read(&path).unwrap().unwrap(), copies);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
