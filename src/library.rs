//! Carpeta de widgets: dónde está, qué contiene y dónde se coloca cada uno.
//!
//! Cada subcarpeta de `%APPDATA%\Harusaka\widgets` con un `widget.json` es un
//! widget. Se leen por orden alfabético y cada uno por separado: uno roto se
//! informa y no impide cargar los demás.

use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{POINT, RECT, SIZE};

use crate::widget::{self, Widget};

/// Widgets que se cargan como máximo, para proteger el presupuesto de memoria.
pub const MAX_WIDGETS: usize = 32;
const CLOCK_JSON: &str = include_str!("../examples/clock/widget.json");
const SEARCH_JSON: &str = include_str!("../examples/search/widget.json");
// Las vistas previas, para Studio (~8 KB).
const CLOCK_PNG: &[u8] = include_bytes!("../examples/clock/preview.png");
const SEARCH_PNG: &[u8] = include_bytes!("../examples/search/preview.png");

/// Resultado de leer una subcarpeta: la ruta de su `widget.json` y el widget
/// o el motivo por el que no se pudo cargar.
pub type Entry = (PathBuf, Result<Widget, String>);

/// `%APPDATA%\Harusaka\widgets`.
pub fn default_dir() -> Result<PathBuf, String> {
    std::env::var_os("APPDATA")
        .map(|a| PathBuf::from(a).join("Harusaka").join("widgets"))
        .ok_or_else(|| {
            crate::lang::t(
                "The APPDATA variable wasn’t found",
                "No se encontró la variable APPDATA",
            )
            .into()
        })
}

/// Si la carpeta no existe, la crea con el reloj y el buscador de ejemplo. Si
/// existe (aunque esté vacía) no la toca: el usuario puede haberlos quitado a
/// propósito.
pub fn ensure_default(dir: &Path) -> Result<(), String> {
    if dir.exists() {
        return Ok(());
    }
    [
        ("clock", CLOCK_JSON, CLOCK_PNG),
        ("search", SEARCH_JSON, SEARCH_PNG),
    ]
    .iter()
    .try_for_each(|(name, json, png)| {
        let sub = dir.join(name);
        std::fs::create_dir_all(&sub)
            .and_then(|_| std::fs::write(sub.join("widget.json"), json))
            .and_then(|_| std::fs::write(sub.join("preview.png"), png))
    })
    .map_err(|e| {
        crate::tr!(
            "{} couldn’t be created:\n{e}",
            "No se pudo crear {}:\n{e}",
            dir.display()
        )
    })
}

/// Lee los widgets de `dir`: cada subcarpeta es uno. Si `dir` contiene un
/// `widget.json` directamente, es un único widget (útil para desarrollo).
/// Los archivos sueltos se ignoran. Solo falla si no se puede leer `dir`.
pub fn scan(dir: &Path) -> Result<Vec<Entry>, String> {
    let dir = std::path::absolute(dir).unwrap_or_else(|_| dir.to_path_buf());
    let single = dir.join("widget.json");
    if single.is_file() {
        let w = read_widget(&single);
        return Ok(vec![(single, w)]);
    }
    let list = std::fs::read_dir(&dir).map_err(|e| format!("{}:\n{e}", dir.display()))?;
    let mut subdirs: Vec<PathBuf> = list
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.path())
        .collect();
    subdirs.sort();
    Ok(subdirs
        .into_iter()
        .enumerate()
        .map(|(i, sub)| {
            let json = sub.join("widget.json");
            let w = if i >= MAX_WIDGETS {
                Err(crate::tr!(
                    "{}:\nthe maximum of {MAX_WIDGETS} widgets was exceeded",
                    "{}:\nse superó el máximo de {MAX_WIDGETS} widgets",
                    sub.display()
                ))
            } else {
                read_widget(&json)
            };
            (json, w)
        })
        .collect())
}

/// Huella de los `widget.json` de `dir` (los mismos que lee `scan`): ruta,
/// fecha de modificación y tamaño. Si cambia, hay que recargar. Solo mira
/// los metadatos: no abre ningún archivo.
pub type Stamps = Vec<(PathBuf, Option<std::time::SystemTime>, u64)>;

pub fn stamps(dir: &Path) -> Stamps {
    let stamp = |json: PathBuf| {
        let meta = std::fs::metadata(&json).ok()?;
        Some((json, meta.modified().ok(), meta.len()))
    };
    let single = dir.join("widget.json");
    if single.is_file() {
        return stamp(single).into_iter().collect();
    }
    let mut out: Stamps = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| stamp(e.path().join("widget.json")))
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// Aviso de Windows cuando algo cambia en la carpeta de widgets (o dentro de
/// sus subcarpetas): para recargar al guardar un `widget.json`, sin sondear.
/// El proceso sigue dormido mientras nadie toque la carpeta.
pub struct FolderWatch(windows::Win32::Foundation::HANDLE);

impl FolderWatch {
    /// `None` si Windows no puede vigilar la carpeta: entonces solo se
    /// recarga a mano («Recargar widgets»), como antes.
    pub fn new(dir: &Path) -> Option<Self> {
        use windows::Win32::Storage::FileSystem::{
            FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME,
            FILE_NOTIFY_CHANGE_LAST_WRITE, FindFirstChangeNotificationW,
        };
        let path = windows::core::HSTRING::from(dir.as_os_str());
        let h = unsafe {
            FindFirstChangeNotificationW(
                &path,
                true,
                FILE_NOTIFY_CHANGE_FILE_NAME
                    | FILE_NOTIFY_CHANGE_DIR_NAME
                    | FILE_NOTIFY_CHANGE_LAST_WRITE,
            )
        }
        .ok()?;
        Some(Self(h))
    }

    /// Se activa con el próximo cambio.
    pub fn event(&self) -> windows::Win32::Foundation::HANDLE {
        self.0
    }

    /// Pide el aviso siguiente (tras atender uno).
    pub fn arm(&self) {
        unsafe {
            let _ = windows::Win32::Storage::FileSystem::FindNextChangeNotification(self.0);
        }
    }
}

impl Drop for FolderWatch {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::Storage::FileSystem::FindCloseChangeNotification(self.0);
        }
    }
}

pub fn read_widget(path: &Path) -> Result<Widget, String> {
    let ctx = |e: String| format!("{}:\n{e}", path.display());
    let meta = std::fs::metadata(path).map_err(|e| ctx(e.to_string()))?;
    if meta.len() > widget::MAX_JSON_BYTES {
        return Err(ctx(crate::tr!(
            "widget.json is over the {} KB limit",
            "widget.json supera el límite de {} KB",
            widget::MAX_JSON_BYTES / 1024
        )));
    }
    let src = std::fs::read_to_string(path).map_err(|e| ctx(e.to_string()))?;
    // La línea y la columna, junto al archivo: quien lo edita va directo.
    let w = widget::load(&src).map_err(|e| {
        let text = src.strip_prefix('\u{feff}').unwrap_or(&src);
        match crate::jsonpos::locate(text, &e) {
            Some((line, col)) => crate::tr!(
                "{}, line {line}, column {col}:\n{e}",
                "{}, línea {line}, columna {col}:\n{e}",
                path.display()
            ),
            None => ctx(e),
        }
    })?;
    if let Some(dir) = path.parent() {
        widget::check_assets(&dir.join("assets")).map_err(ctx)?;
        w.check_images(dir).map_err(ctx)?;
    }
    Ok(w)
}

/// Coloca ventanas de los tamaños dados, de arriba abajo, pegadas al borde
/// derecho del área de trabajo (a `margin` del borde) y separadas `gap`. Si
/// una no cabe por abajo, empieza otra columna a la izquierda. Esquiva las
/// ventanas ya colocadas (`taken`): si el hueco choca con una, baja por
/// debajo de ella.
pub fn stack(sizes: &[SIZE], work: RECT, margin: i32, gap: i32, taken: &[RECT]) -> Vec<POINT> {
    let top = work.top + margin;
    let (mut right, mut y, mut col_w) = (work.right - margin, top, 0);
    let mut taken = taken.to_vec();
    let hits = |a: &RECT, b: &RECT| {
        a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
    };
    sizes
        .iter()
        .map(|s| {
            loop {
                if y > top && y + s.cy > work.bottom - margin {
                    right -= col_w.max(s.cx) + gap;
                    y = top;
                    col_w = 0;
                }
                let r = RECT {
                    left: right - s.cx,
                    top: y,
                    right,
                    bottom: y + s.cy,
                };
                // Sin sitio libre en toda la pantalla: como antes, arriba a
                // la derecha, aunque pise a otra.
                if r.left < work.left {
                    return POINT {
                        x: work.right - margin - s.cx,
                        y: top,
                    };
                }
                if let Some(o) = taken.iter().find(|o| hits(o, &r)) {
                    y = (o.bottom + gap).max(y + 1);
                    continue;
                }
                y += s.cy + gap;
                col_w = col_w.max(s.cx);
                taken.push(r);
                return POINT {
                    x: r.left,
                    y: r.top,
                };
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Carpeta temporal propia de cada prueba, borrada al terminar.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let p = std::env::temp_dir().join(format!("harusaka-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }
        fn put(&self, sub: &str, json: &str) {
            std::fs::create_dir_all(self.0.join(sub)).unwrap();
            std::fs::write(self.0.join(sub).join("widget.json"), json).unwrap();
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const SYSTEM: &str = include_str!("../examples/system/widget.json");

    /// Un widget roto no impide cargar los demás, y su error dice cuál es.
    #[test]
    fn broken_widgets_do_not_block_others() {
        let dir = TempDir::new("scan");
        dir.put("a-clock", CLOCK_JSON);
        dir.put("b-broken", "{ \"format\": 0,");
        dir.put("c-system", SYSTEM);
        dir.put("d-unknown", &SYSTEM.replace("\"sparkline\"", "\"gauge\""));
        std::fs::create_dir_all(dir.0.join("e-empty")).unwrap();
        std::fs::write(dir.0.join("notes.txt"), "no es un widget").unwrap();

        let entries = scan(&dir.0).unwrap();
        let names: Vec<_> = entries
            .iter()
            .map(|(p, w)| {
                let sub = p.parent().unwrap().file_name().unwrap().to_str().unwrap();
                (sub.to_owned(), w.as_ref().map(|w| w.name.clone()))
            })
            .collect();
        assert_eq!(names.len(), 5, "{names:?}");
        assert_eq!(names[0].1.as_deref(), Ok("Reloj"));
        assert_eq!(names[2].1.as_deref(), Ok("Sistema"));
        for (i, why) in [(1, "JSON"), (3, "gauge"), (4, "widget.json")] {
            let err = names[i].1.as_ref().unwrap_err();
            assert!(err.contains(&names[i].0), "{err}");
            assert!(err.contains(why), "{err}");
        }
    }

    #[test]
    fn too_many_widgets() {
        let dir = TempDir::new("many");
        for i in 0..MAX_WIDGETS + 2 {
            dir.put(&format!("w{i:02}"), CLOCK_JSON);
        }
        let entries = scan(&dir.0).unwrap();
        assert_eq!(entries.len(), MAX_WIDGETS + 2);
        assert!(entries[..MAX_WIDGETS].iter().all(|(_, w)| w.is_ok()));
        assert!(entries[MAX_WIDGETS..].iter().all(|(_, w)| {
            w.as_ref()
                .is_err_and(|e| e.contains(&MAX_WIDGETS.to_string()))
        }));
    }

    #[test]
    fn single_widget_folder() {
        let dir = TempDir::new("single");
        dir.put(".", CLOCK_JSON);
        let entries = scan(&dir.0).unwrap();
        assert_eq!(entries.len(), 1);
        assert!(entries[0].0.is_absolute());
        assert_eq!(entries[0].1.as_ref().unwrap().name, "Reloj");
    }

    #[test]
    fn creates_default_folder_once() {
        let dir = TempDir::new("default");
        let widgets = dir.0.join("widgets");
        ensure_default(&widgets).unwrap();
        let entries = scan(&widgets).unwrap();
        let names: Vec<&str> = entries
            .iter()
            .map(|e| e.1.as_ref().unwrap().name.as_str())
            .collect();
        assert_eq!(names, ["Reloj", "Buscador"]);
        // Si el usuario los borra, no vuelven a aparecer.
        std::fs::remove_dir_all(widgets.join("clock")).unwrap();
        std::fs::remove_dir_all(widgets.join("search")).unwrap();
        ensure_default(&widgets).unwrap();
        assert!(scan(&widgets).unwrap().is_empty());
        assert!(scan(&dir.0.join("nope")).is_err());
    }

    /// La huella cambia con los `widget.json` y no con lo demás.
    #[test]
    fn stamps_follow_widget_json_only() {
        let dir = TempDir::new("stamps");
        dir.put("a", CLOCK_JSON);
        let before = stamps(&dir.0);
        assert_eq!(before.len(), 1);
        // Lo que escribe Harusaka al mover un widget, y carpetas sin widget.
        std::fs::write(dir.0.join("escritorio.json"), "{}").unwrap();
        std::fs::create_dir_all(dir.0.join("vacia")).unwrap();
        std::fs::write(dir.0.join("a").join("preview.png"), b"x").unwrap();
        assert_eq!(stamps(&dir.0), before);
        // Guardar con otro tamaño, añadir y quitar sí cambian la huella.
        dir.put("a", &CLOCK_JSON.replace("\"Reloj\"", "\"Reloj grande\""));
        let edited = stamps(&dir.0);
        assert_ne!(edited, before);
        dir.put("b", CLOCK_JSON);
        assert_eq!(stamps(&dir.0).len(), 2);
        std::fs::remove_file(dir.0.join("b").join("widget.json")).unwrap();
        assert_eq!(stamps(&dir.0), edited);
        // La carpeta de un solo widget (desarrollo).
        assert_eq!(stamps(&dir.0.join("a")), edited);
    }

    /// Windows avisa al guardar dentro de una subcarpeta, y no antes.
    #[test]
    fn folder_watch_wakes_on_save() {
        use windows::Win32::Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT};
        use windows::Win32::System::Threading::WaitForSingleObject;
        let dir = TempDir::new("watch");
        dir.put("a", CLOCK_JSON);
        let watch = FolderWatch::new(&dir.0).expect("vigilar la carpeta");
        assert_eq!(
            unsafe { WaitForSingleObject(watch.event(), 0) },
            WAIT_TIMEOUT
        );
        dir.put("a", &CLOCK_JSON.replace("\"Reloj\"", "\"Reloj grande\""));
        assert_eq!(
            unsafe { WaitForSingleObject(watch.event(), 2000) },
            WAIT_OBJECT_0
        );
        // Un guardado llega como varios avisos (por eso `run` espera un poco):
        // atendidos todos, queda dormido hasta el próximo cambio.
        let mut quiet = false;
        for _ in 0..20 {
            watch.arm();
            if unsafe { WaitForSingleObject(watch.event(), 200) } == WAIT_TIMEOUT {
                quiet = true;
                break;
            }
        }
        assert!(quiet);
        std::fs::write(dir.0.join("a").join("widget.json"), CLOCK_JSON).unwrap();
        assert_eq!(
            unsafe { WaitForSingleObject(watch.event(), 2000) },
            WAIT_OBJECT_0
        );
    }

    /// Los errores que «Recargar» muestra llevan la ruta y el motivo.
    #[test]
    fn read_errors_explain_why() {
        let dir = TempDir::new("bad");
        let json = dir.0.join("widget.json");

        let missing = read_widget(&json).unwrap_err();
        assert!(
            missing.starts_with(&json.display().to_string()),
            "{missing}"
        );

        std::fs::write(&json, "{ \"format\": 0,").unwrap();
        let syntax = read_widget(&json).unwrap_err();
        assert!(syntax.contains(&json.display().to_string()), "{syntax}");
        assert!(syntax.lines().count() >= 2, "{syntax}");
        assert!(syntax.contains(", línea 1, columna 14:\n"), "{syntax}");

        // Un error de contenido también dice dónde está.
        let huge = CLOCK_JSON.replacen("\"caption\"", "\"huge\"", 1);
        let line = huge.lines().position(|l| l.contains("huge")).unwrap() + 1;
        std::fs::write(&json, &huge).unwrap();
        let content = read_widget(&json).unwrap_err();
        assert!(
            content.contains(&format!(", línea {line}, columna ")),
            "{content}"
        );
        assert!(content.contains("estilo \"huge\""), "{content}");

        let big = " ".repeat(widget::MAX_JSON_BYTES as usize + 1);
        std::fs::write(&json, big).unwrap();
        assert!(read_widget(&json).unwrap_err().contains("límite"));

        // Corregido el archivo, vuelve a cargar.
        std::fs::write(&json, CLOCK_JSON).unwrap();
        assert!(read_widget(&json).is_ok());
    }

    #[test]
    fn stacking() {
        let work = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        let s = |cx, cy| SIZE { cx, cy };
        let p = stack(&[s(260, 120), s(260, 200), s(200, 120)], work, 24, 16, &[]);
        let xy: Vec<_> = p.iter().map(|p| (p.x, p.y)).collect();
        assert_eq!(xy, [(1636, 24), (1636, 160), (1696, 376)]);

        // Diez relojes no caben en una columna: la segunda empieza arriba, a
        // la izquierda de la primera.
        let p = stack(&[s(260, 120); 10], work, 24, 16, &[]);
        assert_eq!((p[6].x, p[6].y), (1636, 840));
        assert_eq!((p[7].x, p[7].y), (1636 - 260 - 16, 24));
        assert_eq!((p[9].x, p[9].y), (1360, 296));

        // Un widget más alto que la pantalla no deja una columna vacía.
        let p = stack(&[s(260, 2000), s(260, 120)], work, 24, 16, &[]);
        assert_eq!((p[0].x, p[0].y), (1636, 24));
        assert_eq!((p[1].x, p[1].y), (1360, 24));

        // Un widget ya colocado arriba a la derecha: el apilado empieza
        // debajo de él, sin pisarlo.
        let placed = RECT {
            left: 1500,
            top: 10,
            right: 1800,
            bottom: 300,
        };
        let p = stack(&[s(260, 120), s(260, 120)], work, 24, 16, &[placed]);
        assert_eq!((p[0].x, p[0].y), (1636, 316));
        assert_eq!((p[1].x, p[1].y), (1636, 452));

        // La columna entera ocupada: pasa a la siguiente.
        let wall = RECT {
            left: 1630,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        let p = stack(&[s(260, 120)], work, 24, 16, &[wall]);
        assert_eq!((p[0].x, p[0].y), (1360, 24));

        // Sin sitio en toda la pantalla: arriba a la derecha, como antes.
        let p = stack(&[s(260, 120)], work, 24, 16, &[work]);
        assert_eq!((p[0].x, p[0].y), (1636, 24));
    }
}
