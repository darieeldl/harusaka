//! El sello «Oficial» de los widgets instalados.
//!
//! El `id` lo escribe el autor, así que un paquete cualquiera podría decir
//! que es `dev.harusaka.clock`. Por eso no basta: Studio lleva dentro los
//! widgets oficiales (`examples/`, los mismos que publica el catálogo) y un
//! widget instalado solo es oficial si su `widget.json` y sus imágenes son
//! idénticos. Sin internet. Una versión anterior (o una más nueva que este
//! Studio) sale sin sello, nunca al revés.
//!
//! En los del catálogo no hace falta: el catálogo no admite un `id` de
//! `dev.harusaka.` de otro autor.

use std::path::Path;

struct Official {
    /// Su carpeta en `examples/`.
    name: &'static str,
    json: &'static str,
    /// Nombre en `assets/` y contenido.
    assets: &'static [(&'static str, &'static [u8])],
}

macro_rules! official {
    ($dir:literal $(, $asset:literal)*) => {
        Official {
            name: $dir,
            json: include_str!(concat!("../../examples/", $dir, "/widget.json")),
            assets: &[$((
                $asset,
                include_bytes!(concat!("../../examples/", $dir, "/assets/", $asset)),
            )),*],
        }
    };
}

const OFFICIAL: &[Official] = &[
    official!("calendar"),
    official!("clock"),
    official!(
        "music",
        "anterior.png",
        "estado-0.png",
        "estado-1.png",
        "siguiente.png"
    ),
    official!("notes"),
    official!("search"),
    official!("system"),
    official!("weather"),
    official!("world-clock"),
];

/// Los `widget.json` admiten 256 KB (ver el formato): más no puede ser uno
/// de los de arriba.
const MAX_JSON: u64 = 256 * 1024;

/// Los archivos de un oficial, para empezar un widget a partir de él:
/// `widget.json`, el primero, y sus imágenes.
pub fn files(name: &str) -> Option<Vec<(String, &'static [u8])>> {
    let o = OFFICIAL.iter().find(|o| o.name == name)?;
    let assets = o.assets.iter().map(|(n, b)| (format!("assets/{n}"), *b));
    Some(
        std::iter::once(("widget.json".to_owned(), o.json.as_bytes()))
            .chain(assets)
            .collect(),
    )
}

/// El widget instalado en `dir` es uno de los oficiales, sin cambios.
pub fn is_official(dir: &Path) -> bool {
    let file = dir.join("widget.json");
    if std::fs::metadata(&file).map_or(true, |m| m.len() > MAX_JSON) {
        return false;
    }
    let Ok(json) = std::fs::read_to_string(&file) else {
        return false;
    };
    OFFICIAL
        .iter()
        .find(|o| same_text(o.json, &json))
        .is_some_and(|o| same_assets(o, &dir.join("assets")))
}

/// El mismo texto, sin contar cómo acaban las líneas (Git las cambia).
fn same_text(a: &str, b: &str) -> bool {
    a.lines().eq(b.lines())
}

/// En `assets/`, las imágenes del oficial y ninguna más.
fn same_assets(o: &Official, dir: &Path) -> bool {
    let count = std::fs::read_dir(dir).map_or(0, |l| l.count());
    count == o.assets.len()
        && o.assets.iter().all(|(name, bytes)| {
            let f = dir.join(name);
            std::fs::metadata(&f).is_ok_and(|m| m.len() == bytes.len() as u64)
                && std::fs::read(&f).is_ok_and(|b| b == *bytes)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_identical_widgets() {
        let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples");
        let mut seen = 0;
        for d in std::fs::read_dir(&examples).unwrap().map(|d| d.unwrap()) {
            if d.path().join("widget.json").is_file() {
                assert!(is_official(&d.path()), "{:?}: falta en OFFICIAL", d.path());
                seen += 1;
            }
        }
        assert_eq!(seen, OFFICIAL.len());

        let dir = std::env::temp_dir().join(format!("harusaka-oficial-{}", std::process::id()));
        let assets = dir.join("assets");
        std::fs::create_dir_all(&assets).unwrap();
        let music = OFFICIAL.iter().find(|o| !o.assets.is_empty()).unwrap();
        let write = |json: &str| std::fs::write(dir.join("widget.json"), json).unwrap();
        write(music.json);
        assert!(!is_official(&dir), "sin sus imágenes");
        for (name, bytes) in music.assets {
            std::fs::write(assets.join(name), bytes).unwrap();
        }
        assert!(is_official(&dir));
        write(&music.json.replace("\r\n", "\n").replace('\n', "\r\n"));
        assert!(is_official(&dir), "otros finales de línea");
        // El mismo id con otro contenido, o una imagen cambiada o de más.
        write(&music.json.replace("media.next", "media.previous"));
        assert!(!is_official(&dir));
        write(music.json);
        std::fs::write(assets.join("otra.png"), b"x").unwrap();
        assert!(!is_official(&dir));
        std::fs::remove_file(assets.join("otra.png")).unwrap();
        std::fs::write(assets.join(music.assets[0].0), b"x").unwrap();
        assert!(!is_official(&dir));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
