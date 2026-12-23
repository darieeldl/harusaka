//! El idioma de Harusaka: inglés, si no se elige otro, o español.
//!
//! Se guarda en un solo sitio, el registro (`HKCU\Software\Harusaka`, valor
//! `Language`: `en` o `es`). Lo escribe el instalador con el idioma elegido
//! al instalar y, después, el residente cuando se cambia en Studio > Ajustes.
//! No va en `escritorio.json` porque también lo leen el instalador, los
//! procesos hijo y Studio (que incluye este archivo con `#[path]`), algunos
//! antes de que haya una carpeta de widgets.
//!
//! Cada texto va escrito en los dos idiomas donde se usa: [`t`] para los
//! fijos y [`tr!`] para los que llevan datos.

use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
use windows::core::{PCWSTR, w};

pub const KEY: PCWSTR = w!(r"Software\Harusaka");
pub const VALUE: PCWSTR = w!("Language");

/// Un idioma de Harusaka.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    En,
    Es,
}

impl Lang {
    /// El código, como en el registro y en `translations` de un widget.
    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Es => "es",
        }
    }

    pub fn parse(code: &str) -> Option<Self> {
        match code {
            "en" => Some(Lang::En),
            "es" => Some(Lang::Es),
            _ => None,
        }
    }
}

pub use current::{get, set};

/// Lee el idioma guardado. Lo primero que hace cada proceso.
pub fn init() {
    set(saved().unwrap_or(Lang::En));
}

fn saved() -> Option<Lang> {
    let mut buf = [0u16; 16];
    let mut size = size_of_val(&buf) as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            KEY,
            VALUE,
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if r != ERROR_SUCCESS {
        return None;
    }
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Lang::parse(&String::from_utf16_lossy(&buf[..n]))
}

/// El texto (o lo que sea) del idioma en uso.
pub fn t<T>(en: T, es: T) -> T {
    match get() {
        Lang::En => en,
        Lang::Es => es,
    }
}

/// Como `format!`, con el texto en inglés y en español y los mismos datos.
#[macro_export]
macro_rules! tr {
    ($en:literal, $es:literal $(, $arg:expr)* $(,)?) => {
        match $crate::lang::get() {
            $crate::lang::Lang::En => format!($en $(, $arg)*),
            $crate::lang::Lang::Es => format!($es $(, $arg)*),
        }
    };
}

/// Guarda el idioma y lo pone en uso (solo el residente). También lo apunta
/// donde el instalador recuerda el suyo, si Harusaka se instaló con él: así
/// la próxima actualización propone el idioma elegido en Studio.
#[allow(dead_code)]
pub fn save(l: Lang) -> Result<(), String> {
    use windows::Win32::System::Registry::{REG_SZ, RegSetKeyValueW};
    const SETUP: PCWSTR = w!(
        r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{86B49512-9B44-4737-AC52-76D3F5F2D08B}_is1"
    );
    const SETUP_VALUE: PCWSTR = w!("Inno Setup: Language");
    let data: Vec<u16> = l.code().encode_utf16().chain([0]).collect();
    let write = |key: PCWSTR, value: PCWSTR| unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            key,
            value,
            REG_SZ.0,
            Some(data.as_ptr().cast()),
            size_of_val(&data[..]) as u32,
        )
    };
    let r = write(KEY, VALUE);
    if r != ERROR_SUCCESS {
        let e = windows::core::Error::from(r.to_hresult()).message();
        return Err(tr!(
            "The language couldn’t be saved: {e}",
            "No se pudo guardar el idioma: {e}"
        ));
    }
    let installed = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            SETUP,
            SETUP_VALUE,
            RRF_RT_REG_SZ,
            None,
            None,
            None,
        )
    };
    if installed == ERROR_SUCCESS {
        let _ = write(SETUP, SETUP_VALUE);
    }
    set(l);
    Ok(())
}

/// El idioma en uso. En las pruebas, uno por hilo (van a la vez) y español.
#[cfg(not(test))]
mod current {
    use super::Lang;
    use std::sync::atomic::{AtomicBool, Ordering};

    static SPANISH: AtomicBool = AtomicBool::new(false);

    pub fn get() -> Lang {
        if SPANISH.load(Ordering::Relaxed) {
            Lang::Es
        } else {
            Lang::En
        }
    }

    pub fn set(l: Lang) {
        SPANISH.store(l == Lang::Es, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod current {
    use super::Lang;
    use std::cell::Cell;

    thread_local! {
        static LANG: Cell<Lang> = const { Cell::new(Lang::Es) };
    }

    pub fn get() -> Lang {
        LANG.get()
    }

    pub fn set(l: Lang) {
        LANG.set(l);
    }
}
