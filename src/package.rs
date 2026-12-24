//! Paquetes `.hwidget`: comprobarlos e instalarlos.
//!
//! Un paquete es un zip de terceros, así que lo lee el crate `zip` (una
//! biblioteca probada) y, encima, se aplica una lista blanca estricta: solo
//! `widget.json`, `preview.png` y archivos dentro de `assets/`, con nombres
//! sencillos, sin enlaces ni cifrado y con límites de número y de tamaño que
//! se cumplen al descomprimir, no solo según lo que declara el zip.
//!
//! Instalar es descomprimir en la carpeta de widgets. El proceso residente
//! sigue leyendo carpetas, así que no carga el zip nunca: la instalación la
//! hace un proceso hijo de corta vida (`harusaka.exe --install`, o abrir un
//! `.hwidget` con Harusaka), que al terminar pide al residente que recargue.

use std::collections::HashSet;
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use crate::library;
use crate::widget::{self, Widget};

/// Tamaño del paquete en disco, como máximo.
pub const MAX_PACKAGE_BYTES: u64 = 4 * 1024 * 1024;
/// Entradas del zip (archivos y carpetas), como máximo.
pub const MAX_ENTRIES: usize = 256;
/// `preview.png`, como máximo.
pub const MAX_PREVIEW_BYTES: u64 = 1024 * 1024;
/// Niveles de carpeta bajo `assets/`, y longitud de cada nombre.
const MAX_DEPTH: usize = 8;
const MAX_NAME: usize = 64;
const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

/// Un paquete ya comprobado y descomprimido en una carpeta provisional, a la
/// espera de confirmar. Si no se confirma, la carpeta se borra al soltarlo.
pub struct Staged {
    pub widget: Widget,
    staging: PathBuf,
    /// Carpeta donde quedará: la del mismo `id` si ya estaba instalado.
    target: PathBuf,
    /// Lo que se sustituye, si había algo que se pudo leer.
    pub previous: Option<Previous>,
    done: bool,
}

/// El widget instalado con el mismo `id` que el paquete.
#[derive(Debug, PartialEq)]
pub struct Previous {
    pub name: String,
    pub version: String,
    pub network: Vec<String>,
}

impl Staged {
    /// Una versión más nueva del mismo widget que no pide sitios de internet
    /// que el instalado no tuviera: se puede actualizar sin preguntar
    /// (`--install <archivo> --update`, desde Studio). Lo demás, siempre con
    /// la confirmación.
    pub fn is_plain_update(&self) -> bool {
        let Some(old) = &self.previous else {
            return false;
        };
        let newer = match (
            crate::catalog::version(&self.widget.version),
            crate::catalog::version(&old.version),
        ) {
            (Some(new), Some(old)) => new > old,
            _ => false,
        };
        newer && self.widget.network.iter().all(|d| old.network.contains(d))
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        if !self.done {
            let _ = std::fs::remove_dir_all(&self.staging);
        }
    }
}

/// Comprueba `pkg` y lo descomprime junto a `widgets` (en una carpeta
/// provisional fuera de ella, para que una recarga no lo vea a medias).
pub fn prepare(pkg: &Path, widgets: &Path) -> Result<Staged, String> {
    stage(widgets, |dest| unpack(pkg, dest))
}

/// Lo mismo con cualquier origen: `make` deja el widget en la carpeta
/// provisional que se le da y lo devuelve ya validado.
pub fn stage(
    widgets: &Path,
    make: impl FnOnce(&Path) -> Result<Widget, String>,
) -> Result<Staged, String> {
    let base = widgets.parent().unwrap_or(widgets).join("instalando");
    let staging = base.join(std::process::id().to_string());
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&base).map_err(|e| format!("{}: {e}", base.display()))?;
    let widget = match make(&staging) {
        Ok(w) => w,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(e);
        }
    };
    let (target, previous) = match find_installed(widgets, &widget.id) {
        Some((dir, prev)) => (dir, prev),
        None => (widgets.join(&widget.id), None),
    };
    Ok(Staged {
        widget,
        staging,
        target,
        previous,
        done: false,
    })
}

impl Staged {
    /// Pone el widget en su carpeta, sustituyendo la versión anterior. Si
    /// algo falla, la anterior se queda como estaba.
    pub fn commit(mut self) -> Result<PathBuf, String> {
        let err = |e: std::io::Error| format!("{}: {e}", self.target.display());
        let old = self.staging.with_extension("anterior");
        let _ = std::fs::remove_dir_all(&old);
        let had_old = self.target.exists();
        if had_old {
            std::fs::rename(&self.target, &old).map_err(err)?;
        }
        if let Err(e) = std::fs::rename(&self.staging, &self.target) {
            if had_old {
                let _ = std::fs::rename(&old, &self.target);
            }
            return Err(err(e));
        }
        self.done = true;
        let _ = std::fs::remove_dir_all(&old);
        Ok(self.target.clone())
    }
}

/// Carpeta de `widgets` que ya tiene un widget con este `id`, con su nombre
/// y versión. Los widgets que no se pueden leer no cuentan, salvo que su
/// carpeta se llame exactamente como el `id`.
pub fn find_installed(widgets: &Path, id: &str) -> Option<(PathBuf, Option<Previous>)> {
    let entries = std::fs::read_dir(widgets).ok()?;
    let mut same_name = None;
    for e in entries.filter_map(|e| e.ok()) {
        let dir = e.path();
        if !e.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        if let Ok(w) = library::read_widget(&dir.join("widget.json"))
            && w.id == id
        {
            let previous = Previous {
                name: w.name,
                version: w.version,
                network: w.network,
            };
            return Some((dir, Some(previous)));
        }
        if dir.file_name().is_some_and(|n| n == id) {
            same_name = Some((dir, None));
        }
    }
    same_name
}

/// Comprueba el paquete y lo descomprime en `dest`, que no debe existir.
/// Devuelve el widget ya validado como cualquier otro de la carpeta.
pub fn unpack(pkg: &Path, dest: &Path) -> Result<Widget, String> {
    let meta = std::fs::metadata(pkg).map_err(|e| e.to_string())?;
    if meta.len() > MAX_PACKAGE_BYTES {
        return Err(crate::tr!(
            "the package is over the {} MB limit",
            "el paquete supera el límite de {} MB",
            MAX_PACKAGE_BYTES / (1024 * 1024)
        ));
    }
    let file = File::open(pkg).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(file)
        .map_err(|e| crate::tr!("it isn’t a valid zip: {e}", "no es un zip válido: {e}"))?;
    if zip.len() > MAX_ENTRIES {
        return Err(crate::tr!(
            "the package has more than {MAX_ENTRIES} entries",
            "el paquete tiene más de {MAX_ENTRIES} entradas"
        ));
    }

    // Primera pasada, sin descomprimir: nombres, tipos y repetidos.
    let mut seen = HashSet::new();
    let mut files = Vec::new();
    for i in 0..zip.len() {
        let e = zip.by_index_raw(i).map_err(|e| e.to_string())?;
        let name = e
            .name()
            .map_err(|_| {
                crate::lang::t(
                    "a file name isn’t valid UTF-8",
                    "un nombre de archivo no es UTF-8 válido",
                )
                .to_owned()
            })?
            .into_owned();
        if e.encrypted() {
            return Err(crate::tr!(
                "{name}: encrypted files aren’t allowed",
                "{name}: no se admiten archivos cifrados"
            ));
        }
        if e.is_symlink() {
            return Err(crate::tr!(
                "{name}: links aren’t allowed",
                "{name}: no se admiten enlaces"
            ));
        }
        let is_dir = e.is_dir() || name.ends_with('\\');
        let parts = check_path(&name, is_dir)?;
        // Windows no distingue mayúsculas: «A.png» y «a.png» chocarían.
        if !seen.insert(parts.join("/").to_ascii_lowercase()) {
            return Err(crate::tr!("{name}: duplicated", "{name}: repetido"));
        }
        if !is_dir {
            files.push((i, parts));
        }
    }
    for required in ["widget.json", "preview.png"] {
        if !files.iter().any(|(_, p)| p == &[required]) {
            return Err(crate::tr!("{required} is missing", "falta {required}"));
        }
    }

    // Segunda pasada: descomprimir con los límites contados de verdad.
    std::fs::create_dir_all(dest).map_err(|e| e.to_string())?;
    let mut assets_left = widget::MAX_ASSETS_BYTES;
    for (i, parts) in &files {
        let limit = match parts[0].as_str() {
            "widget.json" => widget::MAX_JSON_BYTES,
            "preview.png" => MAX_PREVIEW_BYTES,
            _ => assets_left,
        };
        let path = parts.iter().fold(dest.to_path_buf(), |p, c| p.join(c));
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let entry = zip.by_index(*i).map_err(|e| e.to_string())?;
        let mut out = File::create_new(&path).map_err(|e| format!("{}: {e}", parts.join("/")))?;
        let mut first = [0u8; 8];
        let n = copy_limited(entry, &mut out, limit, &mut first)
            .map_err(|e| format!("{}: {e}", parts.join("/")))?;
        if parts[0] == "assets" {
            assets_left -= n;
        }
        if parts[0] == "preview.png" && first != PNG_SIGNATURE {
            return Err(crate::lang::t(
                "preview.png isn’t a PNG image",
                "preview.png no es una imagen PNG",
            )
            .into());
        }
    }

    library::read_widget(&dest.join("widget.json"))
        .map_err(|e| e.replace(&dest.display().to_string(), "paquete"))
}

/// Copia como mucho `limit` bytes; si hay más, es un error (no se confía en
/// el tamaño que declara el zip). Guarda los primeros bytes en `first`.
pub fn copy_limited(
    src: impl Read,
    dst: &mut impl Write,
    limit: u64,
    first: &mut [u8; 8],
) -> Result<u64, String> {
    let mut src = src.take(limit + 1);
    let mut buf = [0u8; 16 * 1024];
    let mut total = 0u64;
    loop {
        let n = src.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            return Ok(total);
        }
        if total < 8 {
            let k = (8 - total as usize).min(n);
            first[total as usize..total as usize + k].copy_from_slice(&buf[..k]);
        }
        total += n as u64;
        if total > limit {
            return Err(crate::tr!(
                "it’s over the {} KB limit",
                "supera el límite de {} KB",
                limit / 1024
            ));
        }
        dst.write_all(&buf[..n]).map_err(|e| e.to_string())?;
    }
}

/// Lista blanca de rutas: `widget.json`, `preview.png`, la carpeta
/// `assets/` y lo que haya dentro. Cada nombre, con letras, cifras, `.`,
/// `-` y `_`, sin empezar ni acabar en punto y sin nombres de dispositivo de
/// Windows. Así no hay `..`, rutas absolutas, unidades, `:` (flujos
/// alternativos de NTFS) ni sorpresas con nombres reservados.
pub fn check_path(name: &str, is_dir: bool) -> Result<Vec<String>, String> {
    let bad = |why: &str| Err(format!("{name}: {why}"));
    // `Compress-Archive` de Windows PowerShell 5.1 escribe `\` en vez de `/`.
    // Se acepta: después cada parte pasa por la lista blanca.
    let normal = name.replace('\\', "/");
    let trimmed = normal.strip_suffix('/').unwrap_or(&normal);
    if trimmed.is_empty() {
        return bad(crate::lang::t("invalid path", "ruta no válida"));
    }
    let parts: Vec<String> = trimmed.split('/').map(str::to_owned).collect();
    for p in &parts {
        let ok_chars = p
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
        let stem = p.split('.').next().unwrap_or("");
        if p.is_empty()
            || p.len() > MAX_NAME
            || !ok_chars
            || p.starts_with('.')
            || p.ends_with('.')
            || widget::is_device_name(stem)
        {
            return bad(crate::lang::t(
                "invalid name (use letters, digits, “.”, “-” and “_”)",
                "nombre no válido (usa letras, cifras, «.», «-» y «_»)",
            ));
        }
    }
    match (parts[0].as_str(), parts.len(), is_dir) {
        ("widget.json" | "preview.png", 1, false) => Ok(parts),
        ("assets", 1, true) => Ok(parts),
        ("assets", n, _) if n > 1 && n <= MAX_DEPTH + 1 => Ok(parts),
        ("assets", _, _) => bad(crate::lang::t(
            "too many folder levels",
            "demasiados niveles de carpetas",
        )),
        _ => bad(crate::lang::t(
            "only widget.json, preview.png and the assets/ folder are allowed",
            "solo se admiten widget.json, preview.png y la carpeta assets/",
        )),
    }
}

// --- Instalación con ventanas (en el proceso hijo) ---------------------------

/// Argumento del proceso hijo que instala un paquete.
pub const INSTALL_FLAG: &str = "--install";
/// Valida un paquete sin instalarlo, para el catálogo de «Widgets».
pub const CHECK_FLAG: &str = "--check";
/// Tras `--install <archivo>`: actualizar sin preguntar si no hay permisos nuevos.
pub const UPDATE_FLAG: &str = "--update";

/// Proceso hijo `--check <paquete>`: comprueba el paquete exactamente como al
/// instalarlo (descomprimiéndolo en una carpeta temporal propia, que borra al
/// acabar) y escribe el resultado en la salida estándar, en JSON. Sale con 0
/// si el paquete es válido y con 1 si no. No toca la carpeta de widgets.
pub fn check_here(pkg: Option<PathBuf>) {
    use std::io::Write;
    let res = match pkg {
        Some(pkg) => check(&pkg),
        None => {
            Err(crate::lang::t("the package path is missing", "falta la ruta del paquete").into())
        }
    };
    let ok = res.is_ok();
    let out = match res {
        Ok(v) => v,
        Err(e) => serde_json::json!({ "ok": false, "error": e }),
    };
    let mut stdout = std::io::stdout();
    let _ = writeln!(stdout, "{out}");
    let _ = stdout.flush();
    std::process::exit(if ok { 0 } else { 1 });
}

/// Lo que `--check` cuenta de un paquete válido.
fn check(pkg: &Path) -> Result<serde_json::Value, String> {
    let dest = std::env::temp_dir().join(format!("harusaka-check-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dest);
    let res = unpack(pkg, &dest).and_then(|_| {
        let src = std::fs::read_to_string(dest.join("widget.json")).map_err(|e| e.to_string())?;
        widget::catalog_texts(&src)
    });
    let _ = std::fs::remove_dir_all(&dest);
    let (w, translations) = res?;
    Ok(serde_json::json!({
        "ok": true,
        "id": w.id,
        "name": w.name,
        "version": w.version,
        "description": w.description,
        "author": w.author,
        "license": w.license,
        "homepage": w.homepage,
        "size": { "w": w.w, "h": w.h },
        "action": !w.on_desktop(),
        "network": w.network,
        "translations": translations,
    }))
}

/// Lanza el proceso hijo que instala (con el diálogo para elegir el archivo).
pub fn spawn_install() {
    use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    // El residente acaba de recibir el clic: cede al hijo el primer plano,
    // para que su diálogo no quede detrás de otras ventanas.
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }
    let _ = std::process::Command::new(exe).arg(INSTALL_FLAG).spawn();
}

/// Proceso hijo `--install [archivo]` (también al abrir un `.hwidget` con
/// Harusaka): elige el archivo si no viene, lo comprueba, pide confirmación,
/// lo instala y avisa al residente para que recargue (o lo arranca). Con
/// `update` (`--update`, de Studio al actualizar desde el catálogo), sin
/// confirmación si es una actualización sin permisos nuevos (ver
/// [`Staged::is_plain_update`]).
pub fn install_ui(path: Option<PathBuf>, update: bool) {
    use windows::Win32::UI::WindowsAndMessaging::*;
    let Some(pkg) = path.or_else(pick_file) else {
        return; // cancelado
    };
    match install_with_dialogs(&pkg, update) {
        Ok(Some(text)) => {
            message(&text, MB_ICONINFORMATION);
        }
        Ok(None) => {}
        Err(e) => {
            let file = pkg.file_name().unwrap_or_default().to_string_lossy();
            message(
                &crate::tr!(
                    "{file} couldn’t be installed:\n\n{e}",
                    "No se pudo instalar {file}:\n\n{e}"
                ),
                MB_ICONERROR,
            );
        }
    }
}

/// Instala `pkg` tras confirmarlo. Devuelve el aviso final, si hace falta
/// alguno (los widgets de escritorio se ven al aparecer; los de acción, no).
fn install_with_dialogs(pkg: &Path, update: bool) -> Result<Option<String>, String> {
    use windows::Win32::UI::WindowsAndMessaging::*;
    let widgets = library::default_dir()?;
    std::fs::create_dir_all(&widgets).map_err(|e| format!("{}:\n{e}", widgets.display()))?;
    let staged = prepare(pkg, &widgets)?;
    if update && staged.is_plain_update() {
        staged.commit()?;
        notify_resident();
        return Ok(None);
    }
    let w = &staged.widget;
    let replaces = match &staged.previous {
        Some(p) => crate::tr!(
            "\n\nIt replaces “{}” {}, already installed.",
            "\n\nSustituye a «{}» {}, ya instalado.",
            p.name,
            p.version
        ),
        None => String::new(),
    };
    // El crédito del autor, siempre visible; la descripción, si la hay.
    let by = w
        .author
        .as_ref()
        .map(|a| crate::tr!(", by {a}", ", de {a}"))
        .unwrap_or_default();
    let about = w
        .description
        .as_ref()
        .map(|d| format!("{d}\n\n"))
        .unwrap_or_default();
    let ask = crate::tr!(
        "Install “{}” {}{by}?\n\n{about}{}\n\n{}{replaces}",
        "¿Instalar «{}» {}{by}?\n\n{about}{}\n\n{}{replaces}",
        w.name,
        w.version,
        w.id,
        permissions_text(&w.network)
    );
    if message(&ask, MB_ICONQUESTION | MB_YESNO) != IDYES {
        return Ok(None);
    }
    let done = w.action.as_ref().map(|a| {
        crate::tr!(
            "“{}” installed. Open it with {}.",
            "«{}» instalado. Ábrelo con {}.",
            w.name,
            widget::hotkey_text(a.hotkey)
        )
    });
    staged.commit()?;
    notify_resident();
    Ok(done)
}

/// Lo que puede hacer el widget, para la confirmación. En el formato 1 el
/// único permiso es la red (`permissions.network`).
fn permissions_text(network: &[String]) -> String {
    const NO_CODE_EN: &str = "Widgets don’t run code";
    const NO_CODE: &str = "Los widgets no ejecutan código";
    if network.is_empty() {
        return crate::tr!(
            "{NO_CODE_EN}: they can’t access the network, your files or other programs.",
            "{NO_CODE}: no tienen acceso a la red, a tus archivos ni a otros programas."
        );
    }
    let list: Vec<String> = network.iter().map(|d| format!("  • {d}")).collect();
    crate::tr!(
        "This widget will request data over the internet (HTTPS) only from:\n{}\n\n{NO_CODE_EN} and can’t access your files or other programs.",
        "Este widget pedirá datos por internet (HTTPS) solo a:\n{}\n\n{NO_CODE} ni tienen acceso a tus archivos ni a otros programas.",
        list.join("\n")
    )
}

pub fn message(
    text: &str,
    flags: windows::Win32::UI::WindowsAndMessaging::MESSAGEBOX_STYLE,
) -> windows::Win32::UI::WindowsAndMessaging::MESSAGEBOX_RESULT {
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::core::*;
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(text),
            w!("Harusaka"),
            flags | MB_SETFOREGROUND,
        )
    }
}

/// Pide al residente que recargue los widgets; si no está en marcha, lo
/// arranca con la carpeta de siempre.
pub fn notify_resident() {
    use windows::Win32::Foundation::*;
    use windows::Win32::UI::WindowsAndMessaging::*;
    unsafe {
        if let Ok(host) = FindWindowW(crate::HOST_CLASS, None)
            && PostMessageW(Some(host), crate::RELOAD_MSG, WPARAM(0), LPARAM(0)).is_ok()
        {
            return;
        }
    }
    // Harusaka se queda en marcha: si heredara la salida de este proceso, quien
    // la está leyendo (Studio) esperaría para siempre.
    use std::os::windows::io::AsRawHandle;
    unsafe {
        let _ = SetHandleInformation(
            HANDLE(std::io::stdout().as_raw_handle()),
            HANDLE_FLAG_INHERIT.0,
            HANDLE_FLAGS(0),
        );
    }
    if let Ok(exe) = std::env::current_exe() {
        use std::process::Stdio;
        let _ = std::process::Command::new(exe)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
}

/// Diálogo estándar de Windows para elegir un `.hwidget`. `None` si se
/// cancela o falla.
fn pick_file() -> Option<PathBuf> {
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::*;
    use windows::core::*;

    let _com = crate::backdrop::ComScope::new();
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let types = [COMDLG_FILTERSPEC {
            pszName: crate::lang::t(
                w!("Harusaka widgets (*.hwidget)"),
                w!("Widgets de Harusaka (*.hwidget)"),
            ),
            pszSpec: w!("*.hwidget"),
        }];
        dialog.SetFileTypes(&types).ok()?;
        dialog
            .SetTitle(crate::lang::t(w!("Install widget"), w!("Instalar widget")))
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
    use zip::write::SimpleFileOptions;

    #[test]
    fn confirmation_lists_domains() {
        assert!(permissions_text(&[]).contains("no tienen acceso a la red"));
        let t = permissions_text(&["api.open-meteo.com".into(), "*.ejemplo.org".into()]);
        assert!(t.contains("• api.open-meteo.com\n  • *.ejemplo.org"), "{t}");
        assert!(!t.contains("acceso a la red"));
    }

    const CLOCK: &str = include_str!("../examples/clock/widget.json");
    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nresto";

    /// Carpeta temporal propia de cada prueba, borrada al terminar.
    struct Tmp(PathBuf);
    impl Tmp {
        fn new(tag: &str) -> Self {
            let d = std::env::temp_dir().join(format!("harusaka-pkg-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            Self(d)
        }
    }
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Nombre y contenido de una entrada de zip de prueba.
    type Entry<'a> = (&'a str, &'a [u8]);

    /// Escribe un zip con estas entradas (las que acaban en `/` son carpetas).
    fn make(path: &Path, entries: &[Entry]) {
        let mut z = zip::ZipWriter::new(File::create(path).unwrap());
        let opt = SimpleFileOptions::default();
        for (name, data) in entries {
            if name.ends_with('/') {
                z.add_directory(*name, opt).unwrap();
            } else {
                z.start_file(*name, opt).unwrap();
                z.write_all(data).unwrap();
            }
        }
        z.finish().unwrap();
    }

    fn good<'a>() -> Vec<Entry<'a>> {
        vec![
            ("widget.json", CLOCK.as_bytes()),
            ("preview.png", PNG),
            ("assets/", b""),
            ("assets/img/fondo.png", b"datos"),
        ]
    }

    #[test]
    fn unpacks_a_good_package() {
        let t = Tmp::new("good");
        let pkg = t.0.join("reloj.hwidget");
        make(&pkg, &good());
        let dest = t.0.join("dest");
        let w = unpack(&pkg, &dest).unwrap();
        assert_eq!(w.id, "dev.harusaka.clock");
        assert_eq!(
            std::fs::read(dest.join("assets/img/fondo.png")).unwrap(),
            b"datos"
        );
        assert!(dest.join("preview.png").is_file());
    }

    #[test]
    fn rejects_bad_packages() {
        let t = Tmp::new("bad");
        let big = vec![0u8; (widget::MAX_ASSETS_BYTES + 1) as usize];
        let cases: Vec<(Vec<Entry>, &str)> = vec![
            (vec![("preview.png", PNG)], "falta widget.json"),
            (vec![("widget.json", CLOCK.as_bytes())], "falta preview.png"),
            (
                vec![
                    ("widget.json", CLOCK.as_bytes()),
                    ("preview.png", b"no es png"),
                ],
                "PNG",
            ),
            ([good(), vec![("../fuera.txt", b"x")]].concat(), "no válido"),
            (
                [good(), vec![("assets/../../fuera.txt", b"x")]].concat(),
                "no válido",
            ),
            ([good(), vec![("/abs.txt", b"x")]].concat(), "no válido"),
            ([good(), vec![("C:/x.txt", b"x")]].concat(), "no válido"),
            (
                [good(), vec![("assets/a.png:flujo", b"x")]].concat(),
                "no válido",
            ),
            (
                [good(), vec![("assets/con.png", b"x")]].concat(),
                "no válido",
            ),
            (
                [good(), vec![("assets/.oculto", b"x")]].concat(),
                "no válido",
            ),
            (
                [good(), vec![("script.ps1", b"x")]].concat(),
                "solo se admiten",
            ),
            (
                [good(), vec![("assets/img/FONDO.png", b"x")]].concat(),
                "repetido",
            ),
            (
                [good(), vec![("assets/grande.bin", big.as_slice())]].concat(),
                "límite",
            ),
        ];
        for (k, (entries, why)) in cases.iter().enumerate() {
            let pkg = t.0.join(format!("p{k}.hwidget"));
            make(&pkg, entries);
            let dest = t.0.join(format!("d{k}"));
            let err = unpack(&pkg, &dest).err().unwrap_or_default();
            assert!(err.contains(why), "caso {k} ({why}): {err:?}");
        }
        // Un archivo que no es zip.
        let fake = t.0.join("falso.hwidget");
        std::fs::write(&fake, b"hola").unwrap();
        assert!(unpack(&fake, &t.0.join("df")).unwrap_err().contains("zip"));
    }

    /// Una bomba zip: poco en disco, mucho al descomprimir. El límite se
    /// cuenta al leer, así que se corta sin escribir de más.
    #[test]
    fn stops_zip_bombs() {
        let t = Tmp::new("bomb");
        let pkg = t.0.join("bomba.hwidget");
        let zeros = vec![0u8; 64 * 1024 * 1024];
        let mut z = zip::ZipWriter::new(File::create(&pkg).unwrap());
        let opt = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        z.start_file("widget.json", opt).unwrap();
        z.write_all(CLOCK.as_bytes()).unwrap();
        z.start_file("preview.png", opt).unwrap();
        z.write_all(PNG).unwrap();
        z.start_file("assets/ceros.bin", opt).unwrap();
        z.write_all(&zeros).unwrap();
        z.finish().unwrap();
        assert!(std::fs::metadata(&pkg).unwrap().len() < MAX_PACKAGE_BYTES);
        let dest = t.0.join("d");
        assert!(unpack(&pkg, &dest).unwrap_err().contains("límite"));
        let written = std::fs::metadata(dest.join("assets/ceros.bin")).map_or(0, |m| m.len());
        assert!(written <= widget::MAX_ASSETS_BYTES, "{written}");
    }

    /// `--check` cuenta lo mismo que validaría la instalación y no deja nada.
    #[test]
    fn check_reports_without_installing() {
        let t = Tmp::new("check");
        let pkg = t.0.join("reloj.hwidget");
        make(&pkg, &good());
        let v = check(&pkg).unwrap();
        assert_eq!(v["ok"], true);
        assert_eq!(v["id"], "dev.harusaka.clock");
        assert_eq!(v["author"], "Harusaka");
        assert_eq!(v["network"], serde_json::json!([]));

        let broken = CLOCK.replacen("\"surface\": \"glass\",", "\"surface\": \"glass\"", 1);
        make(
            &pkg,
            &[("widget.json", broken.as_bytes()), ("preview.png", PNG)],
        );
        let e = check(&pkg).unwrap_err();
        assert!(e.contains("línea ") && e.contains("\",\""), "{e}");
        make(
            &pkg,
            &[("widget.json", CLOCK.as_bytes()), ("otro.exe", b"MZ")],
        );
        assert!(check(&pkg).is_err());

        let leftovers = std::fs::read_dir(std::env::temp_dir())
            .unwrap()
            .filter_map(|e| e.ok())
            .any(|e| {
                e.file_name().to_string_lossy() == format!("harusaka-check-{}", std::process::id())
            });
        assert!(!leftovers);
    }

    #[test]
    fn installs_and_replaces_by_id() {
        let t = Tmp::new("install");
        let widgets = t.0.join("widgets");
        // Ya hay un reloj con el mismo id en una carpeta con otro nombre.
        std::fs::create_dir_all(widgets.join("clock")).unwrap();
        std::fs::write(widgets.join("clock/widget.json"), CLOCK).unwrap();
        let pkg = t.0.join("reloj.hwidget");
        let newer = CLOCK.replace("\"1.1.0\"", "\"1.1.1\"");
        make(
            &pkg,
            &[("widget.json", newer.as_bytes()), ("preview.png", PNG)],
        );

        let staged = prepare(&pkg, &widgets).unwrap();
        let previous = staged.previous.as_ref().unwrap();
        assert_eq!(
            (previous.name.as_str(), previous.version.as_str()),
            ("Reloj", "1.1.0")
        );
        assert!(staged.is_plain_update(), "más nueva y sin permisos nuevos");
        let dir = staged.commit().unwrap();
        assert_eq!(dir, widgets.join("clock"));
        let w = library::read_widget(&dir.join("widget.json")).unwrap();
        assert_eq!(w.version, "1.1.1");
        // No quedan carpetas provisionales.
        let left: Vec<_> = std::fs::read_dir(t.0.join("instalando")).unwrap().collect();
        assert!(left.is_empty());

        // Uno nuevo va a una carpeta con su id; si no se confirma, no queda nada.
        let other = CLOCK.replace("dev.harusaka.clock", "dev.autor.otro");
        make(
            &pkg,
            &[("widget.json", other.as_bytes()), ("preview.png", PNG)],
        );
        drop(prepare(&pkg, &widgets).unwrap());
        assert!(!widgets.join("dev.autor.otro").exists());
        let dir = prepare(&pkg, &widgets).unwrap().commit().unwrap();
        assert_eq!(dir, widgets.join("dev.autor.otro"));
    }

    /// Actualizar sin preguntar solo con una versión más nueva y sin sitios
    /// de internet nuevos.
    #[test]
    fn plain_updates() {
        let t = Tmp::new("plain");
        let widgets = t.0.join("widgets");
        std::fs::create_dir_all(widgets.join("clock")).unwrap();
        std::fs::write(widgets.join("clock/widget.json"), CLOCK).unwrap();
        let pkg = t.0.join("reloj.hwidget");
        let plain = |json: &str| {
            make(
                &pkg,
                &[("widget.json", json.as_bytes()), ("preview.png", PNG)],
            );
            prepare(&pkg, &widgets).unwrap().is_plain_update()
        };
        let net = |json: &str| {
            json.replacen(
                "{",
                "{ \"permissions\": { \"network\": [\"api.example.com\"] },",
                1,
            )
        };
        assert!(!plain(CLOCK), "la misma versión");
        assert!(
            !plain(&CLOCK.replace("\"1.1.0\"", "\"1.0.0\"")),
            "una más vieja"
        );
        let newer = CLOCK.replace("\"1.1.0\"", "\"1.2.0\"");
        assert!(plain(&newer));
        assert!(!plain(&net(&newer)), "pide un sitio nuevo");
        // Si el instalado ya lo tenía, no es nuevo.
        std::fs::write(widgets.join("clock/widget.json"), net(CLOCK)).unwrap();
        assert!(plain(&net(&newer)));
        // Un widget que no estaba instalado siempre pregunta.
        assert!(!plain(
            &newer.replace("dev.harusaka.clock", "dev.autor.otro")
        ));
    }

    #[test]
    fn paths() {
        assert!(check_path("widget.json", false).is_ok());
        assert!(check_path("assets/", true).is_ok());
        assert!(check_path("assets/a/b/c.png", false).is_ok());
        // Con `\`, como escribe Compress-Archive en PowerShell 5.1.
        assert_eq!(
            check_path("assets\\img\\a.png", false).unwrap(),
            ["assets", "img", "a.png"]
        );
        assert!(check_path("assets\\..\\x.png", false).is_err());
        assert!(check_path("assets/lpt1.txt", false).is_err());
        assert!(check_path("assets/espacio .png", false).is_err());
        assert!(check_path("preview.png/", true).is_err());
        let deep = format!("assets/{}x.png", "d/".repeat(MAX_DEPTH));
        assert!(check_path(&deep, false).is_err());
    }
}
