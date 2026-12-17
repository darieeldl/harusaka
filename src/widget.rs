//! Modelo de un widget cargado desde `widget.json` (formato 0).
//!
//! La carga valida todo de una vez y resuelve las plantillas `{{fuente.campo}}`
//! a índices, de modo que en ejecución no se busca nada por nombre.

use crate::json::{self, Value};
use crate::time;

/// Límites que impone el motor, sea cual sea el widget.
pub const MAX_JSON_BYTES: u64 = 256 * 1024;
pub const MAX_NODES: usize = 256;
pub const MIN_SIZE: u32 = 40;
pub const MAX_SIZE: u32 = 1600;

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

pub struct Source {
    pub name: String,
    pub provider: Provider,
    pub every_ms: u32,
    /// Lo usa al menos un texto; si no, el proveedor no se arranca.
    pub used: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Provider {
    Time,
}

impl Provider {
    fn from_name(s: &str) -> Option<Self> {
        match s {
            "time" => Some(Self::Time),
            _ => None,
        }
    }
    pub fn fields(self) -> &'static [&'static str] {
        match self {
            Self::Time => time::FIELDS,
        }
    }
    /// Intervalo mínimo permitido para este proveedor.
    fn min_every_ms(self) -> u32 {
        match self {
            Self::Time => 1000,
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

#[derive(Debug)]
pub enum Node {
    Column(Vec<usize>),
    Row(Vec<usize>),
    Text { tpl: Vec<Seg>, style: Style },
}

pub fn load(src: &str) -> Result<Widget, String> {
    let root = json::parse(src)?;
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
        let data = data.as_obj().ok_or("\"data\" debe ser un objeto")?;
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
    build(req("ui")?, &mut sources, &mut nodes, "ui")?;
    Ok(Widget {
        name,
        w,
        h,
        surface,
        sources,
        nodes,
    })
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
) -> Result<usize, String> {
    if nodes.len() >= MAX_NODES {
        return Err(format!("el widget supera el límite de {MAX_NODES} nodos"));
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
                .and_then(Value::as_arr)
                .ok_or_else(|| format!("{path}: \"{ty}\" necesita \"children\""))?;
            let mut kids = Vec::with_capacity(list.len());
            for (i, c) in list.iter().enumerate() {
                kids.push(build(c, sources, nodes, &format!("{path}.children[{i}]"))?);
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
        "grid" | "list" | "spacer" | "image" | "input" | "bar" | "ring" | "sparkline"
        | "heatmap" => return Err(format!("{path}: componente \"{ty}\" aún no implementado")),
        _ => return Err(format!("{path}: componente \"{ty}\" desconocido")),
    };
    nodes[idx] = node;
    Ok(idx)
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
            ("\"row\"", "\"ring\""),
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
}
