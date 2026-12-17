//! Modelo de un widget cargado desde `widget.json` (formato 0).
//!
//! La carga valida todo de una vez y resuelve las plantillas `{{fuente.campo}}`
//! a índices, de modo que en ejecución no se busca nada por nombre.

use std::path::Path;

use serde_json::Value;

use crate::{sys, time};

/// Límites que impone el motor, sea cual sea el widget.
pub const MAX_JSON_BYTES: u64 = 256 * 1024;
pub const MAX_ASSETS_BYTES: u64 = 2 * 1024 * 1024;
pub const MAX_NODES: usize = 256;
/// Profundidad máxima del árbol `ui` (la raíz es 1). `serde_json` además
/// corta el JSON a 128 niveles, así que el análisis no agota la pila.
pub const MAX_UI_DEPTH: usize = 16;
pub const MIN_SIZE: u32 = 40;
pub const MAX_SIZE: u32 = 1600;

#[derive(Debug)]
pub struct Widget {
    pub name: String,
    pub w: f32,
    pub h: f32,
    pub surface: Surface,
    pub sources: Vec<Source>,
    /// Árbol en un vector; la raíz es el nodo 0.
    pub nodes: Vec<Node>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Surface {
    Glass,
}

#[derive(Debug)]
pub struct Source {
    pub name: String,
    pub provider: Provider,
    pub every_ms: u32,
    /// Lo usa al menos un componente; si no, el proveedor no se arranca.
    pub used: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Provider {
    Time,
    System,
}

impl Provider {
    fn from_name(s: &str) -> Option<Self> {
        match s {
            "time" => Some(Self::Time),
            "system" => Some(Self::System),
            _ => None,
        }
    }
    pub fn fields(self) -> &'static [&'static str] {
        match self {
            Self::Time => time::FIELDS,
            Self::System => sys::FIELDS,
        }
    }
    /// El campo es un porcentaje (0–100) y puede alimentar `bar` y `ring`.
    pub fn is_percent(self, field: usize) -> bool {
        match self {
            Self::Time => false,
            Self::System => sys::PERCENT[field],
        }
    }
    /// Intervalo mínimo permitido para este proveedor.
    fn min_every_ms(self) -> u32 {
        match self {
            Self::Time | Self::System => 1000,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Style {
    Display,
    Caption,
}

#[derive(Debug, PartialEq)]
pub enum Seg {
    Lit(String),
    Var { src: usize, field: usize },
}

/// Valor numérico de `bar` y `ring`: fijo o un campo porcentual.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Num {
    Const(f32),
    Var { src: usize, field: usize },
}

#[derive(Debug)]
pub enum Node {
    Column(Vec<usize>),
    Row(Vec<usize>),
    Text {
        tpl: Vec<Seg>,
        style: Style,
    },
    /// Barra de ancho completo, de 0 a 100.
    Bar(Num),
    /// Anillo de 0 a 100 con un texto opcional (estilo `caption`) al centro.
    Ring {
        value: Num,
        label: Vec<Seg>,
    },
}

/// Lee y valida un `widget.json`. El texto viene de terceros: primero se
/// limita su tamaño, después lo analiza `serde_json` y por último se aplican
/// los límites del formato.
pub fn load(src: &str) -> Result<Widget, String> {
    if src.len() as u64 > MAX_JSON_BYTES {
        return Err(format!(
            "widget.json supera el límite de {} KB",
            MAX_JSON_BYTES / 1024
        ));
    }
    // Algunos editores de Windows escriben BOM; serde_json no lo admite.
    let src = src.strip_prefix('\u{feff}').unwrap_or(src);
    let root: Value = serde_json::from_str(src).map_err(|e| format!("JSON no válido: {e}"))?;
    let req = |k: &str| root.get(k).ok_or_else(|| format!("falta \"{k}\""));
    let req_str = |k: &str| {
        req(k)?
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| format!("\"{k}\" debe ser texto"))
    };

    if req("format")?.as_f64() != Some(0.0) {
        return Err("\"format\" no compatible: este motor lee el formato 0".into());
    }
    // Se valida ya; lo usarán la instalación y los ajustes.
    req_str("id")?;
    let name = req_str("name")?;
    req_str("version")?;

    let size = req("size")?;
    let dim = |k: &str| {
        size.get(k)
            .and_then(Value::as_f64)
            .filter(|v| (f64::from(MIN_SIZE)..=f64::from(MAX_SIZE)).contains(v))
            .map(|v| v as f32)
            .ok_or_else(|| format!("size.{k} debe ser un número entre {MIN_SIZE} y {MAX_SIZE}"))
    };
    let (w, h) = (dim("w")?, dim("h")?);

    let surface = match root.get("surface").map(|v| v.as_str()) {
        None | Some(Some("glass")) => Surface::Glass,
        Some(Some(s)) => return Err(format!("surface \"{s}\" no implementada")),
        Some(None) => return Err("\"surface\" debe ser texto".into()),
    };

    let mut sources = Vec::new();
    if let Some(data) = root.get("data") {
        let data = data.as_object().ok_or("\"data\" debe ser un objeto")?;
        for (name, def) in data {
            let p = def
                .get("provider")
                .and_then(Value::as_str)
                .ok_or_else(|| format!("data.{name}: falta \"provider\""))?;
            let provider = Provider::from_name(p)
                .ok_or_else(|| format!("data.{name}: proveedor \"{p}\" no implementado"))?;
            let every_ms = match def.get("every") {
                None => provider.min_every_ms(),
                Some(v) => v.as_str().and_then(parse_interval).ok_or_else(|| {
                    format!("data.{name}.every: usa p. ej. \"1s\", \"5m\", \"1h\"")
                })?,
            };
            if every_ms < provider.min_every_ms() {
                return Err(format!(
                    "data.{name}.every: el mínimo para \"{p}\" es {} s",
                    provider.min_every_ms() / 1000
                ));
            }
            sources.push(Source {
                name: name.clone(),
                provider,
                every_ms,
                used: false,
            });
        }
    }

    let mut nodes = Vec::new();
    build(req("ui")?, &mut sources, &mut nodes, "ui", 1, false)?;
    Ok(Widget {
        name,
        w,
        h,
        surface,
        sources,
        nodes,
    })
}

/// Comprueba el peso total de `assets/` (si existe). Los enlaces simbólicos y
/// otros puntos de reanálisis se rechazan: un widget no puede apuntar fuera
/// de su carpeta.
pub fn check_assets(dir: &Path) -> Result<(), String> {
    fn walk(dir: &Path, total: &mut u64) -> Result<(), String> {
        let entries = std::fs::read_dir(dir).map_err(|e| format!("assets: {e}"))?;
        for entry in entries {
            let entry = entry.map_err(|e| format!("assets: {e}"))?;
            let meta =
                std::fs::symlink_metadata(entry.path()).map_err(|e| format!("assets: {e}"))?;
            if meta.is_symlink() {
                return Err("assets: no se admiten enlaces".into());
            }
            if meta.is_dir() {
                walk(&entry.path(), total)?;
            } else {
                *total += meta.len();
                if *total > MAX_ASSETS_BYTES {
                    return Err(format!(
                        "assets/ supera el límite de {} MB",
                        MAX_ASSETS_BYTES / (1024 * 1024)
                    ));
                }
            }
        }
        Ok(())
    }
    match std::fs::symlink_metadata(dir) {
        Err(_) => Ok(()), // sin assets/
        Ok(m) if m.is_symlink() => Err("assets: no se admiten enlaces".into()),
        Ok(m) if !m.is_dir() => Err("assets debe ser una carpeta".into()),
        Ok(_) => walk(dir, &mut 0),
    }
}

/// "500ms" no se admite: el formato trabaja en segundos o más.
fn parse_interval(s: &str) -> Option<u32> {
    let (num, mul) = match s.as_bytes().last()? {
        b's' => (&s[..s.len() - 1], 1000),
        b'm' => (&s[..s.len() - 1], 60_000),
        b'h' => (&s[..s.len() - 1], 3_600_000),
        _ => return None,
    };
    let n: u32 = num.parse().ok().filter(|&n| n > 0)?;
    n.checked_mul(mul)
}

fn build(
    v: &Value,
    sources: &mut [Source],
    nodes: &mut Vec<Node>,
    path: &str,
    depth: usize,
    in_row: bool,
) -> Result<usize, String> {
    if nodes.len() >= MAX_NODES {
        return Err(format!("el widget supera el límite de {MAX_NODES} nodos"));
    }
    if depth > MAX_UI_DEPTH {
        return Err(format!(
            "{path}: anidamiento de \"ui\" mayor que {MAX_UI_DEPTH}"
        ));
    }
    let ty = v
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{path}: falta \"type\""))?;
    let idx = nodes.len();
    nodes.push(Node::Column(Vec::new())); // se reemplaza abajo
    let node = match ty {
        "column" | "row" => {
            let list = v
                .get("children")
                .and_then(Value::as_array)
                .ok_or_else(|| format!("{path}: \"{ty}\" necesita \"children\""))?;
            let mut kids = Vec::with_capacity(list.len());
            for (i, c) in list.iter().enumerate() {
                kids.push(build(
                    c,
                    sources,
                    nodes,
                    &format!("{path}.children[{i}]"),
                    depth + 1,
                    in_row || ty == "row",
                )?);
            }
            if ty == "row" {
                Node::Row(kids)
            } else {
                Node::Column(kids)
            }
        }
        "text" => {
            let value = v
                .get("value")
                .and_then(Value::as_str)
                .ok_or_else(|| format!("{path}: \"text\" necesita \"value\""))?;
            let style = match v.get("style").and_then(Value::as_str) {
                Some("display") => Style::Display,
                Some("caption") => Style::Caption,
                Some(s @ ("title" | "body")) => {
                    return Err(format!("{path}: estilo \"{s}\" aún no implementado"));
                }
                Some(s) => return Err(format!("{path}: estilo \"{s}\" desconocido")),
                None => return Err(format!("{path}: falta \"style\"")),
            };
            let tpl = parse_template(value, sources).map_err(|e| format!("{path}: {e}"))?;
            Node::Text { tpl, style }
        }
        "bar" => {
            if in_row {
                return Err(format!(
                    "{path}: \"bar\" ocupa todo el ancho y no puede ir dentro de \"row\""
                ));
            }
            Node::Bar(parse_num(v.get("value"), sources).map_err(|e| format!("{path}: {e}"))?)
        }
        "ring" => {
            let value = parse_num(v.get("value"), sources).map_err(|e| format!("{path}: {e}"))?;
            let label = match v.get("label") {
                None => Vec::new(),
                Some(l) => {
                    let l = l
                        .as_str()
                        .ok_or_else(|| format!("{path}: \"label\" debe ser texto"))?;
                    parse_template(l, sources).map_err(|e| format!("{path}: {e}"))?
                }
            };
            Node::Ring { value, label }
        }
        "grid" | "list" | "spacer" | "image" | "input" | "sparkline" | "heatmap" => {
            return Err(format!("{path}: componente \"{ty}\" aún no implementado"));
        }
        _ => return Err(format!("{path}: componente \"{ty}\" desconocido")),
    };
    nodes[idx] = node;
    Ok(idx)
}

/// `value` de `bar` y `ring`: un número de 0 a 100 o exactamente
/// `"{{fuente.campo}}"` con un campo porcentual.
fn parse_num(v: Option<&Value>, sources: &mut [Source]) -> Result<Num, String> {
    const RANGE: &str = "\"value\" debe ser un número de 0 a 100 o \"{{fuente.campo}}\"";
    match v {
        None => Err("falta \"value\"".into()),
        Some(Value::Number(n)) => n
            .as_f64()
            .filter(|x| (0.0..=100.0).contains(x))
            .map(|x| Num::Const(x as f32))
            .ok_or_else(|| RANGE.into()),
        Some(Value::String(s)) => match *parse_template(s.trim(), sources)?.as_slice() {
            [Seg::Var { src, field }] => {
                if sources[src].provider.is_percent(field) {
                    Ok(Num::Var { src, field })
                } else {
                    Err(format!(
                        "\"{}.{}\" no es un porcentaje (0–100)",
                        sources[src].name,
                        sources[src].provider.fields()[field]
                    ))
                }
            }
            _ => Err(RANGE.into()),
        },
        Some(_) => Err(RANGE.into()),
    }
}

/// Parte "a{{src.campo}}b" en segmentos y marca la fuente como usada.
fn parse_template(s: &str, sources: &mut [Source]) -> Result<Vec<Seg>, String> {
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(open) = rest.find("{{") {
        if open > 0 {
            out.push(Seg::Lit(rest[..open].to_owned()));
        }
        let after = &rest[open + 2..];
        let close = after.find("}}").ok_or("plantilla sin cerrar \"}}\"")?;
        let expr = after[..close].trim();
        let (src_name, field_name) = expr
            .split_once('.')
            .ok_or_else(|| format!("\"{{{{{expr}}}}}\": usa {{{{fuente.campo}}}}"))?;
        let src = sources
            .iter()
            .position(|d| d.name == src_name)
            .ok_or_else(|| format!("fuente de datos \"{src_name}\" no declarada en \"data\""))?;
        let field = sources[src]
            .provider
            .fields()
            .iter()
            .position(|f| *f == field_name)
            .ok_or_else(|| format!("\"{src_name}\" no tiene el campo \"{field_name}\""))?;
        sources[src].used = true;
        out.push(Seg::Var { src, field });
        rest = &after[close + 2..];
    }
    if !rest.is_empty() {
        out.push(Seg::Lit(rest.to_owned()));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_clock_example() {
        let w = load(include_str!("../examples/clock/widget.json")).unwrap();
        assert_eq!((w.w, w.h, w.surface), (260.0, 120.0, Surface::Glass));
        assert_eq!(w.sources.len(), 1);
        assert_eq!(w.sources[0].every_ms, 1000);
        assert!(w.sources[0].used);
        assert_eq!(w.nodes.len(), 5);
        let Node::Text { tpl, style } = &w.nodes[2] else {
            panic!()
        };
        assert_eq!(*style, Style::Display);
        assert_eq!(
            tpl,
            &[
                Seg::Var { src: 0, field: 0 },
                Seg::Lit(":".into()),
                Seg::Var { src: 0, field: 1 }
            ]
        );
    }

    #[test]
    fn intervals() {
        assert_eq!(parse_interval("1s"), Some(1000));
        assert_eq!(parse_interval("5m"), Some(300_000));
        assert_eq!(parse_interval("0s"), None);
        assert_eq!(parse_interval("1"), None);
    }

    #[test]
    fn rejects_bad_widgets() {
        let base = include_str!("../examples/clock/widget.json");
        for (from, to) in [
            ("\"1s\"", "\"100ms\""),
            ("{{now.ss}}", "{{now.xx}}"),
            ("{{now.ss}}", "{{later.ss}}"),
            ("\"caption\"", "\"huge\""),
            ("\"row\"", "\"grid\""),
            ("\"format\": 0", "\"format\": 1"),
            ("\"w\": 260", "\"w\": 5"),
        ] {
            let src = base.replacen(from, to, 1);
            assert!(load(&src).is_err(), "{from} -> {to}");
        }
    }

    #[test]
    fn unused_source_is_not_started() {
        let src = include_str!("../examples/clock/widget.json")
            .replace("{{now.hh}}:{{now.mm}}", "hola")
            .replace("{{now.ss}}", "")
            .replace("{{now.date_long}}", "");
        assert!(!load(&src).unwrap().sources[0].used);
    }

    const BASE: &str = include_str!("../examples/clock/widget.json");
    const SYSTEM: &str = include_str!("../examples/system/widget.json");

    #[test]
    fn loads_system_example() {
        let w = load(SYSTEM).unwrap();
        assert_eq!(w.sources.len(), 1);
        assert_eq!(w.sources[0].provider, Provider::System);
        assert!(w.sources[0].used);
        let bars = w.nodes.iter().filter(|n| matches!(n, Node::Bar(_))).count();
        assert_eq!(bars, 2);
        let ring = w.nodes.iter().find_map(|n| match n {
            Node::Ring { value, label } => Some((*value, label.len())),
            _ => None,
        });
        assert_eq!(ring, Some((Num::Var { src: 0, field: 1 }, 2)));
    }

    /// Valida `value` de `bar` y `ring`, y dónde puede ir una barra.
    #[test]
    fn bar_and_ring_limits() {
        let with_ui = |ui: &str| {
            let start = SYSTEM.find("\"ui\"").unwrap();
            format!("{}\"ui\": {ui}\n}}", &SYSTEM[..start])
        };
        let ok = [
            r#"{"type":"bar","value":0}"#,
            r#"{"type":"bar","value":100}"#,
            r#"{"type":"bar","value":"{{sys.disk_free}}"}"#,
            r#"{"type":"bar","value":" {{ sys.cpu }} "}"#,
            r#"{"type":"ring","value":42.5}"#,
            r#"{"type":"row","children":[{"type":"ring","value":"{{sys.mem}}","label":"{{sys.mem}}%"}]}"#,
        ];
        for ui in ok {
            assert!(load(&with_ui(ui)).is_ok(), "{ui}");
        }
        let bad = [
            (r#"{"type":"bar"}"#, "falta"),
            (r#"{"type":"bar","value":-1}"#, "0 a 100"),
            (r#"{"type":"bar","value":100.5}"#, "0 a 100"),
            (r#"{"type":"bar","value":"50"}"#, "0 a 100"),
            (r#"{"type":"bar","value":true}"#, "0 a 100"),
            (r#"{"type":"bar","value":"{{sys.cpu}} %"}"#, "0 a 100"),
            (r#"{"type":"bar","value":"{{sys.mem_mb}}"}"#, "porcentaje"),
            (r#"{"type":"bar","value":"{{sys.gpu}}"}"#, "campo"),
            (r#"{"type":"ring","value":5,"label":7}"#, "label"),
            (r#"{"type":"ring","value":5,"label":"{{sys.x}}"}"#, "campo"),
            (
                r#"{"type":"row","children":[{"type":"bar","value":5}]}"#,
                "row",
            ),
            (
                r#"{"type":"row","children":[{"type":"column","children":[{"type":"bar","value":5}]}]}"#,
                "row",
            ),
        ];
        for (ui, why) in bad {
            let err = load(&with_ui(ui)).unwrap_err();
            assert!(err.contains(why), "{ui}: {err}");
        }
        // Un campo de `time` no es un porcentaje.
        let clock = BASE.replace(
            r#"{ "type": "text", "value": "{{now.ss}}", "style": "caption" }"#,
            r#"{ "type": "ring", "value": "{{now.ss}}" }"#,
        );
        assert!(load(&clock).unwrap_err().contains("porcentaje"));
        // El intervalo mínimo de `system` es 1 s.
        assert!(load(&SYSTEM.replace("\"2s\"", "\"0s\"")).is_err());
    }

    // Antes en json.rs: ahora comprueban el lector a través de `load`.

    #[test]
    fn json_escapes_and_utf8() {
        let src = format!(
            "\u{feff}{}",
            BASE.replace("\"Clock\"", r#""Rel\u00f3j \ud83d\ude00\n""#)
        );
        assert_eq!(load(&src).unwrap().name, "Relój 😀\n");
    }

    #[test]
    fn json_numbers() {
        for (w, want) in [("2.6e2", 260.0), ("260.5", 260.5), ("1E3", 1000.0)] {
            let src = BASE.replace("\"w\": 260", &format!("\"w\": {w}"));
            assert_eq!(load(&src).unwrap().w, want, "{w}");
        }
        for w in ["1e999", "-260", "\"260\"", "01"] {
            let src = BASE.replace("\"w\": 260", &format!("\"w\": {w}"));
            assert!(load(&src).is_err(), "{w}");
        }
    }

    #[test]
    fn json_malformed() {
        for bad in [
            String::new(),
            "{".into(),
            BASE.replace("\"name\": \"Clock\",", "\"name\": \"Clock\",,"),
            BASE.replace("\"1s\" }", "\"1s\", }"),
            BASE.replace("\"Clock\"", "\"Cl\\xock\""),
            BASE.replace("\"Clock\"", "\"Cl\nock\""),
            BASE.replace("\"Clock\"", r#""\ud800""#),
            format!("{BASE} 2"),
        ] {
            assert!(load(&bad).is_err(), "{bad:?}");
        }
        let deep = "[".repeat(200) + &"]".repeat(200);
        assert!(load(&deep).is_err());
    }

    #[test]
    fn engine_limits() {
        // Manifiesto demasiado grande, aunque sea JSON válido.
        let big = BASE.replacen(
            '{',
            &format!("{{\"pad\": \"{}\",", "x".repeat(300 * 1024)),
            1,
        );
        assert!(load(&big).unwrap_err().contains("256 KB"));

        // Anidamiento de la UI.
        let nest = |n: usize| {
            let mut ui = r#"{"type":"text","value":"x","style":"caption"}"#.to_string();
            for _ in 1..n {
                ui = format!(r#"{{"type":"column","children":[{ui}]}}"#);
            }
            let start = BASE.find("\"ui\"").unwrap();
            format!("{}\"ui\": {ui}\n}}", &BASE[..start])
        };
        assert!(load(&nest(MAX_UI_DEPTH)).is_ok());
        assert!(
            load(&nest(MAX_UI_DEPTH + 1))
                .unwrap_err()
                .contains("anidamiento")
        );

        // Número de nodos.
        let kids = vec![r#"{"type":"text","value":"x","style":"caption"}"#; MAX_NODES];
        let start = BASE.find("\"ui\"").unwrap();
        let wide = format!(
            "{}\"ui\": {{\"type\":\"column\",\"children\":[{}]}}\n}}",
            &BASE[..start],
            kids.join(",")
        );
        assert!(load(&wide).unwrap_err().contains("nodos"));
    }

    #[test]
    fn assets_weight() {
        let dir = std::env::temp_dir().join(format!("harusaka-assets-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(check_assets(&dir).is_ok(), "sin assets/ es válido");
        std::fs::create_dir_all(dir.join("img")).unwrap();
        std::fs::write(dir.join("img/a.bin"), vec![0u8; 1024 * 1024]).unwrap();
        assert!(check_assets(&dir).is_ok());
        std::fs::write(dir.join("b.bin"), vec![0u8; 1024 * 1024 + 1]).unwrap();
        let err = check_assets(&dir).unwrap_err();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(err.contains("2 MB"), "{err}");
    }
}
