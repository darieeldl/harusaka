//! Compartir un escritorio entero en un archivo `.hdesk`, y usar el de otro.
//!
//! Un `.hdesk` es un zip con:
//! - `desk.json`: el nombre, el autor, el tamaño de su pantalla y las copias,
//!   como en `escritorio.json` (ver `desk`), con `widget` por su `id` y las
//!   posiciones a escala 1 desde la esquina de la zona de trabajo.
//! - `widgets/<n>.hwidget`: los widgets, cada uno en su paquete de siempre. Al
//!   abrirlo pasan las mismas comprobaciones que al instalarlos sueltos.
//! - `wallpaper.jpg` (opcional): el fondo de pantalla.
//!
//! No lleva notas, lugares ni zonas horarias: de los ajustes, solo los que son
//! una opción de una lista del widget. El fondo se vuelve a codificar al
//! compartirlo (sin los datos que guarda una cámara) y al recibirlo (Windows
//! nunca abre el archivo de otra persona).
//!
//! Lo hacen procesos hijo de corta vida que lanza Studio, como en `maker`; el
//! residente solo lanza [`WALLPAPER_FLAG`]. Usar un escritorio no lo pone: deja
//! uno guardado más (ver `desks`), y Studio pide al residente que cambie a él.

use std::collections::HashSet;
use std::fs::File;
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};
use windows::Win32::Foundation::{COLORREF, GENERIC_READ, GENERIC_WRITE};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::*;
use windows::core::{HSTRING, PCWSTR, w};

use crate::desk::{self, Face, Fade, Placement};
use crate::desks;
use crate::library::{self, MAX_WIDGETS};
use crate::widget::Widget;
use crate::{backdrop, maker, package, settings};

/// Hacer un `.hdesk` del escritorio puesto.
pub const PACK_FLAG: &str = "--desk-pack";
/// Abrir uno en una carpeta de Studio, comprobarlo y contar lo que lleva.
pub const OPEN_FLAG: &str = "--desk-open";
/// Guardar el que se abrió, con sus widgets, entre los del usuario.
pub const TAKE_FLAG: &str = "--desk-take";
/// Apuntar el fondo de pantalla de un escritorio y poner el de otro.
pub const WALLPAPER_FLAG: &str = "--desk-wallpaper";
/// El fondo de pantalla en pequeño, para las miniaturas de Studio.
pub const THUMB_FLAG: &str = "--desk-thumb";
pub const FLAGS: [&str; 5] = [PACK_FLAG, OPEN_FLAG, TAKE_FLAG, WALLPAPER_FLAG, THUMB_FLAG];

const EXT: &str = "hdesk";
const FORMAT: u64 = 1;
/// El archivo, como máximo, y lo que puede ocupar cada parte.
const MAX_BYTES: u64 = 64 * 1024 * 1024;
const MAX_JSON: u64 = 64 * 1024;
const MAX_WALLPAPER: u64 = 16 * 1024 * 1024;
/// Lado mayor del fondo que se comparte, y de una miniatura.
const WALLPAPER_SIDE: u32 = 3840;
const THUMB_SIDE: u32 = 960;
/// Lado mayor de una imagen que se acepta abrir.
const MAX_SIDE: u32 = 16384;

pub fn is_desk(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(EXT))
}

/// Abrir un `.hdesk` con Harusaka (doble clic): lo enseña Studio.
pub fn open_ui(file: &Path) {
    use windows::Win32::UI::WindowsAndMessaging::MB_ICONERROR;
    let file = std::path::absolute(file).unwrap_or_else(|_| file.to_path_buf());
    // Studio necesita a Harusaka en marcha.
    package::notify_resident();
    if let Err(e) = crate::studio::open_desk(&file) {
        package::message(&e, MB_ICONERROR);
    }
}

/// Lanza el hijo que apunta el fondo de pantalla del escritorio `old` y pone
/// el de `new`. Cargar aquí el Shell dejaría sus bibliotecas en el residente.
pub fn spawn_wallpaper(old: &str, new: Option<&str>) {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe)
            .args([WALLPAPER_FLAG, old])
            .args(new)
            .spawn();
    }
}

/// Los procesos hijo: `<flag> <carpeta> <opciones> [archivo]`. El resultado va
/// a la salida estándar, en JSON; [`THUMB_FLAG`] pone detrás la imagen.
pub fn run_here(flag: &str, dir: Option<PathBuf>, opts: Option<String>, file: Option<PathBuf>) {
    let dir = dir.unwrap_or_default();
    if flag == WALLPAPER_FLAG {
        let _com = backdrop::ComScope::new();
        change_wallpaper(&dir.to_string_lossy(), opts.as_deref());
        return;
    }
    let o: Value = opts
        .and_then(|o| serde_json::from_str(&o).ok())
        .unwrap_or(Value::Null);
    let mut image = Vec::new();
    let res = match flag {
        PACK_FLAG => pack_here(&o, file),
        OPEN_FLAG => open_here(&dir, &o, file),
        TAKE_FLAG => take_here(&dir, &o),
        _ => thumb(&o).map(|(v, jpg)| {
            image = jpg;
            v
        }),
    };
    let out = res.unwrap_or_else(|e| json!({ "ok": false, "error": e }));
    let mut stdout = std::io::stdout();
    let _ = writeln!(stdout, "{out}");
    let _ = stdout.write_all(&image);
    let _ = stdout.flush();
}

// --- La pantalla y las posiciones -----------------------------------------------------

/// La zona de trabajo del monitor principal, en píxeles, y su escala. La sabe
/// el residente y la pasa Studio.
#[derive(Clone, Copy)]
struct Area {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    scale: f32,
}

impl Area {
    fn parse(o: &Value) -> Option<Self> {
        let n = |v: &Value| v.as_f64().map(|n| n as f32);
        let work = &o["work"];
        Some(Self {
            x: n(&work["x"])?,
            y: n(&work["y"])?,
            w: n(&work["w"]).filter(|w| (200.0..=65536.0).contains(w))?,
            h: n(&work["h"]).filter(|h| (200.0..=65536.0).contains(h))?,
            scale: n(&o["scale"]).filter(|s| (0.5..=5.0).contains(s))?,
        })
    }

    fn size(&self) -> (f32, f32) {
        (self.w / self.scale, self.h / self.scale)
    }
}

/// Una coordenada de una pantalla de lado `from` en otra de lado `to`: lo que
/// está hacia un borde guarda su distancia a él, y lo del medio, su sitio
/// proporcional.
fn fit_axis(pos: f32, size: f32, from: f32, to: f32) -> f32 {
    let center = pos + size / 2.0;
    let new = if center < from / 3.0 {
        pos
    } else if center > from * 2.0 / 3.0 {
        to - (from - pos)
    } else {
        to * center / from - size / 2.0
    };
    new.min(to - size).max(0.0)
}

/// Dónde estaba un widget, si se sabe, y su ancho y su alto.
type Item = (Option<(f32, f32)>, f32, f32);

/// Coloca en una pantalla `to` lo que estaba en una `from`. Lo que quedaría
/// encima de otro (en una más pequeña), o no tenía sitio, va al primer hueco
/// libre desde la derecha.
fn arrange(items: &[Item], from: (f32, f32), to: (f32, f32)) -> Vec<(f32, f32)> {
    type Box4 = (f32, f32, f32, f32);
    let hit = |a: &Box4, b: &Box4| {
        a.0 + 0.5 < b.0 + b.2
            && b.0 + 0.5 < a.0 + a.2
            && a.1 + 0.5 < b.1 + b.3
            && b.1 + 0.5 < a.1 + a.3
    };
    let boxed = |k: usize| items[k].0.map(|(x, y)| (x, y, items[k].1, items[k].2));
    let mut out: Vec<Option<(f32, f32)>> = vec![None; items.len()];
    let mut taken: Vec<(usize, Box4)> = Vec::new();
    for (k, &(pos, w, h)) in items.iter().enumerate() {
        let Some((x, y)) = pos else { continue };
        let b = (
            fit_axis(x, w, from.0, to.0),
            fit_axis(y, h, from.1, to.1),
            w,
            h,
        );
        // Si ya estaban uno encima de otro, es como los puso su autor.
        let clash = taken
            .iter()
            .any(|(j, t)| hit(&b, t) && !boxed(*j).zip(boxed(k)).is_some_and(|(a, c)| hit(&a, &c)));
        if !clash {
            out[k] = Some((b.0, b.1));
            taken.push((k, b));
        }
    }
    const GAP: f32 = 16.0;
    for k in 0..items.len() {
        if out[k].is_some() {
            continue;
        }
        let (_, w, h) = items[k];
        let mut found = None;
        let mut x = to.0 - w - GAP;
        'search: while x >= 0.0 {
            let mut y = GAP;
            while y + h <= to.1 {
                let near = (x - GAP / 2.0, y - GAP / 2.0, w + GAP, h + GAP);
                if !taken.iter().any(|(_, t)| hit(&near, t)) {
                    found = Some((x, y));
                    break 'search;
                }
                y += GAP;
            }
            x -= GAP;
        }
        let (x, y) = found.unwrap_or(((to.0 - w).max(0.0), 0.0));
        out[k] = Some((x, y));
        taken.push((k, (x, y, w, h)));
    }
    out.into_iter().map(Option::unwrap_or_default).collect()
}

// --- Los colores ------------------------------------------------------------------------

/// 0xRRGGBB en tono (0–6), saturación y luz (0–1).
fn hsl(rgb: u32) -> (f32, f32, f32) {
    let [r, g, b] = [16, 8, 0].map(|k| (rgb >> k & 255) as f32 / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let (l, d) = ((max + min) / 2.0, max - min);
    if d < 1e-4 {
        return (0.0, 0.0, l);
    }
    let h = if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h, d / (1.0 - (2.0 * l - 1.0).abs()), l)
}

fn from_hsl(h: f32, s: f32, l: f32) -> u32 {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - (h.rem_euclid(2.0) - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    [r, g, b].iter().fold(0, |acc, v| {
        acc << 8 | ((v + m) * 255.0).round().clamp(0.0, 255.0) as u32
    })
}

/// El tono que más se ve en una imagen BGRA, si tiene alguno.
fn main_hue(px: &[u8]) -> Option<f32> {
    const BINS: usize = 24;
    let mut bins = [0f32; BINS];
    let mut n = 0f32;
    for p in px.as_chunks::<4>().0 {
        let rgb = u32::from(p[2]) << 16 | u32::from(p[1]) << 8 | u32::from(p[0]);
        let (h, _, _) = hsl(rgb);
        // Cuánto color tiene de verdad: ni lo casi negro ni lo casi gris.
        let chroma = f32::from(p[0].max(p[1]).max(p[2]) - p[0].min(p[1]).min(p[2])) / 255.0;
        bins[(h * BINS as f32 / 6.0) as usize % BINS] += chroma;
        n += 1.0;
    }
    let around = |k: usize| bins[(k + BINS - 1) % BINS] + 2.0 * bins[k] + bins[(k + 1) % BINS];
    let best = (0..BINS).max_by(|&a, &b| around(a).total_cmp(&around(b)))?;
    (n > 0.0 && bins.iter().sum::<f32>() / n > 0.06)
        .then_some((best as f32 + 0.5) * 6.0 / BINS as f32)
}

/// Los colores de un escritorio pasados al tono de un fondo: cada panel guarda
/// su luz, y el degradado, la distancia entre sus dos tonos. El cristal ya
/// toma el color de lo que tiene detrás.
fn adapt(copies: &mut [Placement], color: &mut u32, hue: f32) {
    for c in copies {
        let Some(rgb) = c.face.solid else { continue };
        let (h, s, l) = hsl(rgb);
        let s = s.min(0.5);
        let fade = c.face.fade.map(|f| {
            let (h2, s2, l2) = hsl(f.to);
            // Por el camino corto, y sin irse a otro color.
            let turn = ((h2 - h + 3.0).rem_euclid(6.0) - 3.0).clamp(-0.6, 0.6);
            Fade {
                to: from_hsl((hue + turn).rem_euclid(6.0), s2.min(0.5), l2),
                ..f
            }
        });
        c.face.set_solid(from_hsl(hue, s, l), fade);
    }
    // Claro y vivo: se tiene que leer sobre los widgets.
    *color = from_hsl(hue, 0.65, 0.68);
}

// --- Compartir ---------------------------------------------------------------------------

/// `name`, `author`, `wallpaper` y, de la pantalla, `work`, `scale` y
/// `copies` (dónde está cada una de verdad: las que se apilan solas no tienen
/// posición en el archivo).
fn pack_here(o: &Value, file: Option<PathBuf>) -> Result<Value, String> {
    let name = o["name"]
        .as_str()
        .and_then(desks::clean_name)
        .ok_or("name")?;
    let area = Area::parse(o).ok_or("work")?;
    let widgets = library::default_dir()?;
    let saved = desk::read(&widgets.join(desk::FILE))?.ok_or("escritorio.json")?;
    let Some(file) = file.or_else(|| pick(true, &file_name(&name))) else {
        return Ok(json!({ "ok": true, "file": null }));
    };
    let author = o["author"].as_str().and_then(desks::clean_name);
    let _com = backdrop::ComScope::new();
    let tmp = Tmp::new("compartir")?;
    let wallpaper = if o["wallpaper"] == true {
        let jpg = tmp.0.join("wallpaper.jpg");
        let src = current().ok_or(crate::lang::t(
            "the wallpaper can’t be read",
            "no se puede leer el fondo de pantalla",
        ))?;
        to_jpeg(&src, &jpg, WALLPAPER_SIDE)?;
        Some(jpg)
    } else {
        None
    };
    let at: Vec<_> = o["copies"].as_array().cloned().unwrap_or_default();
    let color = saved.color.unwrap_or(crate::view::DEFAULT_ACCENT);
    let head = json!({ "name": name, "author": author });
    pack(
        &widgets,
        &saved.copies,
        &at,
        area,
        color,
        &head,
        wallpaper.as_deref(),
        &tmp.0,
        &file,
    )?;
    Ok(json!({ "ok": true, "file": file }))
}

#[allow(clippy::too_many_arguments)]
fn pack(
    widgets: &Path,
    copies: &[Placement],
    at: &[Value],
    area: Area,
    color: u32,
    head: &Value,
    wallpaper: Option<&Path>,
    tmp: &Path,
    file: &Path,
) -> Result<(), String> {
    let mut ids: Vec<(String, String)> = Vec::new(); // (carpeta, id)
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    let mut out = Vec::new();
    let read = |p: &Path| std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()));
    for (k, c) in copies.iter().enumerate() {
        let dir = widgets.join(&c.widget);
        // Uno que no se puede leer ahora no está en pantalla: no se comparte.
        let Ok(w) = library::read_widget(&dir.join("widget.json")) else {
            continue;
        };
        if !ids.iter().any(|(f, _)| *f == c.widget) {
            let pkg = tmp.join("widget.hwidget");
            maker::export(&dir, &pkg).map_err(|e| format!("{}: {e}", w.name))?;
            entries.push((format!("widgets/{}.hwidget", ids.len()), read(&pkg)?));
            ids.push((c.widget.clone(), w.id.clone()));
        }
        let mut c = c.clone();
        c.widget = w.id.clone();
        c.note = None;
        // Solo opciones de una lista del widget: ni lugares ni zonas.
        c.settings.retain(|k, _| {
            w.settings
                .iter()
                .any(|s| s.name == *k && matches!(s.kind, settings::Kind::Choice { .. }))
        });
        let num = |k2: &str| at.get(k).and_then(|v| v[k2].as_f64()).map(|n| n as f32);
        // En otro monitor: sin posición, y quien lo reciba lo verá en un hueco.
        c.pos = num("x").zip(num("y")).and_then(|(x, y)| {
            let (x, y) = ((x - area.x) / area.scale, (y - area.y) / area.scale);
            let (cx, cy) = (x + w.w / 2.0, y + w.h / 2.0);
            let (aw, ah) = area.size();
            (cx >= 0.0 && cy >= 0.0 && cx <= aw && cy <= ah)
                .then_some((x.round() as i32, y.round() as i32))
        });
        out.push(c);
    }
    if out.is_empty() {
        return Err(crate::lang::t(
            "there are no widgets on this desktop",
            "no hay widgets en este escritorio",
        )
        .into());
    }
    let doc = desk::doc(&out, &Map::new(), 1.0, Default::default());
    let (aw, ah) = area.size();
    let desk = json!({
        "format": FORMAT,
        "name": head["name"],
        "author": head["author"],
        "screen": { "w": aw.round(), "h": ah.round() },
        "color": desk::color_text(color),
        "copias": doc["copias"],
    });
    let text = serde_json::to_vec_pretty(&desk).map_err(|e| e.to_string())?;
    entries.insert(0, ("desk.json".into(), text));
    if let Some(w) = wallpaper {
        entries.push(("wallpaper.jpg".into(), read(w)?));
    }
    // Lo de dentro ya va comprimido.
    use zip::write::SimpleFileOptions;
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, bytes) in entries {
        zip.start_file(name, opts).map_err(|e| e.to_string())?;
        zip.write_all(&bytes).map_err(|e| e.to_string())?;
    }
    let bytes = zip.finish().map_err(|e| e.to_string())?.into_inner();
    // Primero, al lado, y se comprueba como al recibirlo: si algo falla, el
    // archivo que hubiera no se toca.
    let part = file.with_extension("hdesk.tmp");
    let res = std::fs::write(&part, bytes)
        .map_err(|e| e.to_string())
        .and_then(|_| unpack(&part, &tmp.join("prueba")))
        .and_then(|_| std::fs::rename(&part, file).map_err(|e| e.to_string()));
    if res.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    res
}

/// Un nombre de archivo a partir del nombre del escritorio.
fn file_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| if r#"\/:*?"<>|"#.contains(c) { '-' } else { c })
        .collect();
    let clean = clean.trim_end_matches(['.', ' ']);
    if clean.is_empty() || crate::widget::is_device_name(clean.split('.').next().unwrap_or("")) {
        return format!("Harusaka.{EXT}");
    }
    format!("{clean}.{EXT}")
}

// --- Recibir -----------------------------------------------------------------------------

/// Un `.hdesk` ya comprobado.
struct Received {
    name: String,
    author: Option<String>,
    screen: (f32, f32),
    color: u32,
    copies: Vec<Placement>,
    /// Los widgets y el paquete de cada uno.
    widgets: Vec<(Widget, PathBuf)>,
    wallpaper: bool,
}

/// Comprueba `file` y lo deja en `dest`: `desk.json`, los paquetes en
/// `widgets/`, cada uno descomprimido en `w/<id>`, y `fondo.jpg`.
fn unpack(file: &Path, dest: &Path) -> Result<(), String> {
    let err = |e: std::io::Error| e.to_string();
    if std::fs::metadata(file).map_err(err)?.len() > MAX_BYTES {
        return Err(crate::tr!(
            "the file is over the {} MB limit",
            "el archivo supera el límite de {} MB",
            MAX_BYTES / (1024 * 1024)
        ));
    }
    let _ = std::fs::remove_dir_all(dest);
    std::fs::create_dir_all(dest.join("widgets")).map_err(err)?;
    let mut zip = zip::ZipArchive::new(File::open(file).map_err(err)?)
        .map_err(|e| crate::tr!("it isn’t a valid zip: {e}", "no es un zip válido: {e}"))?;
    let mut seen = HashSet::new();
    for i in 0..zip.len() {
        let entry = zip.by_index(i).map_err(|e| e.to_string())?;
        let name = entry.name().map_err(|_| "UTF-8")?.into_owned();
        // Solo estos nombres, exactos: ninguna ruta sale del archivo.
        let (to, limit) = match name.as_str() {
            "desk.json" => (dest.join("desk.json"), MAX_JSON),
            "wallpaper.jpg" => (dest.join("original.jpg"), MAX_WALLPAPER),
            n => {
                let k = n
                    .strip_prefix("widgets/")
                    .and_then(|n| n.strip_suffix(".hwidget"))
                    .filter(|k| k.bytes().all(|b| b.is_ascii_digit()))
                    .and_then(|k| k.parse::<usize>().ok())
                    .filter(|k| *k < MAX_WIDGETS)
                    .ok_or_else(|| {
                        crate::tr!(
                            "it has something that doesn’t belong in a desktop",
                            "lleva algo que no va en un escritorio"
                        )
                    })?;
                (
                    dest.join("widgets").join(format!("{k}.hwidget")),
                    package::MAX_PACKAGE_BYTES,
                )
            }
        };
        if entry.encrypted() || entry.is_symlink() || !seen.insert(to.clone()) {
            return Err(name);
        }
        let mut out = File::create(&to).map_err(err)?;
        package::copy_limited(entry, &mut out, limit, &mut [0; 8])
            .map_err(|e| format!("{name}: {e}"))?;
    }
    for e in std::fs::read_dir(dest.join("widgets")).map_err(err)? {
        let pkg = e.map_err(err)?.path();
        let to = dest.join("w").join(pkg.file_stem().unwrap_or_default());
        package::unpack(&pkg, &to)?;
    }
    let original = dest.join("original.jpg");
    if original.exists() {
        let mut magic = [0; 3];
        let _ = File::open(&original).and_then(|mut f| f.read_exact(&mut magic));
        if magic != [0xFF, 0xD8, 0xFF] {
            return Err("wallpaper.jpg".into());
        }
        let _com = backdrop::ComScope::new();
        to_jpeg(&original, &dest.join("fondo.jpg"), WALLPAPER_SIDE)?;
        let _ = std::fs::remove_file(&original);
    }
    load(dest).map(drop)
}

/// Lee lo que dejó [`unpack`].
fn load(dir: &Path) -> Result<Received, String> {
    let text = std::fs::read_to_string(dir.join("desk.json"))
        .map_err(|_| crate::tr!("{} is missing", "falta {}", "desk.json"))?;
    let v: Value = serde_json::from_str(&text).map_err(|e| format!("desk.json: {e}"))?;
    if v["format"] != FORMAT {
        return Err(crate::lang::t(
            "it was made with a newer version of Harusaka",
            "se hizo con una versión más nueva de Harusaka",
        )
        .into());
    }
    let side = |k: &str| {
        v["screen"][k]
            .as_f64()
            .map(|n| n as f32)
            .filter(|n| (200.0..=20000.0).contains(n))
            .ok_or("desk.json: screen")
    };
    let mut widgets: Vec<(Widget, PathBuf)> = Vec::new();
    for k in 0..MAX_WIDGETS {
        let pkg = dir.join("widgets").join(format!("{k}.hwidget"));
        if !pkg.exists() {
            continue;
        }
        let w = library::read_widget(&dir.join("w").join(k.to_string()).join("widget.json"))?;
        if !w.on_desktop() || widgets.iter().any(|(o, _)| o.id == w.id) {
            return Err(format!("desk.json: {}", w.id));
        }
        widgets.push((w, pkg));
    }
    let mut saved = desk::parse(&text).map_err(|e| format!("desk.json: {e}"))?;
    saved
        .copies
        .retain(|c| widgets.iter().any(|(w, _)| w.id == c.widget));
    if saved.copies.is_empty() {
        return Err(crate::lang::t("it has no widgets", "no lleva ningún widget").into());
    }
    widgets.retain(|(w, _)| saved.copies.iter().any(|c| c.widget == w.id));
    for c in &mut saved.copies {
        c.note = None;
        // Un número absurdo no se sale de las cuentas.
        c.pos = c
            .pos
            .map(|(x, y)| (x.clamp(-20000, 20000), y.clamp(-20000, 20000)));
        if let Some((w, _)) = widgets.iter().find(|(w, _)| w.id == c.widget) {
            c.settings.retain(|k, _| {
                w.settings
                    .iter()
                    .any(|s| s.name == *k && matches!(s.kind, settings::Kind::Choice { .. }))
            });
        }
    }
    Ok(Received {
        name: v["name"]
            .as_str()
            .and_then(desks::clean_name)
            .ok_or("desk.json: name")?,
        author: v["author"].as_str().and_then(desks::clean_name),
        screen: (side("w")?, side("h")?),
        color: saved.color.unwrap_or(crate::view::DEFAULT_ACCENT),
        copies: saved.copies,
        widgets,
        wallpaper: dir.join("fondo.jpg").exists(),
    })
}

impl Received {
    /// Pone las copias en la pantalla de este equipo: posiciones en píxeles.
    fn settle(&mut self, area: Area) {
        let size = |id: &str| {
            let w = self.widgets.iter().find(|(w, _)| w.id == id);
            w.map_or((0.0, 0.0), |(w, _)| (w.w, w.h))
        };
        let items: Vec<_> = self
            .copies
            .iter()
            .map(|c| {
                let (w, h) = size(&c.widget);
                (c.pos.map(|(x, y)| (x as f32, y as f32)), w, h)
            })
            .collect();
        let at = arrange(&items, self.screen, area.size());
        for (c, (x, y)) in self.copies.iter_mut().zip(at) {
            c.pos = Some((
                (area.x + x * area.scale).round() as i32,
                (area.y + y * area.scale).round() as i32,
            ));
        }
    }
}

/// El aspecto de una copia, para la miniatura de Studio.
fn face_json(f: Face) -> Value {
    json!({
        "tone": desk::tone_name(f.light),
        "panel": f.solid.map(desk::color_text),
        "fade": f.fade.map(Fade::to_json),
        "ends": crate::view::panel_ends(f).map(|e| e.map(desk::color_text)),
    })
}

/// Deja `file` (o el que elija el usuario) en `dir` y dice qué lleva y cómo
/// quedaría aquí, con sus colores y con los del fondo del usuario.
fn open_here(dir: &Path, o: &Value, file: Option<PathBuf>) -> Result<Value, String> {
    let area = Area::parse(o).ok_or("work")?;
    let Some(file) = file.or_else(|| pick(false, "")) else {
        return Ok(json!({ "ok": true, "name": null }));
    };
    if !is_desk(&file) {
        return Err(crate::lang::t(
            "it isn’t a Harusaka desktop (.hdesk)",
            "no es un escritorio de Harusaka (.hdesk)",
        )
        .into());
    }
    unpack(&file, dir)?;
    let mut r = load(dir)?;
    r.settle(area);
    let installed = library::default_dir()?;
    let theirs: Vec<Value> = r.copies.iter().map(|c| face_json(c.face)).collect();
    let mut mine = r.copies.clone();
    let mut mine_color = r.color;
    let _com = backdrop::ComScope::new();
    if let Some(hue) = backdrop::small(96).and_then(|(px, ..)| main_hue(&px)) {
        adapt(&mut mine, &mut mine_color, hue);
    }
    let copies: Vec<Value> = r
        .copies
        .iter()
        .zip(&theirs)
        .zip(&mine)
        .map(|((c, t), m)| {
            let (w, _) = r.widgets.iter().find(|(w, _)| w.id == c.widget).unwrap();
            let (x, y) = c.pos.unwrap_or_default();
            json!({
                "widget": c.widget, "x": x, "y": y,
                "w": (w.w * area.scale).round(), "h": (w.h * area.scale).round(),
                "theirs": t, "mine": face_json(m.face),
            })
        })
        .collect();
    let widgets: Vec<Value> = r
        .widgets
        .iter()
        .map(|(w, pkg)| {
            let have = package::find_installed(&installed, &w.id).is_some_and(|f| f.1.is_some());
            json!({
                "id": w.id, "name": w.name, "network": w.network, "have": have,
                "dir": pkg.file_stem().map(|s| s.to_string_lossy()),
            })
        })
        .collect();
    Ok(json!({
        "ok": true,
        "name": r.name,
        "author": r.author,
        "color": desk::color_text(r.color),
        "mine_color": desk::color_text(mine_color),
        "wallpaper": r.wallpaper,
        // Un fondo que se mueve o cambia solo no se sustituye.
        "can_wallpaper": still_wallpaper(),
        "widgets": widgets,
        "copies": copies,
    }))
}

/// Guarda el que está en `dir` entre los escritorios del usuario e instala los
/// widgets que le falten. `skip`: `id` de los que no quiere. `hosts`: los
/// sitios de internet que ha visto y aceptado. `wallpaper`: usar el suyo.
/// `adapt`: pasar los colores a los del fondo del usuario.
fn take_here(dir: &Path, o: &Value) -> Result<Value, String> {
    let widgets = library::default_dir()?;
    let area = Area::parse(o).ok_or("work")?;
    let texts = |k: &str| -> Vec<String> {
        let list = o[k].as_array().into_iter().flatten();
        list.filter_map(Value::as_str).map(str::to_owned).collect()
    };
    let theirs = o["wallpaper"] == true;
    let _com = backdrop::ComScope::new();
    let hue = (o["adapt"] == true)
        .then(|| backdrop::small(96).and_then(|(px, ..)| main_hue(&px)))
        .flatten();
    let id = take(
        dir,
        &widgets,
        area,
        &texts("skip"),
        &texts("hosts"),
        hue,
        theirs,
    )?;
    package::notify_resident();
    Ok(json!({ "ok": true, "id": id }))
}

fn take(
    dir: &Path,
    widgets: &Path,
    area: Area,
    skip: &[String],
    hosts: &[String],
    hue: Option<f32>,
    wallpaper: bool,
) -> Result<String, String> {
    let mut r = load(dir)?;
    r.settle(area);
    r.copies.retain(|c| !skip.contains(&c.widget));
    r.widgets.retain(|(w, _)| !skip.contains(&w.id));
    if r.copies.is_empty() {
        return Err(crate::lang::t("no widgets are left", "no queda ningún widget").into());
    }
    let desks_dir = desks::dir(widgets);
    // El de ahora también ocupa un sitio, si aún no estaba guardado.
    if desks::list(&desks_dir).len() + 1 >= desks::MAX_DESKS {
        return Err(crate::tr!(
            "you already have {} desktops: delete one first",
            "ya tienes {} escritorios: borra uno antes",
            desks::MAX_DESKS - 1
        ));
    }
    // Un widget que ya está instalado se queda como está: el archivo de otra
    // persona no puede cambiarlo, aunque diga llamarse igual.
    let mut missing = Vec::new();
    for (w, pkg) in &r.widgets {
        let folder = match package::find_installed(widgets, &w.id) {
            Some((d, Some(_))) => d
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            _ => {
                if let Some(h) = w.network.iter().find(|h| !hosts.contains(h)) {
                    return Err(crate::tr!(
                        "“{}” connects to {h}, and you haven’t allowed it",
                        "«{}» se conecta a {h}, y no lo has permitido",
                        w.name
                    ));
                }
                missing.push(pkg.clone());
                w.id.clone()
            }
        };
        for c in r.copies.iter_mut().filter(|c| c.widget == w.id) {
            c.widget = folder.clone();
        }
    }
    let count = std::fs::read_dir(widgets).map_or(0, |d| {
        d.filter_map(|e| e.ok())
            .filter(|e| e.path().is_dir())
            .count()
    });
    if count + missing.len() > MAX_WIDGETS {
        return Err(crate::tr!(
            "you would have more than {MAX_WIDGETS} widgets installed: remove some first",
            "tendrías más de {MAX_WIDGETS} widgets instalados: quita alguno antes"
        ));
    }
    if let Some(hue) = hue {
        adapt(&mut r.copies, &mut r.color, hue);
    }
    // Primero el escritorio: así, al ver aparecer los widgets, Harusaka sabe
    // que son de él y no los pone en el de ahora.
    let id = desks::new_id(&desks_dir);
    desks::write(
        &desks_dir, &id, &r.name, &r.copies, area.scale, r.color, false,
    )
    .map_err(|e| e.to_string())?;
    let mut added: Vec<PathBuf> = Vec::new();
    let res = (|| {
        if wallpaper && r.wallpaper {
            let jpg = desks_dir.join(format!("{id}.jpg"));
            std::fs::copy(dir.join("fondo.jpg"), &jpg).map_err(|e| e.to_string())?;
            let doc = json!({ "ajuste": DWPOS_FILL.0, "fondos": [{ "imagen": jpg }] });
            desk::write_doc(&wallpaper_file(&desks_dir, &id), &doc).map_err(|e| e.to_string())?;
        }
        for pkg in &missing {
            added.push(package::prepare(pkg, widgets)?.commit()?);
        }
        Ok(())
    })();
    if let Err(e) = res {
        for d in added {
            let _ = std::fs::remove_dir_all(d);
        }
        desks::remove(&desks_dir, &id);
        return Err(e);
    }
    Ok(id)
}

// --- El fondo de pantalla ------------------------------------------------------------------

/// Dónde se apunta el fondo de pantalla de un escritorio: `ajuste` (cómo se
/// coloca), `color` y `fondos`, uno por monitor (sin `monitor`, para todos).
fn wallpaper_file(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.fondo.json"))
}

fn desktop() -> Option<IDesktopWallpaper> {
    unsafe { CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL).ok() }
}

/// El fondo es una imagen quieta (o un color): ni animado ni una presentación,
/// que se perderían al cambiarlos.
fn still_wallpaper() -> bool {
    !backdrop::live_wallpaper()
        && desktop()
            .is_some_and(|d| unsafe { d.GetStatus() }.is_ok_and(|s| s.0 & DSS_SLIDESHOW.0 == 0))
}

/// Los fondos de cada monitor conectado: su nombre, la imagen y si es el
/// principal.
fn monitors(d: &IDesktopWallpaper) -> Vec<(String, String, bool)> {
    let take = |p: windows::core::PWSTR| unsafe {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as *const _));
        s
    };
    let mut out = Vec::new();
    unsafe {
        for i in 0..d.GetMonitorDevicePathCount().unwrap_or(0) {
            let Ok(id) = d.GetMonitorDevicePathAt(i).map(take) else {
                continue;
            };
            let h = HSTRING::from(&id);
            let Ok(r) = d.GetMonitorRECT(&h) else {
                continue;
            };
            if r.right > r.left {
                let image = d.GetWallpaper(&h).map(take).unwrap_or_default();
                out.push((id, image, r.left == 0 && r.top == 0));
            }
        }
    }
    out
}

/// La imagen de fondo del monitor principal, si es una quieta.
fn current() -> Option<PathBuf> {
    if !still_wallpaper() {
        return None;
    }
    let all = monitors(&desktop()?);
    let main = all.iter().find(|m| m.2)?;
    Some(PathBuf::from(&main.1)).filter(|p| p.is_file())
}

fn change_wallpaper(old: &str, new: Option<&str>) {
    let Some(dir) = library::default_dir().ok().map(|d| desks::dir(&d)) else {
        return;
    };
    if !desks::valid_id(old) || !new.is_none_or(desks::valid_id) || !still_wallpaper() {
        return;
    }
    let Some(d) = desktop() else { return };
    unsafe {
        let list: Vec<Value> = monitors(&d)
            .into_iter()
            .map(|(m, image, _)| json!({ "monitor": m, "imagen": image }))
            .collect();
        let doc = json!({
            "ajuste": d.GetPosition().map_or(DWPOS_FILL.0, |p| p.0),
            "color": d.GetBackgroundColor().map_or(0, |c| c.0),
            "fondos": list,
        });
        let _ = desk::write_doc(&wallpaper_file(&dir, old), &doc);
        // Sin nada apuntado, el fondo no cambia.
        let Some(v) = new.and_then(|id| read_wallpaper(&dir, id)) else {
            return;
        };
        for f in v["fondos"].as_array().into_iter().flatten() {
            let image = f["imagen"].as_str().unwrap_or_default();
            let monitor = f["monitor"].as_str().map(HSTRING::from);
            let monitor = monitor
                .as_ref()
                .map_or(PCWSTR::null(), |m| PCWSTR(m.as_ptr()));
            if image.is_empty() {
                // Un color liso.
                let _ = d.Enable(false);
            } else if Path::new(image).is_file() {
                let _ = d.SetWallpaper(monitor, &HSTRING::from(image));
            }
        }
        if let Some(p) = v["ajuste"].as_i64() {
            let _ = d.SetPosition(DESKTOP_WALLPAPER_POSITION(p as i32));
        }
        if let Some(c) = v["color"].as_u64() {
            let _ = d.SetBackgroundColor(COLORREF(c as u32 & 0xFF_FFFF));
        }
    }
}

fn read_wallpaper(dir: &Path, id: &str) -> Option<Value> {
    let text = std::fs::read_to_string(wallpaper_file(dir, id)).ok()?;
    serde_json::from_str(&text).ok()
}

/// La miniatura del fondo de ahora, o del escritorio `id`. `still`: si el de
/// ahora se puede compartir.
fn thumb(o: &Value) -> Result<(Value, Vec<u8>), String> {
    let _com = backdrop::ComScope::new();
    let tmp = Tmp::new("miniatura")?;
    let jpg = tmp.0.join("m.jpg");
    let saved = match o["id"].as_str() {
        Some(id) if desks::valid_id(id) => {
            let dir = desks::dir(&library::default_dir()?);
            let v = read_wallpaper(&dir, id).ok_or("fondo")?;
            Some(PathBuf::from(
                v["fondos"][0]["imagen"].as_str().unwrap_or_default(),
            ))
        }
        Some(_) => return Err("id".into()),
        None => current(),
    };
    let still = saved.is_some();
    match saved {
        Some(src) => to_jpeg(&src, &jpg, THUMB_SIDE)?,
        // Animado: lo último que se vio de él.
        None => {
            let (px, w, h) = backdrop::small(240).ok_or("fondo")?;
            pixels_to_jpeg(&px, w, h, &jpg)?;
        }
    }
    let bytes = std::fs::read(&jpg).map_err(|e| e.to_string())?;
    Ok((json!({ "ok": true, "still": still }), bytes))
}

/// Pasa una imagen a JPEG, reducida a `max` píxeles de lado y sin nada más que
/// la imagen. La lee WIC, la biblioteca de Windows.
fn to_jpeg(src: &Path, dst: &Path, max: u32) -> Result<(), String> {
    let run = || -> windows::core::Result<()> {
        unsafe {
            let wic: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let dec = wic.CreateDecoderFromFilename(
                &HSTRING::from(src.as_os_str()),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )?;
            let frame = dec.GetFrame(0)?;
            let (mut w, mut h) = (0, 0);
            frame.GetSize(&mut w, &mut h)?;
            if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE {
                return Err(windows::Win32::Foundation::E_INVALIDARG.into());
            }
            let k = (max as f32 / w.max(h) as f32).min(1.0);
            let side = |n: u32| ((n as f32 * k).round() as u32).max(1);
            let scaler = wic.CreateBitmapScaler()?;
            scaler.Initialize(&frame, side(w), side(h), WICBitmapInterpolationModeFant)?;
            encode(&wic, &scaler.into(), side(w), side(h), dst)
        }
    };
    run().map_err(|e| {
        crate::tr!(
            "the wallpaper can’t be used: {}",
            "el fondo de pantalla no se puede usar: {}",
            e.message()
        )
    })
}

fn pixels_to_jpeg(px: &[u8], w: u32, h: u32, dst: &Path) -> Result<(), String> {
    let run = || -> windows::core::Result<()> {
        unsafe {
            let wic: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let bmp = wic.CreateBitmapFromMemory(w, h, &GUID_WICPixelFormat32bppBGR, w * 4, px)?;
            encode(&wic, &bmp.into(), w, h, dst)
        }
    };
    run().map_err(|e| e.message())
}

unsafe fn encode(
    wic: &IWICImagingFactory,
    src: &IWICBitmapSource,
    w: u32,
    h: u32,
    dst: &Path,
) -> windows::core::Result<()> {
    unsafe {
        let conv = wic.CreateFormatConverter()?;
        conv.Initialize(
            src,
            &GUID_WICPixelFormat24bppBGR,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )?;
        let out = wic.CreateStream()?;
        out.InitializeFromFilename(&HSTRING::from(dst.as_os_str()), GENERIC_WRITE.0)?;
        let enc = wic.CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null())?;
        enc.Initialize(&out, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        enc.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.ok_or(windows::Win32::Foundation::E_FAIL)?;
        frame.Initialize(None)?;
        frame.SetSize(w, h)?;
        let mut format = GUID_WICPixelFormat24bppBGR;
        frame.SetPixelFormat(&mut format)?;
        frame.WriteSource(&conv, std::ptr::null())?;
        frame.Commit()?;
        enc.Commit()
    }
}

// --- Diálogos y carpetas -------------------------------------------------------------------

/// Diálogo de Windows para abrir o guardar un `.hdesk`. `None` si se cancela.
fn pick(save: bool, name: &str) -> Option<PathBuf> {
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::core::Interface;
    let _com = backdrop::ComScope::new();
    unsafe {
        let dialog: IFileDialog = if save {
            let d: IFileSaveDialog =
                CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
            d.cast().ok()?
        } else {
            let d: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
            d.cast().ok()?
        };
        let types = [COMDLG_FILTERSPEC {
            pszName: crate::lang::t(
                w!("Harusaka desktops (*.hdesk)"),
                w!("Escritorios de Harusaka (*.hdesk)"),
            ),
            pszSpec: w!("*.hdesk"),
        }];
        dialog.SetFileTypes(&types).ok()?;
        dialog.SetDefaultExtension(w!("hdesk")).ok()?;
        dialog.SetFileName(&HSTRING::from(name)).ok()?;
        dialog
            .SetTitle(if save {
                crate::lang::t(w!("Share desktop"), w!("Compartir escritorio"))
            } else {
                crate::lang::t(w!("Open a desktop"), w!("Abrir un escritorio"))
            })
            .ok()?;
        dialog.Show(None).ok()?;
        let p = dialog
            .GetResult()
            .ok()?
            .GetDisplayName(SIGDN_FILESYSPATH)
            .ok()?;
        let path = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        path.map(PathBuf::from)
    }
}

/// Una carpeta temporal propia, que se borra al acabar.
struct Tmp(PathBuf);

impl Tmp {
    fn new(tag: &str) -> Result<Self, String> {
        let d = std::env::temp_dir().join(format!("harusaka-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
        Ok(Self(d))
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL: Area = Area {
        x: 0.0,
        y: 0.0,
        w: 1920.0,
        h: 1032.0,
        scale: 1.0,
    };

    /// Una carpeta de widgets con algunos de los ejemplos.
    fn library_with(t: &Path, names: &[&str]) -> PathBuf {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
        let widgets = t.join("widgets");
        for n in names {
            std::fs::create_dir_all(widgets.join(n)).unwrap();
            for f in ["widget.json", "preview.png"] {
                std::fs::copy(root.join(n).join(f), widgets.join(n).join(f)).unwrap();
            }
        }
        std::fs::create_dir_all(&widgets).unwrap();
        widgets
    }

    fn copy(widget: &str, pos: (i32, i32)) -> Placement {
        Placement {
            widget: widget.into(),
            pos: Some(pos),
            settings: Map::new(),
            face: Face::default(),
            note: None,
        }
    }

    fn shared(t: &Path) -> PathBuf {
        let widgets = library_with(&t.join("suyo"), &["clock", "weather", "notes"]);
        let mut copies = vec![
            copy("clock", (40, 40)),
            copy("clock", (1620, 40)),
            copy("weather", (40, 200)),
            copy("notes", (40, 500)),
        ];
        copies[0].face.set_solid(
            0x173229,
            Fade::parse(&json!({"hasta": "#2F5140", "hacia": "abajo"})),
        );
        copies[2].settings = serde_json::from_str(
            r#"{"city": {"name": "Secreta", "lat": 1.5, "lon": 2.5}, "units": "imperial"}"#,
        )
        .unwrap();
        copies[3].note = Some(7);
        std::fs::write(widgets.join("nota-7.txt"), "privado").unwrap();
        let at: Vec<Value> = copies
            .iter()
            .map(|c| json!({ "x": c.pos.unwrap().0, "y": c.pos.unwrap().1 }))
            .collect();
        let file = t.join("x.hdesk");
        let head = json!({ "name": "Bosque", "author": "Lucía" });
        let tmp = t.join("tmp");
        std::fs::create_dir_all(&tmp).unwrap();
        pack(
            &widgets, &copies, &at, FULL, 0xE9B44C, &head, None, &tmp, &file,
        )
        .unwrap();
        file
    }

    #[test]
    fn shares_without_anything_private() {
        let t = Tmp::new("t-privado").unwrap();
        let file = shared(&t.0);
        let out = t.0.join("recibido");
        unpack(&file, &out).unwrap();
        let text = std::fs::read_to_string(out.join("desk.json")).unwrap();
        for secret in ["Secreta", "city", "nota", "privado"] {
            assert!(!text.contains(secret), "{secret}: {text}");
        }
        let r = load(&out).unwrap();
        assert_eq!(
            (r.name.as_str(), r.author.as_deref()),
            ("Bosque", Some("Lucía"))
        );
        assert_eq!(
            (r.copies.len(), r.widgets.len(), r.wallpaper),
            (4, 3, false)
        );
        assert_eq!(r.copies[2].settings["units"], "imperial");
        assert_eq!(r.copies[0].face.solid, Some(0x173229));
    }

    #[test]
    fn takes_only_what_is_missing_and_allowed() {
        let t = Tmp::new("t-usar").unwrap();
        let out = t.0.join("recibido");
        unpack(&shared(&t.0), &out).unwrap();
        // Quien lo recibe tiene su propio reloj, cambiado.
        let mine = library_with(&t.0.join("mio"), &["clock"]);
        let json = mine.join("clock").join("widget.json");
        let own = std::fs::read_to_string(&json).unwrap() + "\n";
        std::fs::write(&json, &own).unwrap();
        let none: [String; 0] = [];
        // El clima se conecta a un sitio que no se ha aceptado: nada cambia.
        assert!(take(&out, &mine, FULL, &none, &none, None, false).is_err());
        assert!(desks::list(&desks::dir(&mine)).is_empty());
        assert_eq!(std::fs::read_dir(&mine).unwrap().count(), 1);
        // Sin él, sí.
        let weather = load(&out)
            .unwrap()
            .widgets
            .iter()
            .find(|(w, _)| !w.network.is_empty())
            .unwrap()
            .0
            .id
            .clone();
        let id = take(&out, &mine, FULL, &[weather], &none, None, false).unwrap();
        let d = desks::read(&desks::dir(&mine), &id).unwrap();
        assert_eq!(d.saved.copies.len(), 3);
        assert_eq!(d.saved.copies[0].widget, "clock");
        assert_eq!(d.saved.copies[1].pos, Some((1620, 40)));
        assert_eq!(std::fs::read_to_string(&json).unwrap(), own);
        for c in &d.saved.copies {
            assert!(mine.join(&c.widget).join("widget.json").is_file());
        }
        // Y aceptándolo, también.
        let host = ["api.open-meteo.com".to_owned()];
        assert!(take(&out, &mine, FULL, &none, &host, Some(4.5), false).is_ok());
    }

    #[test]
    fn rejects_files_with_anything_else() {
        use zip::write::SimpleFileOptions;
        let t = Tmp::new("t-malos").unwrap();
        for name in [
            "../fuera.txt",
            "widgets/a.exe",
            "widgets/../0.hwidget",
            "widgets/99.hwidget",
            "otro.json",
        ] {
            let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
            z.start_file("desk.json", SimpleFileOptions::default())
                .unwrap();
            z.write_all(b"{}").unwrap();
            z.start_file(name, SimpleFileOptions::default()).unwrap();
            z.write_all(b"MZ").unwrap();
            let file = t.0.join("m.hdesk");
            std::fs::write(&file, z.finish().unwrap().into_inner()).unwrap();
            assert!(unpack(&file, &t.0.join("r")).is_err(), "{name}");
        }
        std::fs::write(t.0.join("m.hdesk"), "no").unwrap();
        assert!(unpack(&t.0.join("m.hdesk"), &t.0.join("r")).is_err());
    }

    #[test]
    fn fits_other_screens() {
        let items = [
            (Some((40.0, 40.0)), 260.0, 120.0),
            (Some((1620.0, 40.0)), 260.0, 120.0),
            (Some((830.0, 456.0)), 260.0, 120.0),
            (None, 300.0, 200.0),
        ];
        let from = (1920.0, 1032.0);
        // En la misma pantalla, nada se mueve.
        let same = arrange(&items, from, from);
        assert_eq!(&same[..3], [(40.0, 40.0), (1620.0, 40.0), (830.0, 456.0)]);
        // Más ancha: pegado a cada lado y centrado.
        let wide = arrange(&items, from, (2560.0, 1392.0));
        assert_eq!((wide[0].0, wide[1].0, wide[2].0), (40.0, 2260.0, 1150.0));
        // Más pequeña: nada fuera ni encima.
        let to = (1000.0, 620.0);
        let small = arrange(&items, from, to);
        for (k, a) in small.iter().enumerate() {
            let (w, h) = (items[k].1, items[k].2);
            assert!(
                a.0 >= 0.0 && a.1 >= 0.0 && a.0 + w <= to.0 && a.1 + h <= to.1,
                "{k} {a:?}"
            );
            for (j, b) in small.iter().enumerate().skip(k + 1) {
                let apart = a.0 + w <= b.0 + 0.5
                    || b.0 + items[j].1 <= a.0 + 0.5
                    || a.1 + h <= b.1 + 0.5
                    || b.1 + items[j].2 <= a.1 + 0.5;
                assert!(apart, "{k} {j} {small:?}");
            }
        }
    }

    #[test]
    fn adapts_colors_and_keeps_light() {
        for rgb in [0x173229, 0xE0709A, 0x4DB2EC, 0x808080, 0, 0xFFFFFF] {
            let (h, s, l) = hsl(rgb);
            assert_eq!(from_hsl(h, s, l), rgb, "{rgb:06X}");
        }
        // Un fondo morado oscuro (BGRA) y uno gris.
        assert!((main_hue(&[0x70, 0x30, 0x50, 255].repeat(50)).unwrap() - 4.5).abs() < 0.4);
        assert!(main_hue(&[0x70, 0x70, 0x70, 255].repeat(50)).is_none());
        let mut c = [copy("a", (0, 0)), copy("b", (0, 0))];
        c[0].face.set_solid(0x173229, None);
        let mut color = 0xE9B44C;
        adapt(&mut c, &mut color, 4.5);
        let (h, _, l) = hsl(c[0].face.solid.unwrap());
        assert!((h - 4.5).abs() < 0.2 && (l - hsl(0x173229).2).abs() < 0.02);
        assert_eq!(c[1].face, Face::default());
        assert!((hsl(color).0 - 4.5).abs() < 0.1);
    }

    #[test]
    fn re_encodes_the_wallpaper() {
        let _com = backdrop::ComScope::new();
        let t = Tmp::new("t-fondo").unwrap();
        let (a, b) = (t.0.join("a.jpg"), t.0.join("b.jpg"));
        pixels_to_jpeg(&[10, 200, 30, 255].repeat(64 * 32), 64, 32, &a).unwrap();
        to_jpeg(&a, &b, 16).unwrap();
        assert!(std::fs::read(&b).unwrap().starts_with(&[0xFF, 0xD8, 0xFF]));
        std::fs::write(&a, "no es una imagen").unwrap();
        assert!(to_jpeg(&a, &b, 16).is_err());
    }
}
