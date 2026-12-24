//! Escritorios guardados: varias composiciones de los mismos widgets, para
//! cambiar de una a otra.
//!
//! Cada uno es un archivo de `%APPDATA%\Harusaka\escritorios`, junto a la
//! carpeta de widgets: `<id>.json`, como `escritorio.json` (ver `desk`) y con
//! `nombre`. El que está puesto es `escritorio.json`, que dice cuál es
//! (`escritorio`): su archivo se pone al día al cambiar a otro. Al lado puede
//! estar su fondo de pantalla (`<id>.fondo.json`, ver `share`).
//!
//! Los widgets instalados son los mismos para todos. Uno que solo usa otro
//! escritorio no sale en el que está puesto (ver [`away`]).

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::desk::{self, Placement, Saved};

/// Escritorios guardados, como máximo.
pub const MAX_DESKS: usize = 12;
/// Caracteres de un nombre.
pub const MAX_NAME: usize = 40;

#[derive(Clone, Debug)]
pub struct Desk {
    pub id: String,
    pub name: String,
    pub saved: Saved,
}

/// La carpeta de los escritorios, por la de widgets.
pub fn dir(widgets: &Path) -> PathBuf {
    widgets.parent().unwrap_or(widgets).join("escritorios")
}

/// Un identificador nuestro: con él se hace un nombre de archivo.
pub fn valid_id(id: &str) -> bool {
    (1..=32).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn file(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.json"))
}

/// Un identificador nuevo: la hora, en orden de creación.
pub fn new_id(dir: &Path) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    (now..)
        .map(|n| format!("{n:x}"))
        .find(|id| !file(dir, id).exists())
        .unwrap_or_default()
}

/// Un nombre escrito por alguien: en una línea, sin caracteres raros y corto.
pub fn clean_name(s: &str) -> Option<String> {
    let ok = |c: &char| {
        !c.is_control()
            && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
    };
    let s: String = s.chars().filter(ok).collect();
    let s: String = s.trim().chars().take(MAX_NAME).collect();
    let s = s.trim_end();
    (!s.is_empty()).then(|| s.to_owned())
}

/// Los guardados, del más antiguo al más nuevo. Los que no se pueden leer no
/// cuentan.
pub fn list(dir: &Path) -> Vec<Desk> {
    let mut ids: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|e| {
            Some(
                e.ok()?
                    .file_name()
                    .to_str()?
                    .strip_suffix(".json")?
                    .to_owned(),
            )
        })
        .filter(|id| valid_id(id))
        .collect();
    ids.sort();
    ids.truncate(MAX_DESKS);
    ids.iter().filter_map(|id| read(dir, id)).collect()
}

pub fn read(dir: &Path, id: &str) -> Option<Desk> {
    if !valid_id(id) {
        return None;
    }
    let saved = desk::read(&file(dir, id)).ok()??;
    Some(Desk {
        id: id.to_owned(),
        name: saved.name.clone().unwrap_or_else(|| id.to_owned()),
        saved,
    })
}

/// Escribe un escritorio: solo lo que es suyo, sin los ajustes de Harusaka.
pub fn write(
    dir: &Path,
    id: &str,
    name: &str,
    copies: &[Placement],
    scale: f32,
    color: u32,
    same_face: bool,
) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let prefs = desk::Prefs {
        same_opacity: same_face,
        color,
        ..Default::default()
    };
    let mut doc = desk::doc(copies, &Default::default(), scale, prefs);
    doc["nombre"] = json!(name);
    // Siempre, también el de por defecto: es parte de cómo se ve.
    doc["color"] = json!(desk::color_text(color));
    desk::write_doc(&file(dir, id), &doc)
}

/// Cambia el nombre, sin tocar lo demás.
pub fn rename(dir: &Path, id: &str, name: &str) -> Option<()> {
    read(dir, id)?;
    let path = file(dir, id);
    let mut doc: Value = serde_json::from_str(&std::fs::read_to_string(&path).ok()?).ok()?;
    doc["nombre"] = json!(name);
    desk::write_doc(&path, &doc).ok()
}

/// Borra un escritorio guardado y su fondo de pantalla. Los widgets se quedan.
pub fn remove(dir: &Path, id: &str) {
    if !valid_id(id) {
        return;
    }
    for ext in ["json", "fondo.json", "jpg"] {
        let _ = std::fs::remove_file(dir.join(format!("{id}.{ext}")));
    }
}

/// Carpetas de widgets que no están en el escritorio puesto a propósito: los
/// apartados de él y los que usa otro guardado. Sin esto, un widget sin
/// ninguna copia se toma por recién instalado, y saldría.
pub fn away(saved: &Saved, others: &[Desk]) -> Vec<String> {
    let used = others
        .iter()
        .filter(|d| Some(&d.id) != saved.active.as_ref())
        .flat_map(|d| d.saved.copies.iter().map(|c| &c.widget));
    let mut out: Vec<String> = Vec::new();
    for w in saved.parked.iter().chain(used) {
        if !out.contains(w) && !saved.copies.iter().any(|c| c.widget == *w) {
            out.push(w.clone());
        }
    }
    out
}

/// Los números de las notas de los demás escritorios: no son de nadie más.
pub fn notes(active: Option<&str>, others: &[Desk]) -> Vec<u32> {
    others
        .iter()
        .filter(|d| Some(d.id.as_str()) != active)
        .flat_map(|d| d.saved.copies.iter().filter_map(|c| c.note))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn copy(widget: &str, note: Option<u32>) -> Placement {
        Placement {
            widget: widget.into(),
            pos: Some((10, 20)),
            settings: Default::default(),
            face: Default::default(),
            note,
        }
    }

    #[test]
    fn names_and_ids_are_safe() {
        for bad in ["", "..", "a/b", "A b", "zz", &"a".repeat(33)] {
            assert!(!valid_id(bad), "{bad}");
        }
        assert!(valid_id("19a2f"));
        assert_eq!(
            clean_name("  Noche\nrosa \u{202e}").as_deref(),
            Some("Nocherosa")
        );
        assert_eq!(clean_name(" \t "), None);
        assert_eq!(
            clean_name(&"ñ".repeat(90)).unwrap().chars().count(),
            MAX_NAME
        );
    }

    #[test]
    fn saves_lists_renames_and_removes() {
        let dir = std::env::temp_dir().join(format!("harusaka-desks-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(list(&dir).is_empty());
        write(
            &dir,
            "a1",
            "Uno",
            &[copy("clock", None)],
            1.5,
            0x4DB2EC,
            true,
        )
        .unwrap();
        write(
            &dir,
            "a2",
            "Dos",
            &[copy("notes", Some(3))],
            1.0,
            0xE0709A,
            false,
        )
        .unwrap();
        std::fs::write(dir.join("a1.fondo.json"), "{}").unwrap();
        std::fs::write(dir.join("a3.json"), "roto").unwrap();
        let all = list(&dir);
        assert_eq!(
            all.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(),
            ["Uno", "Dos"]
        );
        assert_eq!(all[0].saved.scale, Some(1.5));
        assert_eq!(all[0].saved.color, Some(0x4DB2EC));
        assert!(all[0].saved.same_opacity);
        assert_eq!(all[1].saved.color, Some(0xE0709A));
        rename(&dir, "a1", "Otro").unwrap();
        assert_eq!(read(&dir, "a1").unwrap().name, "Otro");
        assert_eq!(read(&dir, "a1").unwrap().saved.copies, all[0].saved.copies);
        assert!(rename(&dir, "../a1", "x").is_none());
        // Las notas del que está puesto no están ocupadas por otro.
        assert_eq!(notes(None, &all), [3]);
        assert!(notes(Some("a2"), &all).is_empty());
        remove(&dir, "a1");
        assert!(!dir.join("a1.fondo.json").exists());
        assert_eq!(list(&dir).len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn widgets_of_other_desks_stay_away() {
        let other = |id: &str, w: &str| Desk {
            id: id.into(),
            name: id.into(),
            saved: Saved {
                copies: vec![copy(w, None)],
                ..Default::default()
            },
        };
        let saved = Saved {
            copies: vec![copy("clock", None)],
            active: Some("a1".into()),
            parked: vec!["music".into(), "clock".into()],
            ..Default::default()
        };
        // Lo que hubiera en el archivo del que está puesto ya no vale.
        let others = [
            other("a1", "viejo"),
            other("a2", "notes"),
            other("a3", "clock"),
        ];
        assert_eq!(away(&saved, &others), ["music", "notes"]);
    }
}
