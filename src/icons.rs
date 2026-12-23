//! Iconos de las aplicaciones para el buscador, sin cargar nada caro en el
//! proceso residente.
//!
//! Sacar el icono de una aplicación carga el Shell (y, para las de la Store,
//! su repositorio), y pintar bitmaps con Direct2D por software cuesta
//! ~1,7 MB. Por eso:
//!
//! - El proceso hijo `--list-apps` extrae los iconos, después de entregar la
//!   lista y con prioridad de segundo plano, y los guarda en una caché en
//!   `%LOCALAPPDATA%\Harusaka\iconos-<px>.bin`. Solo la rehace si falta o
//!   sobra alguna aplicación, si un programa cambió después de crearla (su
//!   `.exe` o su acceso directo: al actualizarse puede traer otro icono) o si
//!   tiene más de una semana (las de la Store, que no tienen archivo propio).
//! - El residente abre la caché al mostrar el buscador, lee solo los iconos
//!   de las filas que se ven (unos 2 KB cada uno a 24 px) y los compone a mano
//!   en la DIB, como el fondo de los paneles glass.
//!
//! Formato (propio, pero se lee con límites igual que si no lo fuera):
//! `HIC1`, tamaño en píxeles (u32), número de iconos (u32) y, por icono, la
//! longitud del destino (u16), el destino en UTF-8 y `px × px` píxeles BGRA
//! premultiplicados (u32, little endian), de arriba abajo.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

const MAGIC: &[u8; 4] = b"HIC1";
/// Tamaño del icono en DIP; el residente pide `ICON_DIP × escala` píxeles.
pub const ICON_DIP: f32 = 24.0;
/// El de la cuadrícula del buscador (ver `search::Look`).
pub const GRID_ICON_DIP: f32 = 40.0;
/// Tamaños admitidos, en píxeles (24 DIP van de 24 a 72 entre 100 y 300 %, y
/// 40, de 40 a 120).
const MIN_PX: u32 = 8;
const MAX_PX: u32 = 128;
const MAX_ICONS: u32 = 4000;
const MAX_TARGET: usize = 2048;
/// Pasado este tiempo la caché se rehace entera (una app puede cambiar de
/// icono al actualizarse sin cambiar de destino).
const MAX_AGE: Duration = Duration::from_secs(7 * 24 * 3600);

pub fn cache_path(px: u32) -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    Some(
        PathBuf::from(base)
            .join("Harusaka")
            .join(format!("iconos-{px}.bin")),
    )
}

/// Una caché abierta: el índice en memoria y los píxeles en disco.
pub struct Cache {
    file: BufReader<File>,
    px: u32,
    index: HashMap<String, u64>,
}

impl Cache {
    /// Abre la caché de `px` píxeles, o `None` si no existe o no es válida.
    pub fn open(px: u32) -> Option<Self> {
        Self::open_at(&cache_path(px)?, px)
    }

    fn open_at(path: &Path, px: u32) -> Option<Self> {
        if !(MIN_PX..=MAX_PX).contains(&px) {
            return None;
        }
        let file = File::open(path).ok()?;
        let file_len = file.metadata().ok()?.len();
        let mut file = BufReader::new(file);
        let mut head = [0u8; 12];
        file.read_exact(&mut head).ok()?;
        let size = u32::from_le_bytes(head[4..8].try_into().ok()?);
        let count = u32::from_le_bytes(head[8..12].try_into().ok()?);
        if &head[..4] != MAGIC || size != px || count > MAX_ICONS {
            return None;
        }
        let bytes = u64::from(px) * u64::from(px) * 4;
        let mut pos = 12u64;
        let mut index = HashMap::with_capacity(count as usize);
        for _ in 0..count {
            let mut len = [0u8; 2];
            file.read_exact(&mut len).ok()?;
            let len = usize::from(u16::from_le_bytes(len));
            if len == 0 || len > MAX_TARGET {
                return None;
            }
            let mut target = vec![0u8; len];
            file.read_exact(&mut target).ok()?;
            pos += 2 + len as u64;
            index.insert(String::from_utf8(target).ok()?, pos);
            pos += bytes;
            if pos > file_len {
                return None; // cortado
            }
            file.seek_relative(bytes as i64).ok()?;
        }
        if pos != file_len {
            return None;
        }
        Some(Self { file, px, index })
    }

    /// Píxeles del icono de `target`, si está.
    pub fn read(&mut self, target: &str) -> Option<Vec<u32>> {
        let pos = *self.index.get(target)?;
        let n = (self.px * self.px) as usize;
        let mut raw = vec![0u8; n * 4];
        self.file.seek(SeekFrom::Start(pos)).ok()?;
        self.file.read_exact(&mut raw).ok()?;
        Some(
            raw.as_chunks::<4>()
                .0
                .iter()
                .map(|c| u32::from_le_bytes(*c))
                .collect(),
        )
    }
}

/// Compone `icon` (BGRA premultiplicado, `px × px`) sobre `dst` en `(x, y)`.
/// `dst` es la DIB de la ventana, de `width × height` píxeles.
pub fn blend(dst: &mut [u32], width: usize, x: i32, y: i32, icon: &[u32], px: usize) {
    let height = dst.len() / width.max(1);
    for row in 0..px {
        let ty = y + row as i32;
        if ty < 0 || ty as usize >= height {
            continue;
        }
        for col in 0..px {
            let tx = x + col as i32;
            if tx < 0 || tx as usize >= width {
                continue;
            }
            let s = icon[row * px + col];
            let a = s >> 24;
            if a == 0 {
                continue;
            }
            let d = &mut dst[ty as usize * width + tx as usize];
            if a == 255 {
                *d = s;
                continue;
            }
            let inv = 255 - a;
            let mut out = 0u32;
            for shift in [0, 8, 16, 24] {
                let sc = (s >> shift) & 0xFF;
                let dc = (*d >> shift) & 0xFF;
                let c = (sc + (dc * inv + 127) / 255).min(255);
                out |= c << shift;
            }
            *d = out;
        }
    }
}

/// Deja los píxeles en BGRA premultiplicado. Los iconos antiguos vienen sin
/// canal alfa (todo a 0): se toman opacos. Si algún color supera a su alfa,
/// no estaban premultiplicados y se premultiplican.
fn normalize(px: &mut [u32]) {
    if px.iter().all(|p| p >> 24 == 0) {
        for p in px.iter_mut() {
            *p |= 0xFF00_0000;
        }
        return;
    }
    let straight = px.iter().any(|p| {
        let a = p >> 24;
        [0, 8, 16].iter().any(|s| (p >> s) & 0xFF > a)
    });
    if straight {
        for p in px.iter_mut() {
            let a = *p >> 24;
            let mut out = a << 24;
            for s in [0, 8, 16] {
                out |= ((((*p >> s) & 0xFF) * a + 127) / 255) << s;
            }
            *p = out;
        }
    }
}

// --- En el proceso hijo ---------------------------------------------------

/// Pone al día la caché de `px` píxeles con las aplicaciones de `apps`
/// (nombre, destino, elemento del Shell). Va después de entregar la lista:
/// nadie la espera, así que baja la prioridad del proceso. `true` si
/// escribió una caché nueva.
pub fn refresh(apps: &[(String, String, windows::Win32::UI::Shell::IShellItem)], px: u32) -> bool {
    use windows::Win32::System::Threading::{
        GetCurrentProcess, PROCESS_MODE_BACKGROUND_BEGIN, SetPriorityClass,
    };
    if !(MIN_PX..=MAX_PX).contains(&px) {
        return false;
    }
    let Some(path) = cache_path(px) else {
        return false;
    };
    let made = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
    let fresh = made.is_some_and(|t| t.elapsed().is_ok_and(|e| e < MAX_AGE));
    let mut old = if fresh {
        Cache::open_at(&path, px)
    } else {
        None
    };
    let targets: HashSet<&str> = apps.iter().map(|(_, t, _)| t.as_str()).collect();
    let changed = made.map(|t| changed_since(&targets, t)).unwrap_or_default();
    if let Some(c) = &old
        && changed.is_empty()
        && c.index.len() == targets.len()
        && targets.iter().all(|t| c.index.contains_key(*t))
    {
        return false; // ya están todas, y al día
    }
    unsafe {
        let _ = SetPriorityClass(GetCurrentProcess(), PROCESS_MODE_BACKGROUND_BEGIN);
    }
    let mut entries: Vec<(&str, Vec<u32>)> = Vec::new();
    let mut seen = HashSet::new();
    for (_, target, item) in apps {
        if target.len() > MAX_TARGET || !seen.insert(target.as_str()) {
            continue;
        }
        let pixels = old
            .as_mut()
            .filter(|_| !changed.contains(target.as_str()))
            .and_then(|c| c.read(target))
            .or_else(|| unsafe { extract(item, px) });
        if let Some(p) = pixels {
            entries.push((target, p));
        }
    }
    drop(old);
    write(&path, px, &entries).is_ok()
}

/// Los destinos que son un archivo (un `.exe` o un acceso directo) y
/// cambiaron después de `since`: al actualizarse, un programa puede traer otro
/// icono con la misma ruta. Los de la Store (un identificador, no una ruta)
/// nunca están aquí.
fn changed_since<'a>(targets: &HashSet<&'a str>, since: std::time::SystemTime) -> HashSet<&'a str> {
    targets
        .iter()
        .copied()
        .filter(|t| Path::new(t).is_absolute())
        .filter(|t| {
            std::fs::metadata(t)
                .and_then(|m| m.modified())
                .is_ok_and(|m| m > since)
        })
        .collect()
}

fn write(path: &Path, px: u32, entries: &[(&str, Vec<u32>)]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // Se escribe aparte y se cambia de nombre: quien la lea a la vez ve la
    // anterior o la nueva, nunca una a medias.
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    {
        let mut f = BufWriter::new(File::create(&tmp)?);
        f.write_all(MAGIC)?;
        f.write_all(&px.to_le_bytes())?;
        f.write_all(&(entries.len() as u32).to_le_bytes())?;
        for (target, pixels) in entries {
            f.write_all(&(target.len() as u16).to_le_bytes())?;
            f.write_all(target.as_bytes())?;
            for p in pixels {
                f.write_all(&p.to_le_bytes())?;
            }
        }
        f.flush()?;
    }
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// Icono de un elemento del Shell a `px × px`, en BGRA premultiplicado.
unsafe fn extract(item: &windows::Win32::UI::Shell::IShellItem, px: u32) -> Option<Vec<u32>> {
    use windows::Win32::Foundation::SIZE;
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::UI::Shell::{IShellItemImageFactory, SIIGBF_ICONONLY};
    use windows::core::Interface;
    unsafe {
        let factory: IShellItemImageFactory = item.cast().ok()?;
        let side = px as i32;
        let hbm = factory
            .GetImage(SIZE { cx: side, cy: side }, SIIGBF_ICONONLY)
            .ok()?;
        let mut bm = BITMAP::default();
        let got = GetObjectW(
            hbm.into(),
            size_of::<BITMAP>() as i32,
            Some((&mut bm as *mut BITMAP).cast()),
        );
        let mut pixels = vec![0u32; (px * px) as usize];
        let mut ok = got != 0 && bm.bmWidth == side && bm.bmHeight.abs() == side;
        if ok {
            let mut bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: side,
                    biHeight: -side, // de arriba abajo
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let dc = GetDC(None);
            let lines = GetDIBits(
                dc,
                hbm,
                0,
                px,
                Some(pixels.as_mut_ptr().cast()),
                &mut bmi,
                DIB_RGB_COLORS,
            );
            ReleaseDC(None, dc);
            ok = lines == side;
        }
        let _ = DeleteObject(hbm.into());
        if !ok {
            return None;
        }
        normalize(&mut pixels);
        Some(pixels)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_round_trip() {
        let dir = std::env::temp_dir().join(format!("harusaka-icons-{}", std::process::id()));
        let path = dir.join("iconos-8.bin");
        let a = vec![0xFF11_2233u32; 64];
        let b: Vec<u32> = (0..64).collect();
        write(&path, 8, &[("app.a", a.clone()), ("C:\\b.exe", b.clone())]).unwrap();
        let mut c = Cache::open_at(&path, 8).unwrap();
        assert_eq!(c.read("C:\\b.exe").unwrap(), b);
        assert_eq!(c.read("app.a").unwrap(), a);
        assert!(c.read("otra").is_none());
        // Otro tamaño, o un archivo cortado, no se aceptan.
        assert!(Cache::open_at(&path, 16).is_none());
        let bytes = std::fs::read(&path).unwrap();
        std::fs::write(&path, &bytes[..bytes.len() - 10]).unwrap();
        assert!(Cache::open_at(&path, 8).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn changed_programs() {
        let dir = std::env::temp_dir().join(format!("harusaka-iconos-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("programa.exe");
        std::fs::write(&exe, b"1").unwrap();
        let exe_s = exe.to_str().unwrap();
        let targets: HashSet<&str> = [
            exe_s,
            "Microsoft.WindowsNotepad_8wekyb3d8bbwe!App",
            "C:\\no\\existe.exe",
        ]
        .into_iter()
        .collect();
        let modified = std::fs::metadata(&exe).unwrap().modified().unwrap();
        // La caché es de después del programa: nada cambió.
        assert!(changed_since(&targets, modified + Duration::from_secs(1)).is_empty());
        // El programa es de después de la caché (se actualizó).
        let got = changed_since(&targets, modified - Duration::from_secs(1));
        assert_eq!(got, [exe_s].into_iter().collect());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn blending() {
        // Opaco sustituye; transparente no toca; medio se mezcla.
        let mut dst = vec![0xFF00_0000u32; 4];
        blend(
            &mut dst,
            2,
            0,
            0,
            &[0xFFFF_FFFF, 0, 0x8080_8080, 0xFFFF_FFFF],
            2,
        );
        assert_eq!(dst[0], 0xFFFF_FFFF);
        assert_eq!(dst[1], 0xFF00_0000);
        assert_eq!(dst[2], 0xFF80_8080);
        // Fuera de la DIB no escribe (ni falla).
        blend(&mut dst, 2, 1, 1, &[0xFF12_3456; 4], 2);
        assert_eq!(dst[3], 0xFF12_3456);
        assert_eq!(dst[0], 0xFFFF_FFFF);
    }

    #[test]
    fn normalizing() {
        let mut no_alpha = vec![0x0012_3456u32; 4];
        normalize(&mut no_alpha);
        assert!(no_alpha.iter().all(|&p| p == 0xFF12_3456));
        // Recto (color > alfa): se premultiplica.
        let mut straight = vec![0x80FF_FFFFu32];
        normalize(&mut straight);
        assert_eq!(straight[0], 0x8080_8080);
        // Ya premultiplicado: no cambia.
        let mut pre = vec![0x8040_4040u32, 0];
        normalize(&mut pre);
        assert_eq!(pre, [0x8040_4040, 0]);
    }
}
