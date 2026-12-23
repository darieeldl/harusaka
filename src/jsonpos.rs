//! Línea y columna de un error de `widget.json`, para que quien crea un
//! widget vaya directo al sitio.
//!
//! Los errores de sintaxis traen su posición de `serde_json`. Los de
//! contenido empiezan por la ruta de lo que falla (`ui.children[1]:`,
//! `data.now.every:`, `"version"`): se busca esa ruta en el texto, que ya
//! pasó por `serde_json`, con un recorrido mínimo que solo salta valores. Si
//! algo no cuadra, el error se enseña sin posición: nunca se adivina.

use serde_json::Value;

/// Un paso de una ruta: una clave de objeto o una posición de lista.
#[derive(Debug, PartialEq)]
enum Step {
    Key(String),
    Index(usize),
}

/// `(línea, columna)` del error `msg` de `widget::load` sobre `src` (sin BOM),
/// contadas desde 1; la columna, en caracteres.
pub fn locate(src: &str, msg: &str) -> Option<(usize, usize)> {
    if let Err(e) = serde_json::from_str::<Value>(src) {
        return (e.line() > 0).then(|| (e.line(), char_column(src, e.line(), e.column())));
    }
    let root: Value = serde_json::from_str(src).ok()?;
    let path = path_of(msg, &root)?;
    let at = find(src.as_bytes(), &path)?;
    Some(line_col(src, at))
}

/// Mensaje de sintaxis de `serde_json`, en castellano y sin la posición
/// (va aparte). Lo que no se reconoce se deja como viene.
pub fn syntax_message(e: &serde_json::Error, src: &str) -> String {
    let raw = e.to_string();
    let raw = raw.split(" at line ").next().unwrap_or(&raw);
    // El carácter donde se paró: los dos errores más comunes de quien viene
    // de JavaScript son los comentarios y las comillas simples.
    let here = src
        .lines()
        .nth(e.line().saturating_sub(1))
        .and_then(|l| l.get(e.column().saturating_sub(1)..))
        .and_then(|rest| rest.chars().next());
    match here {
        Some('/') => {
            return crate::lang::t(
                "JSON doesn’t allow comments (// or /* */)",
                "JSON no admite comentarios (// o /* */)",
            )
            .into();
        }
        Some('\'') => {
            return crate::lang::t(
                "in JSON, text and keys go in double quotes (\")",
                "en JSON los textos y las claves van entre comillas dobles (\")",
            )
            .into();
        }
        _ => {}
    }
    let es = if raw.starts_with("EOF while parsing") {
        crate::lang::t(
            "the file ends too soon: something isn’t closed (\"}\", \"]\" or a quote)",
            "el archivo se acaba antes de tiempo: falta cerrar algo (\"}\", \"]\" o unas comillas)",
        )
    } else {
        match raw {
            "expected `:`" => crate::lang::t(
                "a \":\" is missing after the key name",
                "falta \":\" después del nombre de la clave",
            ),
            "expected `,` or `]`" => crate::lang::t(
                "a \",\" is missing between items, or a \"]\" to close the list",
                "falta una \",\" entre los elementos, o \"]\" para cerrar la lista",
            ),
            "expected `,` or `}`" => crate::lang::t(
                "a \",\" is missing between keys, or a \"}\" to close the object",
                "falta una \",\" entre las claves, o \"}\" para cerrar el objeto",
            ),
            "expected value" | "expected ident" => crate::lang::t(
                "a value was expected here: text in quotes, a number, true, false, null, an object or a list",
                "aquí se esperaba un valor: un texto entre comillas, un número, true, false, null, un objeto o una lista",
            ),
            "key must be a string" => crate::lang::t(
                "key names go in double quotes (\")",
                "los nombres de las claves van entre comillas dobles (\")",
            ),
            "trailing comma" => crate::lang::t(
                "the \",\" before the closing bracket isn’t needed",
                "sobra la \",\" de antes del cierre",
            ),
            "trailing characters" => crate::lang::t(
                "there’s something after the end of the main object",
                "hay algo después del final del objeto principal",
            ),
            "invalid escape" => crate::lang::t(
                "\"\\\" inside text: use \\\\ for a backslash, or \\n for a line break",
                "\"\\\" dentro de un texto: usa \\\\ para escribir una barra, o \\n para un salto de línea",
            ),
            "invalid number" | "number out of range" => {
                crate::lang::t("invalid number", "número no válido")
            }
            "recursion limit exceeded" => {
                crate::lang::t("too many nested levels", "demasiados niveles anidados")
            }
            _ if raw.starts_with("control character") => crate::lang::t(
                "text can’t have a line break or a tab inside: use \\n or \\t",
                "un texto no puede tener un salto de línea ni un tabulador dentro: usa \\n o \\t",
            ),
            _ => return crate::tr!("Invalid JSON: {raw}", "JSON no válido: {raw}"),
        }
    };
    crate::tr!("Invalid JSON: {es}", "JSON no válido: {es}")
}

/// La ruta con que empieza `msg`: una o varias partes seguidas de `": "`
/// (`settings.units: options.c: …`) o una clave entre comillas al principio
/// (`"version" no válida…`). Solo la parte que existe en `root`.
fn path_of(msg: &str, root: &Value) -> Option<Vec<Step>> {
    let mut path = Vec::new();
    let mut rest = msg;
    if let Some(after) = rest.strip_prefix('"') {
        let key = after.split('"').next()?;
        path.push(Step::Key(key.to_owned()));
    } else {
        // `a.b[2].c` seguido de `:` o de un espacio (`size.w debe ser…`).
        while let Some(end) = rest.find([':', ' ']) {
            let token = &rest[..end];
            let steps = parse_path(token)?;
            let mut longer = path.iter().map(clone_step).collect::<Vec<_>>();
            longer.extend(steps);
            let exists = value_at(root, &longer).is_some();
            path = longer;
            if !exists {
                break;
            }
            match rest[end..].strip_prefix(": ") {
                Some(r) => rest = r,
                None => break,
            }
        }
    }
    // La parte más larga que existe: «falta "type"» apunta al nodo.
    while !path.is_empty() && value_at(root, &path).is_none() {
        path.pop();
    }
    (!path.is_empty()).then_some(path)
}

fn clone_step(s: &Step) -> Step {
    match s {
        Step::Key(k) => Step::Key(k.clone()),
        Step::Index(i) => Step::Index(*i),
    }
}

/// `ui.children[1].value` → pasos. `None` si no parece una ruta.
fn parse_path(token: &str) -> Option<Vec<Step>> {
    let mut steps = Vec::new();
    for part in token.split('.') {
        let (key, mut idx) = match part.find('[') {
            Some(k) => (&part[..k], &part[k..]),
            None => (part, ""),
        };
        let plain = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
        if key.is_empty() || !key.chars().all(plain) {
            return None;
        }
        steps.push(Step::Key(key.to_owned()));
        while let Some(r) = idx.strip_prefix('[') {
            let close = r.find(']')?;
            steps.push(Step::Index(r[..close].parse().ok()?));
            idx = &r[close + 1..];
        }
        if !idx.is_empty() {
            return None;
        }
    }
    Some(steps)
}

fn value_at<'a>(root: &'a Value, path: &[Step]) -> Option<&'a Value> {
    path.iter().try_fold(root, |v, s| match s {
        Step::Key(k) => v.as_object()?.get(k),
        Step::Index(i) => v.as_array()?.get(*i),
    })
}

/// Posición (en bytes) del valor en `path` dentro de un JSON válido.
fn find(src: &[u8], path: &[Step]) -> Option<usize> {
    let mut at = skip_ws(src, 0);
    for step in path {
        at = match step {
            Step::Key(k) => find_key(src, at, k)?,
            Step::Index(i) => find_index(src, at, *i)?,
        };
    }
    Some(at)
}

/// Dentro del objeto que empieza en `at`, el valor de `key`. Con claves
/// repetidas, la última (la que lee `serde_json`).
fn find_key(src: &[u8], at: usize, key: &str) -> Option<usize> {
    if src.get(at) != Some(&b'{') {
        return None;
    }
    let mut found = None;
    let mut i = skip_ws(src, at + 1);
    while src.get(i) == Some(&b'"') {
        let end = skip_string(src, i)?;
        // Las claves que importan aquí son ASCII sin escapes.
        let name = src.get(i + 1..end - 1)?;
        i = skip_ws(src, end);
        if src.get(i) != Some(&b':') {
            return None;
        }
        let value = skip_ws(src, i + 1);
        if name == key.as_bytes() {
            found = Some(value);
        }
        i = skip_ws(src, skip_value(src, value)?);
        match src.get(i) {
            Some(b',') => i = skip_ws(src, i + 1),
            _ => break,
        }
    }
    found
}

/// Dentro de la lista que empieza en `at`, el elemento `n`.
fn find_index(src: &[u8], at: usize, n: usize) -> Option<usize> {
    if src.get(at) != Some(&b'[') {
        return None;
    }
    let mut i = skip_ws(src, at + 1);
    for _ in 0..n {
        i = skip_ws(src, skip_value(src, i)?);
        if src.get(i) != Some(&b',') {
            return None;
        }
        i = skip_ws(src, i + 1);
    }
    (src.get(i).is_some_and(|&b| b != b']')).then_some(i)
}

fn skip_ws(src: &[u8], mut i: usize) -> usize {
    while src.get(i).is_some_and(|b| b" \t\r\n".contains(b)) {
        i += 1;
    }
    i
}

/// Fin (exclusivo) del texto entre comillas que empieza en `at`.
fn skip_string(src: &[u8], at: usize) -> Option<usize> {
    let mut i = at + 1;
    loop {
        match src.get(i)? {
            b'\\' => i += 2,
            b'"' => return Some(i + 1),
            _ => i += 1,
        }
    }
}

/// Fin (exclusivo) del valor que empieza en `at`, sin recursión: los
/// objetos y listas se saltan contando niveles.
fn skip_value(src: &[u8], at: usize) -> Option<usize> {
    match src.get(at)? {
        b'"' => skip_string(src, at),
        b'{' | b'[' => {
            let mut depth = 0usize;
            let mut i = at;
            loop {
                match src.get(i)? {
                    b'"' => {
                        i = skip_string(src, i)?;
                        continue;
                    }
                    b'{' | b'[' => depth += 1,
                    b'}' | b']' => {
                        depth -= 1;
                        if depth == 0 {
                            return Some(i + 1);
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
        }
        _ => {
            let mut i = at;
            while src.get(i).is_some_and(|b| !b",]} \t\r\n".contains(b)) {
                i += 1;
            }
            Some(i)
        }
    }
}

/// Línea y columna (en caracteres) del byte `at`, desde 1.
fn line_col(src: &str, at: usize) -> (usize, usize) {
    let before = src.get(..at).unwrap_or(src);
    let line = before.matches('\n').count() + 1;
    let start = before.rfind('\n').map_or(0, |k| k + 1);
    (line, before[start..].chars().count() + 1)
}

/// `serde_json` cuenta la columna en bytes: en caracteres, como los editores.
fn char_column(src: &str, line: usize, byte_col: usize) -> usize {
    let Some(text) = src.lines().nth(line.saturating_sub(1)) else {
        return byte_col;
    };
    let mut end = byte_col.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].chars().count().max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = r#"{
  "format": 1,
  "name": "Prueba",
  "size": { "w": 5, "h": 100 },
  "data": { "now": { "provider": "time", "every": "1x" } },
  "ui": { "type": "column", "children": [
    { "type": "text", "value": "a" },
    { "type": "text", "value": "ñ{\"[", "style": "huge" }
  ]}
}"#;

    #[test]
    fn finds_paths() {
        let at = |m: &str| locate(SRC, m);
        assert_eq!(at("\"name\" debe tener…"), Some((3, 11)));
        assert_eq!(at("size.w debe ser un número"), Some((4, 18)));
        assert_eq!(at("data.now.every: usa p. ej."), Some((5, 51)));
        assert_eq!(at("ui.children[1]: estilo \"huge\""), Some((8, 5)));
        // Más largo de lo que existe: apunta a lo que sí existe.
        assert_eq!(at("data.now.zone: …"), Some((5, 20)));
        assert_eq!(
            at("ui.children[1].children[4]: falta \"type\""),
            Some((8, 5))
        );
        // Sin ruta reconocible: sin posición.
        assert_eq!(at("el widget supera el límite"), None);
        assert_eq!(at("falta \"ui\""), None);
        assert_eq!(at("este widget usa el formato 7"), None);
    }

    #[test]
    fn chained_paths() {
        let src =
            "{\n \"settings\": {\n  \"u\": { \"options\": {\n   \"c\": { \"label\": 1 } } } } }";
        assert_eq!(locate(src, "settings.u: options.c: falta"), Some((4, 9)));
    }

    #[test]
    fn syntax_errors() {
        let check = |src: &str, line: usize, col: usize, has: &str| {
            let e = serde_json::from_str::<Value>(src).unwrap_err();
            let msg = syntax_message(&e, src);
            assert!(msg.contains(has), "{src}: {msg}");
            assert_eq!(locate(src, &msg), Some((line, col)), "{src}");
        };
        check("{\n  \"a\": 1\n  \"b\": 2\n}", 3, 3, "\",\"");
        check("{\n  \"a\": [1, 2,]\n}", 2, 14, "sobra");
        check("{\n  // hola\n  \"a\": 1\n}", 2, 3, "comentarios");
        check("{ 'a': 1 }", 1, 3, "comillas dobles");
        check("{ \"á\": \"x\", \"b\" 1 }", 1, 17, "\":\"");
        check("{ \"a\": {", 1, 8, "se acaba");
    }

    #[test]
    fn never_panics_on_odd_input() {
        for src in [
            "",
            "[]",
            "1",
            "{\"a\":\"\\\"\"}",
            "{\"ui\": [1, [2, {\"x\": \"]\"}]]}",
        ] {
            let _ = locate(src, "ui[1][1].x: algo");
            let _ = locate(src, "\"a");
        }
        assert_eq!(
            locate("{\"ui\": [1, [2, {\"x\": \"]\"}]]}", "ui[1][1].x: algo"),
            Some((1, 22))
        );
    }
}
