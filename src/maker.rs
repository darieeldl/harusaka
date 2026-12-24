//! Crear widgets desde Studio: dibujar un borrador, guardarlo y empaquetarlo.
//!
//! Studio edita el borrador (una carpeta con `widget.json` y `assets/`, como
//! la de cualquier widget) pero no dibuja ni escribe widgets: se lo pide a
//! tres procesos hijo de corta vida, que usan el mismo código que el
//! residente. Así lo que se ve al editar es lo que saldrá en el escritorio, y
//! solo se guarda lo que Harusaka puede cargar.
//!
//! - [`RENDER_FLAG`]: dibuja el borrador con datos de muestra. En la salida
//!   estándar, una línea de JSON (tamaño y dónde está cada pieza) y, detrás,
//!   el PNG.
//! - [`SAVE_FLAG`]: lo pone en la carpeta de widgets y avisa al residente.
//!   Solo widgets propios ([`OWN_PREFIX`]) y solo con sitios de internet que
//!   el usuario ya tiene (ver [`check_own`]).
//! - [`EXPORT_FLAG`]: hace el `.hwidget`, con su vista previa.

use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use windows::Win32::Foundation::{POINT, SIZE};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::w;

use crate::desk::{Face, Fade};
use crate::library;
use crate::package;
use crate::settings::Val;
use crate::time::TimeProvider;
use crate::view::{Gfx, View};
use crate::widget::{self, Node, Num, Provider, Seg, Style, Widget};

pub const RENDER_FLAG: &str = "--render";
pub const SAVE_FLAG: &str = "--save";
pub const EXPORT_FLAG: &str = "--export";

/// Los widgets hechos en Studio: `local.<nombre>-<al azar>`.
pub const OWN_PREFIX: &str = "local.";
/// El sitio de la pieza «Clima» de Studio.
const WEATHER_HOST: &str = "api.open-meteo.com";
/// Panel de la vista previa que va en el paquete: sin nada detrás que
/// desenfocar, un color liso.
const PREVIEW_PANEL: u32 = 0x16181D;
const PREVIEW_SCALE: f32 = 2.0;
/// Aumento, como mucho, del dibujo para Studio (editor × escala de pantalla).
const MAX_SCALE: f64 = 4.0;
/// Píxeles por lado del dibujo, como mucho: por encima, se baja el aumento.
const MAX_PIXELS: f32 = 4096.0;

/// Cómo dibujar un borrador.
#[derive(Default)]
struct Options {
    scale: f32,
    /// Alto a la medida del contenido, en vez del de `size`.
    fit: bool,
    /// Lo recorrido con la rueda, en DIP.
    scroll: f32,
    panel: Option<u32>,
    fade: Option<Fade>,
    /// Cristal claro (con `panel`, lo decide el color).
    light: bool,
}

impl Options {
    fn parse(v: &Value) -> Self {
        let color = |k: &str| {
            v.get(k)
                .and_then(Value::as_str)
                .and_then(crate::desk::parse_color)
        };
        if let Some(rgb) = color("accent") {
            crate::view::set_accent_rgb(rgb);
        }
        Self {
            scale: v
                .get("scale")
                .and_then(Value::as_f64)
                .filter(|s| s.is_finite())
                .map_or(1.0, |s| s.clamp(1.0, MAX_SCALE) as f32),
            fit: v.get("fit").and_then(Value::as_bool).unwrap_or(false),
            scroll: v
                .get("scroll")
                .and_then(Value::as_f64)
                .map_or(0.0, |s| s.clamp(0.0, 100_000.0) as f32),
            panel: color("panel"),
            fade: v.get("fade").and_then(Fade::parse),
            light: v["light"] == true,
        }
    }
}

/// Un borrador dibujado.
struct Drawn {
    w: f32,
    h: f32,
    /// El alto que pide el contenido.
    content: f32,
    /// Lo que se ha recorrido con la rueda, si la primera columna se recorre.
    scroll: f32,
    /// Algo se sale por la derecha.
    over: bool,
    /// Ruta de cada nodo en `ui` («», «0», «0.2»…) y su caja, en DIP.
    nodes: Vec<(String, [f32; 4])>,
    png: Vec<u8>,
}

// --- Los datos de muestra ------------------------------------------------------

/// La hora es la de verdad; lo demás, valores creíbles. Los datos de internet
/// no se piden: dibujar un borrador no se conecta a nada.
struct Sample<'a> {
    widget: &'a Widget,
    vals: Vec<Val>,
    times: Vec<Option<TimeProvider>>,
}

impl<'a> Sample<'a> {
    fn new(widget: &'a Widget) -> Self {
        let vals: Vec<Val> = widget.settings.iter().map(|s| s.default_val()).collect();
        let times = widget
            .sources
            .iter()
            .map(|s| {
                (s.provider == Provider::Time).then(|| {
                    let zone = s.zone.and_then(|z| vals[z].zone()).map(|z| z.id.clone());
                    let mut t = TimeProvider::new(s.every_ms, zone.as_deref());
                    t.update();
                    t
                })
            })
            .collect();
        Self {
            widget,
            vals,
            times,
        }
    }

    fn field(&self, src: usize, field: usize) -> String {
        if let Some(t) = &self.times[src] {
            return t.get(field).to_owned();
        }
        let s = &self.widget.sources[src];
        let text = match (s.provider, s.field_name(field)) {
            (Provider::System, "cpu") => "23",
            (Provider::System, "mem") => "58",
            (Provider::System, "mem_mb") => "9400",
            (Provider::System, "disk_free") => "41",
            (Provider::System, "battery") => "80",
            (Provider::System, "battery_min") => "190",
            (Provider::System, "net_down") => "840",
            (Provider::System, "net_up") => "65",
            (Provider::System, "plugged") => "1",
            (Provider::Media, "title") => crate::lang::t("Song title", "Título de la canción"),
            (Provider::Media, "artist") => crate::lang::t("Artist", "Artista"),
            (Provider::Media, "album") => crate::lang::t("Album", "Álbum"),
            (Provider::Media, "playing" | "active") => "1",
            // Los del widget «Clima», que casi todos los del tiempo copian.
            (Provider::HttpJson, "max") => "24",
            (Provider::HttpJson, "min") => "13",
            (Provider::HttpJson, "wind") => "14",
            (Provider::HttpJson, _) => {
                let f = &s.http.as_ref().expect("http-json sin url").fields[field];
                match f.map.first() {
                    Some((_, text)) => text,
                    None if f.percent => "62",
                    None => "21",
                }
            }
            _ => "0",
        };
        text.to_owned()
    }

    fn text(&self, tpl: &[Seg]) -> String {
        tpl.iter()
            .map(|seg| match seg {
                Seg::Lit(s) => s.clone(),
                Seg::Var { src, field } => self.field(*src, *field),
                Seg::Set { setting, field } => {
                    self.widget.settings[*setting].text(&self.vals[*setting], *field)
                }
            })
            .collect()
    }

    fn num(&self, n: Num) -> f32 {
        match n {
            Num::Const(v) => v,
            Num::Var { src, field } => self.field(src, field).trim().parse().unwrap_or(f32::NAN),
        }
    }

    /// Una gráfica con aspecto de gráfica, que acaba en el valor de muestra.
    fn wave(&self, v: f32, points: usize) -> impl Iterator<Item = f32> {
        (0..points).map(move |i| {
            let x = (points - 1 - i) as f32;
            v * (1.0 + 0.45 * (x * 0.55).sin() * (x * 0.21).cos())
        })
    }
}

// --- Dibujar ---------------------------------------------------------------------

fn fill(view: &mut View, gfx: &Gfx, widget: &Widget, s: &Sample, dir: &Path) -> Result<(), String> {
    let err = |e: windows::core::Error| e.to_string();
    let asset = |tpl: &[Seg]| {
        let p = s.text(tpl);
        widget::valid_asset(&p).then(|| dir.join(p))
    };
    for (i, node) in widget.nodes.iter().enumerate() {
        match node {
            Node::Column(_)
            | Node::Scroll { .. }
            | Node::Row(_)
            | Node::Grid { .. }
            | Node::Free { .. }
            | Node::Divider
            | Node::Input { .. }
            | Node::List { .. } => {}
            Node::Note { placeholder, h } => {
                view.set_note(gfx, i, "", placeholder, *h).map_err(err)?;
            }
            Node::Sparkline {
                src, field, points, ..
            } => {
                let v = s.num(Num::Var {
                    src: *src,
                    field: *field,
                });
                for p in s.wave(v, *points) {
                    view.push_point(i, p, *points);
                }
            }
            Node::Calendar { src } => {
                let part = |f| s.field(*src, f).parse::<u16>().unwrap_or(0);
                let (y, m, d) = (
                    part(crate::time::YEAR),
                    part(crate::time::MONTH) as u8,
                    part(crate::time::DAY) as u8,
                );
                view.set_calendar(i, Some((y, m, d)));
            }
            Node::Image { src, w, h, crop } => {
                view.set_image(gfx, i, asset(src).as_deref(), (*w, *h), *crop);
            }
            Node::Button { icon, size, .. } => {
                view.set_icon(gfx, i, asset(icon).as_deref(), *size);
                view.set_enabled(i, true);
            }
            Node::Text { tpl, style, .. } => {
                view.set_text(gfx, i, *style, &s.text(tpl)).map_err(err)?;
            }
            Node::Bar(n) => {
                view.set_value(i, s.num(*n));
            }
            Node::Ring { value, label } => {
                view.set_value(i, s.num(*value));
                if !label.is_empty() {
                    view.set_text(gfx, i, Style::Caption, &s.text(label))
                        .map_err(err)?;
                }
            }
        }
        let paint = &widget.paints[i];
        let ink = match paint.from {
            Some(from) => paint.eval(s.num(from)),
            None => paint.base,
        };
        view.set_ink(i, ink);
    }
    view.update(gfx, widget, &[], true).map_err(err)
}

/// La ruta de cada nodo dentro de `ui`, con el mismo índice que `nodes`.
fn paths(widget: &Widget) -> Vec<String> {
    let mut out = vec![String::new(); widget.nodes.len()];
    // Un hijo va siempre detrás de su padre en el vector.
    for (i, node) in widget.nodes.iter().enumerate() {
        if let Node::Column(kids)
        | Node::Scroll { kids, .. }
        | Node::Row(kids)
        | Node::Grid { kids, .. }
        | Node::Free { kids, .. } = node
        {
            for (n, &k) in kids.iter().enumerate() {
                out[k] = if out[i].is_empty() {
                    n.to_string()
                } else {
                    format!("{}.{n}", out[i])
                };
            }
        }
    }
    out
}

/// Dibuja el widget de la carpeta `dir` sin enseñar ninguna ventana.
fn draw(dir: &Path, opts: &Options) -> Result<Drawn, String> {
    let widget = library::read_widget(&dir.join("widget.json"))?;
    if !widget.on_desktop() {
        return Err(crate::lang::t(
            "search widgets can’t be edited here",
            "los buscadores no se pueden editar aquí",
        )
        .into());
    }
    let err = |e: windows::core::Error| e.to_string();
    let scale = opts.scale.min(MAX_PIXELS / widget.w.max(widget.h)).max(0.5);
    let gfx = Gfx::new(scale).map_err(err)?;
    let sample = Sample::new(&widget);
    let mut face = Face {
        light: opts.light,
        ..Face::default()
    };
    if let Some(rgb) = opts.panel {
        face.set_solid(rgb, opts.fade);
    }
    // El motor entrega lo que dibuja a una ventana con capas: una que nunca
    // se enseña.
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW,
            w!("STATIC"),
            None,
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            None,
            None,
        )
    }
    .map_err(err)?;
    let view_of = |h: f32| -> Result<View, String> {
        let size = SIZE {
            cx: (widget.w * scale).round() as i32,
            cy: (h * scale).round() as i32,
        };
        let mut v =
            View::new(&gfx, hwnd, &widget, size, POINT::default(), None, face).map_err(err)?;
        fill(&mut v, &gfx, &widget, &sample, dir)?;
        Ok(v)
    };
    let drawn = (|| {
        let mut h = widget.h;
        let mut view = view_of(h)?;
        let content = (view.content_height(&gfx, &widget) / scale)
            .ceil()
            .clamp(widget::MIN_SIZE as f32, widget::MAX_SIZE as f32);
        if opts.fit && content != h {
            h = content;
            view = view_of(h)?;
        }
        // El editor también se recorre con la rueda.
        let scroll = view
            .scroll_first(&gfx, &widget, opts.scroll * scale)
            .map_err(err)?;
        let size = view.size();
        Ok(Drawn {
            scroll: scroll / scale,
            w: widget.w,
            h,
            content,
            over: view.overflows(&gfx, &widget),
            nodes: paths(&widget)
                .into_iter()
                .zip(view.boxes().map(|b| b.map(|v| v / scale)))
                .collect(),
            png: encode(&view.pixels(), size.cx as u32, size.cy as u32)?,
        })
    })();
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
    drawn
}

/// PNG de unos píxeles BGRA premultiplicados.
fn encode(px: &[u32], w: u32, h: u32) -> Result<Vec<u8>, String> {
    let mut rgba = Vec::with_capacity(px.len() * 4);
    for p in px {
        let [b, g, r, a] = p.to_le_bytes();
        let ch = |c: u8| match a {
            0 => 0,
            a => ((u32::from(c) * 255 + u32::from(a) / 2) / u32::from(a)).min(255) as u8,
        };
        rgba.extend([ch(r), ch(g), ch(b), a]);
    }
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()
        .and_then(|mut e| e.write_image_data(&rgba))
        .map_err(|e| e.to_string())?;
    Ok(out)
}

/// `preview.png` para Studio y el catálogo.
fn preview(dir: &Path) -> Result<Vec<u8>, String> {
    let opts = Options {
        scroll: 0.0,
        scale: PREVIEW_SCALE,
        fit: false,
        panel: Some(PREVIEW_PANEL),
        fade: None,
        light: false,
    };
    draw(dir, &opts).map(|d| d.png)
}

// --- Guardar y empaquetar ----------------------------------------------------------

/// Por qué no se guardó.
#[derive(Debug, PartialEq)]
enum Refused {
    /// Se conecta a sitios que no tiene ningún widget instalado, y el usuario
    /// no lo ha permitido.
    Hosts(Vec<String>),
    Other(String),
}

impl From<String> for Refused {
    fn from(e: String) -> Self {
        Refused::Other(e)
    }
}

/// Solo se guarda sin más un widget propio, y con sitios de internet que ya
/// tiene algún widget instalado, o el del tiempo. Los demás, si `allow` (la
/// pregunta al usuario) dice que sí.
fn check_own(
    w: &Widget,
    installed: &[String],
    allow: impl FnOnce(&Widget, &[String]) -> bool,
) -> Result<(), Refused> {
    if !w.id.starts_with(OWN_PREFIX) {
        return Err(Refused::Other(crate::tr!(
            "“{}” isn’t a widget made in Studio",
            "«{}» no es un widget hecho en Studio",
            w.id
        )));
    }
    let new: Vec<String> = w
        .network
        .iter()
        .filter(|d| *d != WEATHER_HOST && !installed.contains(d))
        .cloned()
        .collect();
    if new.is_empty() || allow(w, &new) {
        Ok(())
    } else {
        Err(Refused::Hosts(new))
    }
}

/// Pregunta con una ventana de Windows, fuera de la página de Studio, si el
/// widget se puede conectar a `hosts`. Lo mismo que al instalar un paquete.
fn ask_hosts(w: &Widget, hosts: &[String]) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::*;
    let list = hosts.join("\n    ");
    let text = crate::tr!(
        "“{}” wants to connect to:\n\n    {list}\n\nAllow it only if you know what this site is. Its owner will see that your computer asks it for data.",
        "«{}» quiere conectarse a:\n\n    {list}\n\nPermítelo solo si sabes qué sitio es. Su dueño verá que tu equipo le pide datos.",
        w.name
    );
    package::message(&text, MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2) == IDYES
}

/// Los archivos de `assets/` que van con el widget, con su ruta de paquete.
/// Los que puso Studio (`img-…`) y ya no salen en el `widget.json`, no.
fn assets(dir: &Path, json: &str) -> Result<Vec<(String, PathBuf)>, String> {
    fn walk(dir: &Path, at: &str, out: &mut Vec<(String, PathBuf)>) -> Result<(), String> {
        let list = match std::fs::read_dir(dir) {
            Ok(l) => l,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(format!("{at}: {e}")),
        };
        for e in list {
            let e = e.map_err(|e| format!("{at}: {e}"))?;
            let name = format!("{at}/{}", e.file_name().to_string_lossy());
            let kind = e.file_type().map_err(|e| format!("{name}: {e}"))?;
            package::check_path(&name, kind.is_dir())?;
            if kind.is_dir() {
                walk(&e.path(), &name, out)?;
            } else if kind.is_file() {
                out.push((name, e.path()));
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(&dir.join("assets"), "assets", &mut out)?;
    out.retain(|(name, _)| !name.starts_with("assets/img-") || json.contains(name.as_str()));
    out.sort();
    Ok(out)
}

fn read_json(dir: &Path) -> Result<String, String> {
    std::fs::read_to_string(dir.join("widget.json")).map_err(|e| e.to_string())
}

/// Pone el borrador `dir` en `widgets`. Devuelve el nombre de su carpeta.
fn save(
    dir: &Path,
    widgets: &Path,
    allow: impl FnOnce(&Widget, &[String]) -> bool,
) -> Result<String, Refused> {
    let w = library::read_widget(&dir.join("widget.json"))?;
    let installed: Vec<String> = library::scan(widgets)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(_, w)| w.ok())
        .flat_map(|w| w.network)
        .collect();
    check_own(&w, &installed, allow)?;
    let json = read_json(dir)?;
    let png = preview(dir)?;
    let files = assets(dir, &json)?;
    let staged = package::stage(widgets, |dest| {
        let io = |e: std::io::Error| e.to_string();
        std::fs::create_dir_all(dest).map_err(io)?;
        std::fs::write(dest.join("widget.json"), &json).map_err(io)?;
        std::fs::write(dest.join("preview.png"), &png).map_err(io)?;
        for (name, from) in &files {
            let to = dest.join(name);
            if let Some(parent) = to.parent() {
                std::fs::create_dir_all(parent).map_err(io)?;
            }
            std::fs::copy(from, to).map_err(io)?;
        }
        library::read_widget(&dest.join("widget.json"))
    })?;
    let folder = staged.commit()?;
    Ok(folder
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned())
}

/// Hace el paquete del borrador `dir` en `file`, y lo comprueba como al
/// instalarlo antes de darlo por bueno.
pub fn export(dir: &Path, file: &Path) -> Result<(), String> {
    use zip::write::SimpleFileOptions;
    library::read_widget(&dir.join("widget.json"))?;
    let json = read_json(dir)?;
    let mut entries = vec![
        ("widget.json".to_owned(), json.clone().into_bytes()),
        ("preview.png".to_owned(), preview(dir)?),
    ];
    for (name, from) in assets(dir, &json)? {
        entries.push((name, std::fs::read(from).map_err(|e| e.to_string())?));
    }
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, bytes) in entries {
        zip.start_file(name, opts).map_err(|e| e.to_string())?;
        zip.write_all(&bytes).map_err(|e| e.to_string())?;
    }
    let bytes = zip.finish().map_err(|e| e.to_string())?.into_inner();
    // Primero, al lado: si algo falla, el archivo que hubiera no se toca.
    let part = file.with_extension("hwidget.tmp");
    // Una por llamada: compartir un escritorio hace varios paquetes.
    static TURN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let turn = TURN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let check = std::env::temp_dir().join(format!("harusaka-export-{}-{turn}", std::process::id()));
    let _ = std::fs::remove_dir_all(&check);
    let res = std::fs::write(&part, bytes)
        .map_err(|e| e.to_string())
        .and_then(|_| package::unpack(&part, &check))
        .and_then(|_| std::fs::rename(&part, file).map_err(|e| e.to_string()));
    let _ = std::fs::remove_dir_all(&check);
    if res.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    res
}

/// Un nombre de archivo a partir del nombre del widget.
fn file_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| if r#"\/:*?"<>|"#.contains(c) { '-' } else { c })
        .collect();
    let clean = clean.trim().trim_end_matches('.');
    if clean.is_empty() || widget::is_device_name(clean.split('.').next().unwrap_or("")) {
        return "widget.hwidget".into();
    }
    format!("{clean}.hwidget")
}

// --- Los procesos hijo ---------------------------------------------------------------

/// Proceso hijo `--render`, `--save` o `--export <carpeta> <opciones> [archivo]`.
/// Las opciones, en JSON (ver [`Options`]). El resultado va a la salida
/// estándar: `{"ok": true, …}` o `{"ok": false, "error": "…"}`.
pub fn run_here(flag: &str, dir: Option<PathBuf>, opts: Option<String>, file: Option<PathBuf>) {
    let opts: Value = opts
        .and_then(|o| serde_json::from_str(&o).ok())
        .unwrap_or(Value::Null);
    let mut png = Vec::new();
    let res = match dir {
        None => Err("--".to_owned()),
        Some(dir) => match flag {
            RENDER_FLAG => draw(&dir, &Options::parse(&opts)).map(|d| {
                png = d.png;
                let nodes: Vec<Value> = d
                    .nodes
                    .iter()
                    .map(|(path, b)| json!({ "path": path, "box": b }))
                    .collect();
                json!({ "ok": true, "w": d.w, "h": d.h, "content": d.content, "scroll": d.scroll, "over": d.over, "nodes": nodes })
            }),
            SAVE_FLAG => save_here(&dir, opts["ask"] == true),
            _ => export_here(&dir, file),
        },
    };
    let out = res.unwrap_or_else(|e| {
        // La carpeta del borrador no le dice nada a quien edita.
        json!({ "ok": false, "error": e.split_once(":\n").map_or(e.as_str(), |x| x.1) })
    });
    let ok = out["ok"] == true;
    let mut stdout = std::io::stdout();
    let _ = writeln!(stdout, "{out}");
    let _ = stdout.write_all(&png);
    let _ = stdout.flush();
    std::process::exit(if ok { 0 } else { 1 });
}

/// `ask`: si hay sitios de internet nuevos, preguntar. Si no, o si se dice que
/// no, el resultado los trae en `hosts`.
fn save_here(dir: &Path, ask: bool) -> Result<Value, String> {
    let widgets = library::default_dir()?;
    std::fs::create_dir_all(&widgets).map_err(|e| e.to_string())?;
    match save(dir, &widgets, |w, hosts| ask && ask_hosts(w, hosts)) {
        Ok(folder) => {
            package::notify_resident();
            Ok(json!({ "ok": true, "folder": folder }))
        }
        Err(Refused::Hosts(hosts)) => {
            let list = hosts.join(", ");
            let error = crate::tr!(
                "it needs your permission to connect to {list}",
                "necesita tu permiso para conectarse a {list}"
            );
            Ok(json!({ "ok": false, "error": error, "hosts": hosts }))
        }
        Err(Refused::Other(e)) => Err(e),
    }
}

fn export_here(dir: &Path, file: Option<PathBuf>) -> Result<Value, String> {
    let w = library::read_widget(&dir.join("widget.json"))?;
    let Some(file) = file.or_else(|| pick_target(&file_name(&w.name))) else {
        return Ok(json!({ "ok": true, "file": null }));
    };
    export(dir, &file)?;
    Ok(json!({ "ok": true, "file": file }))
}

/// Diálogo de Windows para guardar un `.hwidget`. `None` si se cancela.
fn pick_target(name: &str) -> Option<PathBuf> {
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::*;
    use windows::core::HSTRING;

    let _com = crate::backdrop::ComScope::new();
    unsafe {
        let dialog: IFileSaveDialog =
            CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let types = [COMDLG_FILTERSPEC {
            pszName: crate::lang::t(
                w!("Harusaka widgets (*.hwidget)"),
                w!("Widgets de Harusaka (*.hwidget)"),
            ),
            pszSpec: w!("*.hwidget"),
        }];
        dialog.SetFileTypes(&types).ok()?;
        dialog.SetDefaultExtension(w!("hwidget")).ok()?;
        dialog.SetFileName(&HSTRING::from(name)).ok()?;
        dialog
            .SetTitle(crate::lang::t(w!("Save widget"), w!("Guardar widget")))
            .ok()?;
        dialog.Show(None).ok()?;
        let item = dialog.GetResult().ok()?;
        let p = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        path.map(PathBuf::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Carpeta temporal propia de cada prueba, borrada al terminar.
    struct Tmp(PathBuf);
    impl Tmp {
        fn new(tag: &str) -> Self {
            let d =
                std::env::temp_dir().join(format!("harusaka-maker-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            Self(d)
        }
        /// Un borrador con esa interfaz.
        fn draft(&self, extra: &str, ui: &str) -> PathBuf {
            let dir = self.0.join("borrador");
            std::fs::create_dir_all(dir.join("assets")).unwrap();
            let json = format!(
                r#"{{"format":1,"id":"local.prueba-1a2b","name":"Prueba","version":"1.0.0",
                "size":{{"w":260,"h":300}},{extra}"ui":{ui}}}"#
            );
            std::fs::write(dir.join("widget.json"), json).unwrap();
            dir
        }
    }
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn examples() -> impl Iterator<Item = PathBuf> {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
        std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.is_dir() && !p.ends_with("search"))
    }

    const PNG: &[u8] = include_bytes!("../examples/music/assets/siguiente.png");

    /// Un fotograma puesto por el camino corto (`View::advance`) deja la
    /// ventana como repintarla entera, con algo encima de la imagen o sin él.
    #[test]
    fn frames_match_a_full_paint() {
        let t = Tmp::new("frames");
        let mut gif = Vec::new();
        let mut enc = png::Encoder::new(&mut gif, 4, 4);
        enc.set_color(png::ColorType::Rgba);
        enc.set_animated(2, 0).unwrap();
        enc.set_frame_delay(1, 10).unwrap();
        let mut w = enc.write_header().unwrap();
        for c in [[200, 30, 60, 255], [20, 90, 220, 128]] {
            w.write_image_data(&c.repeat(16)).unwrap();
        }
        w.finish().unwrap();
        crate::image::ANIMATE.store(true, std::sync::atomic::Ordering::Relaxed);
        for text_x in [150, 30] {
            let ui = format!(
                r#"{{"type":"free","children":[
                {{"type":"image","src":"assets/img-1.png","w":64,"h":64,"x":20,"y":20,"crop":{{"shape":"circle"}}}},
                {{"type":"text","value":"Hola","x":{text_x},"y":40}}]}}"#
            );
            let dir = t.draft("", &ui);
            std::fs::write(dir.join("assets/img-1.png"), &gif).unwrap();
            let widget = library::read_widget(&dir.join("widget.json")).unwrap();
            let gfx = Gfx::new(1.0).unwrap();
            let size = SIZE { cx: 260, cy: 300 };
            let hwnd = unsafe {
                let style = WS_EX_LAYERED | WS_EX_TOOLWINDOW;
                CreateWindowExW(
                    style,
                    w!("STATIC"),
                    None,
                    WS_POPUP,
                    0,
                    0,
                    1,
                    1,
                    None,
                    None,
                    None,
                    None,
                )
                .unwrap()
            };
            let at = POINT::default();
            let mut view = View::new(&gfx, hwnd, &widget, size, at, None, Face::default()).unwrap();
            fill(&mut view, &gfx, &widget, &Sample::new(&widget), &dir).unwrap();
            assert!(view.animated());
            let start = view.pixels();
            let mut now = 1000;
            for n in 0..5 {
                let mut changed = Vec::new();
                now = view.step(now, &mut changed).unwrap();
                view.advance(&gfx, &widget, &changed).unwrap();
                let quick = view.pixels();
                assert_eq!(quick != start, n % 2 == 1, "{n}");
                view.update(&gfx, &widget, &[], true).unwrap();
                for (a, b) in quick.iter().zip(view.pixels()) {
                    let near = |s: u32| ((a >> s) & 255).abs_diff((b >> s) & 255) <= 1;
                    assert!([0, 8, 16, 24].into_iter().all(near), "{a:08x} {b:08x}");
                }
            }
            drop(view);
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
    }

    /// En el panel claro cambia el texto, no los colores de una imagen.
    #[test]
    fn light_panel_keeps_images() {
        let t = Tmp::new("light");
        let ui = r#"{"type":"free","children":[
            {"type":"image","src":"assets/img-1.png","w":40,"h":40,"x":20,"y":20},
            {"type":"text","value":"MMMM","style":"display","x":20,"y":120}]}"#;
        let dir = t.draft("", ui);
        let mut foto = Vec::new();
        let mut enc = png::Encoder::new(&mut foto, 2, 2);
        enc.set_color(png::ColorType::Rgb);
        let mut w = enc.write_header().unwrap();
        w.write_image_data(&[200, 30, 60].repeat(4)).unwrap();
        drop(w);
        std::fs::write(dir.join("assets/img-1.png"), foto).unwrap();
        let look = |light, panel| {
            let opts = Options {
                scale: 1.0,
                light,
                panel,
                ..Options::default()
            };
            let d = draw(&dir, &opts).unwrap();
            let mut r = png::Decoder::new(std::io::Cursor::new(d.png))
                .read_info()
                .unwrap();
            let mut px = vec![0; r.output_buffer_size().unwrap()];
            r.next_frame(&mut px).unwrap();
            let at = |x: usize, y: usize| px[(y * 260 + x) * 4..][..3].to_vec();
            // Lo más claro y lo más oscuro de la zona del texto.
            let zone = (120..180).flat_map(|y| (20..200).map(move |x| (x, y)));
            let sums = zone.map(|(x, y)| at(x, y).iter().map(|&c| u32::from(c)).sum::<u32>());
            let sums: Vec<_> = sums.collect();
            (
                at(40, 40),
                *sums.iter().min().unwrap(),
                *sums.iter().max().unwrap(),
            )
        };
        let (dark, _, bright) = look(false, None);
        assert_eq!(dark, [200, 30, 60]);
        assert!(bright > 600, "texto claro: {bright}");
        for panel in [None, Some(0xF3EBDD)] {
            let (img, ink, _) = look(true, panel);
            assert_eq!(img, dark);
            assert!(ink < 200, "texto oscuro: {ink}");
        }
        // Un color claro basta: el texto lo decide él.
        assert!(look(false, Some(0xF3EBDD)).1 < 200);
    }

    #[test]
    fn draws_every_example() {
        for dir in examples() {
            let opts = Options {
                scale: 1.5,
                ..Options::default()
            };
            let d = draw(&dir, &opts).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
            assert!(!d.over, "{}", dir.display());
            assert_eq!(d.nodes[0].0, "");
            // Cada pieza cae dentro del panel y su ruta es la del JSON.
            let src = std::fs::read_to_string(dir.join("widget.json")).unwrap();
            let json: Value = serde_json::from_str(&src).unwrap();
            for (path, [x, y, w, h]) in &d.nodes {
                let node = path
                    .split('.')
                    .filter(|p| !p.is_empty())
                    .fold(&json["ui"], |n, i| {
                        &n["children"][i.parse::<usize>().unwrap()]
                    });
                assert!(node["type"].is_string(), "{}: {path}", dir.display());
                assert!(*x >= 0.0 && *y >= 0.0 && x + w <= d.w && y + h <= d.h);
            }
            let img = png::Decoder::new(Cursor::new(&d.png)).read_info().unwrap();
            assert_eq!(img.info().width, (d.w * 1.5).round() as u32);
        }
    }

    /// `free`: cada pieza en su sitio, y el texto encima de las imágenes.
    #[test]
    fn places_pieces_freely() {
        let t = Tmp::new("free");
        let opts = Options {
            scale: 1.0,
            panel: Some(0),
            ..Options::default()
        };
        let dir = |kids: &str| {
            let d = t.draft("", &format!(r#"{{"type":"free","children":[{kids}]}}"#));
            std::fs::create_dir_all(d.join("assets")).unwrap();
            let red = [0xFFFF_0000u32; 64 * 64];
            std::fs::write(d.join("assets/img-1.png"), encode(&red, 64, 64).unwrap()).unwrap();
            d
        };
        let ring = r#""type":"ring","value":50"#;
        let d = draw(
            &dir(&format!(
                r#"{{{ring}}},{{{ring},"x":"center","y":"center"}},{{{ring},"x":"end","y":"end"}},{{{ring},"x":7,"y":3}},{{"type":"bar","value":5,"x":20,"y":"end","w":50}}"#
            )),
            &opts,
        )
        .unwrap();
        let at = |i: usize| d.nodes[i].1;
        assert_eq!(at(1)[..2], [16.0, 16.0]);
        assert_eq!(
            at(2)[..2],
            [((d.w - 64.0) / 2.0).round(), ((d.h - 64.0) / 2.0).round()]
        );
        assert_eq!(at(3)[..2], [d.w - 80.0, d.h - 80.0]);
        assert_eq!(at(4)[..2], [7.0, 3.0]);
        assert_eq!((at(5)[0], at(5)[2]), (20.0, 50.0));
        assert!(!d.over);
        let out = draw(&dir(&format!(r#"{{{ring},"x":{}}}"#, d.w - 20.0)), &opts).unwrap();
        assert!(out.over);

        // Con el texto encima de la imagen se ven los dos.
        let img = r#"{"type":"image","src":"assets/img-1.png","w":64,"h":64,"x":0,"y":0}"#;
        let txt = r#"{"type":"text","value":"MM","style":"display","x":2,"y":0}"#;
        for kids in [format!("{img},{txt}"), format!("{txt},{img}")] {
            let d = draw(&dir(&kids), &opts).unwrap();
            let mut r = png::Decoder::new(Cursor::new(&d.png)).read_info().unwrap();
            let mut px = vec![0; r.output_buffer_size().unwrap()];
            r.next_frame(&mut px).unwrap();
            let has = |c: [u8; 3]| {
                px.chunks(4)
                    .any(|p| (0..3).all(|k| p[k].abs_diff(c[k]) < 16))
            };
            assert!(has([0xF3, 0xF3, 0xF3]) && has([0xFF, 0, 0]));
        }
        // Solo en la raíz, y con sitios que existan.
        for bad in [
            r#"{"type":"column","children":[{"type":"free","children":[]}]}"#,
            r#"{"type":"free","children":[{"type":"divider","x":"left"}]}"#,
            r#"{"type":"free","children":[{"type":"divider","y":-1}]}"#,
            r#"{"type":"free","children":[{"type":"divider","w":2}]}"#,
        ] {
            assert!(draw(&t.draft("", bad), &opts).is_err(), "{bad}");
        }
    }

    /// Lo que no cabe se recorre: el alto no crece, y lo que queda fuera no
    /// se dibuja en los márgenes.
    #[test]
    fn scrolls_what_does_not_fit() {
        let t = Tmp::new("scroll");
        let kids = [r#"{"type":"bar","value":100}"#; 40].join(",");
        let ui = |scroll: &str| format!(r#"{{"type":"column",{scroll}"children":[{kids}]}}"#);
        let at = |scroll: f32, dir: &Path| {
            let opts = Options {
                scale: 1.0,
                scroll,
                panel: Some(0),
                ..Options::default()
            };
            draw(dir, &opts).unwrap()
        };
        let dir = t.draft("", &ui(r#""scroll":true,"#));
        let (top, mid, end) = (at(0.0, &dir), at(25.0, &dir), at(1e6, &dir));
        assert_eq!((top.scroll, mid.scroll), (0.0, 25.0));
        assert_eq!(mid.nodes[1].1[1], top.nodes[1].1[1] - 25.0);
        // Hasta el final justo: la última pieza acaba en el margen.
        let last = end.nodes[40].1;
        assert!((last[1] + last[3] - (end.h - 16.0)).abs() <= 1.0);
        for d in [&mid, &end] {
            let mut r = png::Decoder::new(Cursor::new(&d.png)).read_info().unwrap();
            let mut px = vec![0; r.output_buffer_size().unwrap()];
            r.next_frame(&mut px).unwrap();
            let bright = |y: usize| {
                let row = &px[y * d.w as usize * 4..][..d.w as usize * 4];
                row[16 * 4..(d.w as usize - 16) * 4]
                    .chunks(4)
                    .any(|p| p[..3].iter().any(|&c| c > 0x60))
            };
            // Las dos primeras y las dos últimas filas son el borde.
            assert!((2..15).all(|y| !bright(y)));
            assert!((d.h as usize - 14..d.h as usize - 2).all(|y| !bright(y)));
            assert!((16..d.h as usize - 16).any(bright));
        }
        // Sin `scroll` no se mueve; con un número, dentro de otras piezas.
        assert_eq!(at(25.0, &t.draft("", &ui(""))).scroll, 0.0);
        let inner = ui(r#""scroll":60,"#);
        let d = at(
            0.0,
            &t.draft("", &format!(r#"{{"type":"column","children":[{inner}]}}"#)),
        );
        assert_eq!(d.nodes[1].1[3], 60.0);
        for bad in [
            ui(r#""scroll":3,"#),
            ui(r#""scroll":"a","#),
            format!(r#"{{"type":"row","children":[{inner}]}}"#),
            format!(
                r#"{{"type":"column","children":[{}]}}"#,
                ui(r#""scroll":true,"#)
            ),
            format!(r#"{{"type":"column","scroll":90,"children":[{inner}]}}"#),
            r#"{"type":"column","scroll":90,"children":[{"type":"note","h":80}]}"#.to_owned(),
        ] {
            assert!(
                widget::load(
                    &std::fs::read_to_string(t.draft("", &bad).join("widget.json")).unwrap()
                )
                .is_err()
            );
        }
    }

    #[test]
    fn fits_the_height_and_warns_when_too_wide() {
        let t = Tmp::new("fit");
        let fit = Options {
            scale: 1.0,
            fit: true,
            ..Options::default()
        };
        let one = t.draft(
            "",
            r#"{"type":"column","children":[{"type":"text","value":"a"}]}"#,
        );
        let h1 = draw(&one, &fit).unwrap().h;
        let two = t.draft(
            "",
            r#"{"type":"column","children":[{"type":"text","value":"a"},{"type":"text","value":"b"}]}"#,
        );
        let h2 = draw(&two, &fit).unwrap().h;
        assert!(h1 < h2 && h2 < 100.0, "{h1} {h2}");
        // Vacío: el tamaño mínimo, sin fallar.
        let none = t.draft("", r#"{"type":"column","children":[]}"#);
        assert_eq!(draw(&none, &fit).unwrap().h, widget::MIN_SIZE as f32);
        let ring = r#"{"type":"ring","value":50}"#;
        let wide = t.draft(
            "",
            &format!(r#"{{"type":"row","children":[{ring},{ring},{ring},{ring}]}}"#),
        );
        assert!(draw(&wide, &fit).unwrap().over);
    }

    #[test]
    fn sample_data() {
        let t = Tmp::new("sample");
        let dir = t.draft(
            r#""permissions":{"network":["a.com"]},"data":{"wx":{"provider":"http-json","url":"https://a.com/","fields":{"t":{"path":"t"},"s":{"path":"s","map":{"0":"Sol"}}}},"sys":{"provider":"system"}},"#,
            r#"{"type":"text","value":"{{wx.t}} {{wx.s}} {{sys.cpu}}"}"#,
        );
        let w = library::read_widget(&dir.join("widget.json")).unwrap();
        let Node::Text { tpl, .. } = &w.nodes[0] else {
            panic!()
        };
        assert_eq!(Sample::new(&w).text(tpl), "21 Sol 23");
    }

    #[test]
    fn saves_only_own_widgets() {
        let t = Tmp::new("save");
        let widgets = t.0.join("widgets");
        std::fs::create_dir_all(&widgets).unwrap();
        let ui = r#"{"type":"column","children":[{"type":"image","src":"assets/img-1.png","w":20,"h":20}]}"#;
        let dir = t.draft("", ui);
        for name in ["img-1.png", "img-2.png", "otra.png"] {
            std::fs::write(dir.join("assets").join(name), PNG).unwrap();
        }
        let folder = save(&dir, &widgets, |_, _| false).unwrap();
        assert_eq!(folder, "local.prueba-1a2b");
        let saved = widgets.join(&folder);
        assert!(saved.join("preview.png").is_file());
        assert!(saved.join("assets/img-1.png").is_file());
        // La imagen que se cambió por otra no se queda ocupando sitio.
        assert!(!saved.join("assets/img-2.png").exists());
        assert!(saved.join("assets/otra.png").is_file());
        // Otra vez, sobre lo guardado: en la misma carpeta.
        assert_eq!(save(&dir, &widgets, |_, _| false).unwrap(), folder);
        assert_eq!(std::fs::read_dir(&widgets).unwrap().count(), 1);

        // Uno roto no toca lo que había.
        t.draft("", r#"{"type":"nada"}"#);
        assert!(save(&dir, &widgets, |_, _| false).is_err());
        assert!(library::read_widget(&saved.join("widget.json")).is_ok());

        let w = |id: &str, net: &str| {
            widget::load(&format!(
                r#"{{"format":1,"id":"{id}","name":"P","version":"1.0.0","size":{{"w":60,"h":60}},
                "permissions":{{"network":[{net}]}},"ui":{{"type":"text","value":"a"}}}}"#
            ))
            .unwrap()
        };
        let have = ["b.com".to_owned()];
        assert!(check_own(&w("dev.harusaka.clock", ""), &have, |_, _| true).is_err());
        let known = w("local.a", r#""api.open-meteo.com","b.com""#);
        assert!(check_own(&known, &have, |_, _| panic!("no hay que preguntar")).is_ok());
        // Un sitio nuevo: solo si el usuario lo permite, y se le dice cuál.
        let new = w("local.a", r#""b.com","c.com""#);
        let asked = |_: &Widget, h: &[String]| h == ["c.com"];
        assert!(check_own(&new, &have, asked).is_ok());
        assert_eq!(
            check_own(&new, &have, |_, _| false),
            Err(Refused::Hosts(vec!["c.com".into()]))
        );
    }

    #[test]
    fn exports_a_package_that_installs() {
        let t = Tmp::new("export");
        let dir = t.draft(
            "",
            r#"{"type":"column","children":[{"type":"image","src":"assets/img-1.png","w":20,"h":20}]}"#,
        );
        std::fs::write(dir.join("assets/img-1.png"), PNG).unwrap();
        let file = t.0.join("Mi widget.hwidget");
        export(&dir, &file).unwrap();
        let w = package::unpack(&file, &t.0.join("fuera")).unwrap();
        assert_eq!(w.name, "Prueba");
        assert!(t.0.join("fuera/assets/img-1.png").is_file());

        assert_eq!(file_name("Mañanas: 1/2"), "Mañanas- 1-2.hwidget");
        assert_eq!(file_name("..."), "widget.hwidget");
        assert_eq!(file_name("con"), "widget.hwidget");
    }
}
