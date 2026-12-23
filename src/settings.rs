//! Ajustes de un widget (`"settings"` en `widget.json`): lo que cada copia
//! puede cambiar, como la ciudad del clima o las unidades.
//!
//! El widget declara cada ajuste con su tipo y su valor por defecto; cada
//! copia guarda sus valores en `escritorio.json` (ver `desk`). Se usan como
//! `{{settings.<ajuste>.<campo>}}` en los textos y en la `url` de
//! `http-json`. Los valores guardados vienen de un archivo que cualquiera
//! puede editar, así que se validan contra la declaración: un valor que no
//! encaja se sustituye por el de por defecto.
//!
//! Tipos (v0):
//! - `place`: un lugar, `{ "name": "Madrid", "lat": 40.4168, "lon": -3.7038 }`.
//!   Campos `name`, `lat`, `lon`.
//! - `choice`: una opción de una lista fija. Cada opción tiene `label` y los
//!   mismos campos de texto (p. ej. `temp: "celsius"`). Campos `label` y los
//!   de las opciones. Lo que se guarda es la clave de la opción.
//! - `zone`: una zona horaria de Windows, o la hora local del equipo.
//!   `"default": "local"`. Campos `name` (lo que se enseña, p. ej. «Lima»;
//!   «Hora local» con la del equipo) e `id` (la clave de Windows, p. ej.
//!   `SA Pacific Standard Time`). Se guarda `"local"` o
//!   `{ "id": "SA Pacific Standard Time", "name": "Lima" }`; la usa una
//!   fuente `time` con `"zone": "<ajuste>"`.

use serde_json::{Map, Value, json};

/// Ajustes por widget, opciones por `choice`, campos por opción.
pub const MAX_SETTINGS: usize = 8;
pub const MAX_OPTIONS: usize = 16;
pub const MAX_OPTION_FIELDS: usize = 8;
/// Caracteres de un nombre de lugar, de una etiqueta y de un valor.
pub const MAX_TEXT: usize = 64;

#[derive(Clone, Debug, PartialEq)]
pub struct Setting {
    pub name: String,
    /// Lo que se ve en el menú y en Studio.
    pub label: String,
    pub kind: Kind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Place {
        default: Place,
    },
    Choice {
        /// Campos de cada opción, además de `label`.
        fields: Vec<String>,
        options: Vec<Choice>,
        default: usize,
    },
    /// Por defecto, la hora local (`None`) o una zona del autor.
    Zone {
        default: Option<Zone>,
    },
}

/// Una zona horaria de Windows elegida para una copia.
#[derive(Clone, Debug, PartialEq)]
pub struct Zone {
    /// Clave en `HKLM\…\Time Zones` (p. ej. `SA Pacific Standard Time`).
    pub id: String,
    /// Lo que se enseña (p. ej. «Lima»).
    pub name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub name: String,
    pub lat: f64,
    pub lon: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    /// Clave que se guarda.
    pub id: String,
    pub label: String,
    /// Un valor por cada campo de [`Kind::Choice`], en el mismo orden.
    pub values: Vec<String>,
}

/// El valor de un ajuste en una copia.
#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Place(Place),
    /// Índice de la opción.
    Choice(usize),
    /// `None`: la hora local.
    Zone(Option<Zone>),
}

impl Val {
    /// La zona elegida, si es un ajuste `zone` con una (no la hora local).
    pub fn zone(&self) -> Option<&Zone> {
        match self {
            Val::Zone(z) => z.as_ref(),
            _ => None,
        }
    }
}

const PLACE_FIELDS: &[&str] = &["name", "lat", "lon"];
const ZONE_FIELDS: &[&str] = &["name", "id"];
/// Lo que enseña `name` con la hora del equipo.
pub fn local_name() -> &'static str {
    crate::lang::t("Local time", "Hora local")
}

impl Setting {
    /// Índice del campo `name` (`name`, `lat`, `lon`; o `label` y los de las
    /// opciones).
    pub fn field_index(&self, name: &str) -> Option<usize> {
        match &self.kind {
            Kind::Place { .. } => PLACE_FIELDS.iter().position(|f| *f == name),
            Kind::Zone { .. } => ZONE_FIELDS.iter().position(|f| *f == name),
            Kind::Choice { fields, .. } => {
                if name == "label" {
                    Some(0)
                } else {
                    fields.iter().position(|f| f == name).map(|i| i + 1)
                }
            }
        }
    }

    pub fn default_val(&self) -> Val {
        match &self.kind {
            Kind::Place { default } => Val::Place(default.clone()),
            Kind::Choice { default, .. } => Val::Choice(*default),
            Kind::Zone { default } => Val::Zone(default.clone()),
        }
    }

    /// El texto del campo `field` con el valor `v`.
    pub fn text(&self, v: &Val, field: usize) -> String {
        match (&self.kind, v) {
            (Kind::Place { .. }, Val::Place(p)) => match field {
                0 => p.name.clone(),
                1 => coord(p.lat),
                _ => coord(p.lon),
            },
            (Kind::Choice { options, .. }, Val::Choice(i)) => {
                let o = &options[*i];
                match field {
                    0 => o.label.clone(),
                    f => o.values[f - 1].clone(),
                }
            }
            (Kind::Zone { .. }, Val::Zone(Some(z))) => match field {
                0 => z.name.clone(),
                _ => z.id.clone(),
            },
            (Kind::Zone { .. }, Val::Zone(None)) => match field {
                0 => local_name().to_owned(),
                _ => String::new(),
            },
            _ => String::new(),
        }
    }

    /// El valor guardado `saved`, si encaja con el ajuste.
    pub fn parse_val(&self, saved: &Value) -> Option<Val> {
        match &self.kind {
            Kind::Place { .. } => parse_place(saved).map(Val::Place),
            Kind::Choice { options, .. } => {
                let id = saved.as_str()?;
                options.iter().position(|o| o.id == id).map(Val::Choice)
            }
            Kind::Zone { .. } => parse_zone(saved).map(Val::Zone),
        }
    }

    /// La declaración, para Studio: nombre, título, tipo y, en un `choice`,
    /// sus opciones (id y título).
    pub fn decl_json(&self) -> Value {
        match &self.kind {
            Kind::Place { .. } => {
                json!({ "name": self.name, "label": self.label, "type": "place" })
            }
            Kind::Zone { .. } => json!({ "name": self.name, "label": self.label, "type": "zone" }),
            Kind::Choice { options, .. } => json!({
                "name": self.name,
                "label": self.label,
                "type": "choice",
                "options": options
                    .iter()
                    .map(|o| json!({ "id": o.id, "label": o.label }))
                    .collect::<Vec<_>>(),
            }),
        }
    }

    fn val_json(&self, v: &Val) -> Value {
        match (&self.kind, v) {
            (_, Val::Place(p)) => json!({ "name": p.name, "lat": p.lat, "lon": p.lon }),
            (Kind::Choice { options, .. }, Val::Choice(i)) => json!(options[*i].id),
            (_, Val::Zone(None)) => json!("local"),
            (_, Val::Zone(Some(z))) => json!({ "id": z.id, "name": z.name }),
            _ => Value::Null,
        }
    }
}

/// Coordenada con 4 decimales (~10 m), sin «-0».
fn coord(x: f64) -> String {
    let s = format!("{x:.4}");
    if s == "-0.0000" { "0.0000".into() } else { s }
}

/// Un texto corto que se puede enseñar: sin caracteres de control ni vacío.
fn short_text(v: &Value) -> Option<String> {
    let s = v.as_str()?;
    (!s.trim().is_empty() && s.chars().count() <= MAX_TEXT && !s.chars().any(char::is_control))
        .then(|| s.to_owned())
}

fn parse_place(v: &Value) -> Option<Place> {
    let name = short_text(v.get("name")?)?;
    let lat = v
        .get("lat")?
        .as_f64()
        .filter(|x| (-90.0..=90.0).contains(x))?;
    let lon = v
        .get("lon")?
        .as_f64()
        .filter(|x| (-180.0..=180.0).contains(x))?;
    Some(Place { name, lat, lon })
}

/// `"local"` → `Some(None)`; `{ "id": …, "name": … }` con una zona que
/// existe en este Windows → `Some(Some(zona))`; si no, `None`.
fn parse_zone(v: &Value) -> Option<Option<Zone>> {
    if v.as_str() == Some("local") {
        return Some(None);
    }
    let id = v.get("id")?.as_str()?;
    let name = short_text(v.get("name")?)?;
    zone_exists(id).then(|| {
        Some(Zone {
            id: id.to_owned(),
            name,
        })
    })
}

/// Clave de las zonas horarias de Windows.
pub const ZONES_KEY: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Time Zones";

/// `id` es una zona horaria de este Windows. Antes de abrir el registro, que
/// tenga la forma de una clave de zona (letras, cifras, espacios, `-+.()`).
pub fn zone_exists(id: &str) -> bool {
    use windows::Win32::System::Registry::{
        HKEY_LOCAL_MACHINE, KEY_READ, RegCloseKey, RegOpenKeyExW,
    };
    let shaped = !id.trim().is_empty()
        && id.len() <= MAX_TEXT
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b" -+.()".contains(&b));
    if !shaped {
        return false;
    }
    let path = windows::core::HSTRING::from(format!(r"{ZONES_KEY}\{id}"));
    let mut key = Default::default();
    unsafe {
        let ok = RegOpenKeyExW(HKEY_LOCAL_MACHINE, &path, None, KEY_READ, &mut key).is_ok();
        if ok {
            let _ = RegCloseKey(key);
        }
        ok
    }
}

/// Nombre de ajuste, de campo o de opción: letras ASCII, cifras y `_`.
pub fn valid_key(k: &str) -> bool {
    !k.is_empty() && k.len() <= 32 && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// `"settings"` de `widget.json` (sin la clave, ninguno).
pub fn parse(v: Option<&Value>) -> Result<Vec<Setting>, String> {
    let Some(v) = v else {
        return Ok(Vec::new());
    };
    let obj = v.as_object().ok_or(crate::lang::t(
        "\"settings\" must be an object",
        "\"settings\" debe ser un objeto",
    ))?;
    if obj.len() > MAX_SETTINGS {
        return Err(crate::tr!(
            "\"settings\" allows at most {MAX_SETTINGS} settings",
            "\"settings\" admite como mucho {MAX_SETTINGS} ajustes"
        ));
    }
    obj.iter()
        .map(|(name, def)| parse_one(name, def).map_err(|e| format!("settings.{name}: {e}")))
        .collect()
}

fn parse_one(name: &str, def: &Value) -> Result<Setting, String> {
    if !valid_key(name) {
        return Err(crate::lang::t(
            "the name can only have letters, digits and “_”",
            "el nombre solo puede llevar letras, cifras y «_»",
        )
        .into());
    }
    let label = def.get("label").and_then(short_text).ok_or_else(|| {
        crate::tr!(
            "\"label\" is missing (text of up to {MAX_TEXT} characters)",
            "falta \"label\" (un texto de hasta {MAX_TEXT} caracteres)"
        )
    })?;
    let kind = match def.get("type").and_then(Value::as_str) {
        Some("place") => {
            let default = def.get("default").and_then(parse_place).ok_or(
                crate::lang::t("\"default\" must be { \"name\": \"Madrid\", \"lat\": 40.4168, \"lon\": -3.7038 }", "\"default\" debe ser { \"name\": \"Madrid\", \"lat\": 40.4168, \"lon\": -3.7038 }"),
            )?;
            Kind::Place { default }
        }
        Some("choice") => parse_choice(def)?,
        Some("zone") => {
            let default = def.get("default").and_then(parse_zone).ok_or(
                crate::lang::t("\"default\" must be \"local\" (the computer’s time) or a Windows time zone: { \"id\": \"Tokyo Standard Time\", \"name\": \"Tokyo\" }", "\"default\" debe ser \"local\" (la hora del equipo) o una zona de Windows: { \"id\": \"Tokyo Standard Time\", \"name\": \"Tokio\" }"),
            )?;
            Kind::Zone { default }
        }
        Some(t) => {
            return Err(crate::tr!(
                "unknown type \"{t}\" (use \"place\", \"choice\" or \"zone\"; if the widget is for a newer version of Harusaka, update Harusaka)",
                "tipo \"{t}\" desconocido (usa \"place\", \"choice\" o \"zone\"; si el widget es para una versión más nueva de Harusaka, actualiza Harusaka)"
            ));
        }
        None => {
            return Err(crate::lang::t(
                "\"type\" is missing (\"place\", \"choice\" or \"zone\")",
                "falta \"type\" (\"place\", \"choice\" o \"zone\")",
            )
            .into());
        }
    };
    Ok(Setting {
        name: name.to_owned(),
        label,
        kind,
    })
}

/// `"options": { "metric": { "label": "°C", "temp": "celsius" }, … }`,
/// `"default": "metric"`.
fn parse_choice(def: &Value) -> Result<Kind, String> {
    let opts = def
        .get("options")
        .and_then(Value::as_object)
        .ok_or(crate::lang::t(
            "\"options\" is missing",
            "falta \"options\"",
        ))?;
    if opts.is_empty() || opts.len() > MAX_OPTIONS {
        return Err(crate::tr!(
            "\"options\" must have between 1 and {MAX_OPTIONS} options",
            "\"options\" debe tener entre 1 y {MAX_OPTIONS} opciones"
        ));
    }
    let mut fields: Option<Vec<String>> = None;
    let mut options = Vec::with_capacity(opts.len());
    for (id, o) in opts {
        let ctx = |e: &str| format!("options.{id}: {e}");
        if !valid_key(id) {
            return Err(ctx(crate::lang::t(
                "the key can only have letters, digits and “_”",
                "la clave solo puede llevar letras, cifras y «_»",
            )));
        }
        let o = o.as_object().ok_or_else(|| {
            ctx(crate::lang::t(
                "it must be an object with \"label\"",
                "debe ser un objeto con \"label\"",
            ))
        })?;
        let label = o
            .get("label")
            .and_then(short_text)
            .ok_or_else(|| ctx(crate::lang::t("\"label\" is missing", "falta \"label\"")))?;
        let mine: Vec<String> = o.keys().filter(|k| *k != "label").cloned().collect();
        if mine.len() > MAX_OPTION_FIELDS || !mine.iter().all(|k| valid_key(k)) {
            return Err(ctx(&crate::tr!(
                "up to {MAX_OPTION_FIELDS} fields, with letters, digits and “_”",
                "hasta {MAX_OPTION_FIELDS} campos, con letras, cifras y «_»"
            )));
        }
        let fields = fields.get_or_insert_with(|| mine.clone());
        if *fields != mine {
            return Err(ctx(crate::lang::t(
                "all options must have the same fields",
                "todas las opciones deben tener los mismos campos",
            )));
        }
        let values = mine
            .iter()
            .map(|k| {
                o.get(k).and_then(short_text).ok_or_else(|| {
                    ctx(&crate::tr!(
                        "\"{k}\" must be text of up to {MAX_TEXT} characters",
                        "\"{k}\" debe ser un texto de hasta {MAX_TEXT} caracteres"
                    ))
                })
            })
            .collect::<Result<_, _>>()?;
        options.push(Choice {
            id: id.clone(),
            label,
            values,
        });
    }
    let default = match def.get("default").and_then(Value::as_str) {
        Some(d) => options.iter().position(|o| o.id == d).ok_or_else(|| {
            crate::tr!(
                "\"default\": “{d}” isn’t one of the options",
                "\"default\": «{d}» no es una de las opciones"
            )
        })?,
        None => {
            return Err(crate::lang::t(
                "\"default\" is missing (the key of an option)",
                "falta \"default\" (la clave de una opción)",
            )
            .into());
        }
    };
    Ok(Kind::Choice {
        fields: fields.unwrap_or_default(),
        options,
        default,
    })
}

/// Valores de una copia: los guardados que encajan y, si no, los de por
/// defecto.
pub fn values(settings: &[Setting], saved: &Map<String, Value>) -> Vec<Val> {
    settings
        .iter()
        .map(|s| {
            saved
                .get(&s.name)
                .and_then(|v| s.parse_val(v))
                .unwrap_or_else(|| s.default_val())
        })
        .collect()
}

/// Los valores en la forma en que se guardan.
pub fn to_map(settings: &[Setting], vals: &[Val]) -> Map<String, Value> {
    settings
        .iter()
        .zip(vals)
        .map(|(s, v)| (s.name.clone(), s.val_json(v)))
        .collect()
}

/// Codifica `s` para ponerlo en una URL: todo menos `A–Z a–z 0–9 - . _ ~`.
pub fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decl() -> Value {
        serde_json::from_str(
            r#"{
              "city": { "type": "place", "label": "Ciudad", "default": { "name": "Madrid", "lat": 40.4168, "lon": -3.7038 } },
              "units": { "type": "choice", "label": "Unidades", "default": "metric", "options": {
                "metric": { "label": "°C · km/h", "temp": "celsius", "wind": "kmh" },
                "imperial": { "label": "°F · mph", "temp": "fahrenheit", "wind": "mph" } } }
            }"#,
        )
        .unwrap()
    }

    #[test]
    fn parses_and_resolves() {
        let s = parse(Some(&decl())).unwrap();
        assert_eq!(s.len(), 2);
        let city = s.iter().find(|x| x.name == "city").unwrap();
        let units = s.iter().find(|x| x.name == "units").unwrap();
        assert_eq!(city.field_index("lat"), Some(1));
        assert_eq!(units.field_index("label"), Some(0));
        assert_eq!(units.field_index("wind"), Some(2));
        assert_eq!(units.field_index("x"), None);

        // Sin nada guardado, los de por defecto.
        let v = values(&s, &Map::new());
        let ci = s.iter().position(|x| x.name == "city").unwrap();
        let ui = s.iter().position(|x| x.name == "units").unwrap();
        assert_eq!(s[ci].text(&v[ci], 0), "Madrid");
        assert_eq!(s[ci].text(&v[ci], 2), "-3.7038");
        assert_eq!(s[ui].text(&v[ui], 1), "celsius");

        // Valores guardados válidos; los que no encajan se ignoran.
        let saved: Map<String, Value> = serde_json::from_str(
            r#"{ "city": { "name": "Lima", "lat": -12.0464, "lon": -77.0428 }, "units": "imperial" }"#,
        )
        .unwrap();
        let v = values(&s, &saved);
        assert_eq!(s[ci].text(&v[ci], 0), "Lima");
        assert_eq!(s[ui].text(&v[ui], 0), "°F · mph");
        // Ida y vuelta.
        assert_eq!(values(&s, &to_map(&s, &v)), v);
        for bad in [
            r#"{ "city": { "name": "", "lat": 1, "lon": 1 } }"#,
            r#"{ "city": { "name": "X", "lat": 91, "lon": 1 } }"#,
            r#"{ "city": { "name": "X\n", "lat": 1, "lon": 1 } }"#,
            r#"{ "city": "Lima", "units": "kelvin" }"#,
        ] {
            let saved: Map<String, Value> = serde_json::from_str(bad).unwrap();
            assert_eq!(values(&s, &saved), values(&s, &Map::new()), "{bad}");
        }
    }

    #[test]
    fn rejects_bad_declarations() {
        let with = |f: &dyn Fn(&mut Value)| {
            let mut d = decl();
            f(&mut d);
            parse(Some(&d)).unwrap_err()
        };
        assert!(with(&|d| d["units"]["default"] = json!("kelvin")).contains("default"));
        assert!(
            with(&|d| d["units"]["options"]["imperial"]["extra"] = json!("x"))
                .contains("mismos campos")
        );
        assert!(with(&|d| d["units"]["type"] = json!("slider")).contains("desconocido"));
        assert!(with(&|d| d["city"]["default"]["lat"] = json!(200)).contains("default"));
        assert!(with(&|d| d["city"]["label"] = json!("")).contains("label"));
        assert!(
            with(&|d| {
                d["bad name"] = d["city"].clone();
            })
            .contains("nombre")
        );
        assert!(parse(Some(&json!([]))).is_err());
    }

    #[test]
    fn zones() {
        let s = parse(Some(&json!({
            "zone": { "type": "zone", "label": "Zona horaria", "default": "local" }
        })))
        .unwrap();
        let z = &s[0];
        assert_eq!(z.field_index("name"), Some(0));
        assert_eq!(z.field_index("id"), Some(1));
        // Sin nada guardado, la hora local.
        let v = values(&s, &Map::new());
        assert_eq!(v[0], Val::Zone(None));
        assert_eq!(z.text(&v[0], 0), "Hora local");
        // Una zona que existe en Windows.
        let saved: Map<String, Value> = serde_json::from_str(
            r#"{ "zone": { "id": "SA Pacific Standard Time", "name": "Lima" } }"#,
        )
        .unwrap();
        let v = values(&s, &saved);
        assert_eq!(z.text(&v[0], 0), "Lima");
        assert_eq!(v[0].zone().unwrap().id, "SA Pacific Standard Time");
        assert_eq!(values(&s, &to_map(&s, &v)), v);
        assert_eq!(to_map(&s, &[Val::Zone(None)])["zone"], json!("local"));
        // Zonas que no existen o con forma rara: la hora local.
        for bad in [
            r#"{ "zone": { "id": "Marte Standard Time", "name": "Marte" } }"#,
            r#"{ "zone": { "id": "..\\..\\Run", "name": "X" } }"#,
            r#"{ "zone": { "id": "SA Pacific Standard Time", "name": "" } }"#,
            r#"{ "zone": "Lima" }"#,
        ] {
            let saved: Map<String, Value> = serde_json::from_str(bad).unwrap();
            assert_eq!(values(&s, &saved)[0], Val::Zone(None), "{bad}");
        }
        let with = |default: Value| {
            parse(Some(
                &json!({ "z": { "type": "zone", "label": "Z", "default": default } }),
            ))
        };
        assert!(with(json!("UTC")).is_err());
        assert!(with(json!({ "id": "Marte Standard Time", "name": "Marte" })).is_err());
        // Una zona del autor: sale sin nada guardado, y «local» la cambia.
        let s = with(json!({ "id": "Tokyo Standard Time", "name": "Tokio" })).unwrap();
        assert_eq!(s[0].text(&values(&s, &Map::new())[0], 0), "Tokio");
        let saved: Map<String, Value> = serde_json::from_str(r#"{ "z": "local" }"#).unwrap();
        assert_eq!(values(&s, &saved)[0], Val::Zone(None));
    }

    #[test]
    fn encoding() {
        assert_eq!(url_encode("São Paulo"), "S%C3%A3o%20Paulo");
        assert_eq!(url_encode("-12.0464"), "-12.0464");
        assert_eq!(url_encode("a&b=c"), "a%26b%3Dc");
        assert_eq!(coord(-0.00001), "0.0000");
    }
}
