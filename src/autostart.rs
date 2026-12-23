//! Iniciar con Windows: la entrada `Harusaka` de
//! `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, la de las
//! aplicaciones que arrancan al iniciar sesión (sin permisos de
//! administrador; Windows la enseña en Configuración > Aplicaciones > Inicio).
//!
//! Solo se activa o desactiva desde Studio > Ajustes. La entrada apunta a
//! este `harusaka.exe`, sin argumentos (la carpeta de widgets de siempre).

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use windows::core::w;

const RUN: windows::core::PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const NAME: windows::core::PCWSTR = w!("Harusaka");

/// La orden que se guarda: la ruta de este ejecutable, entre comillas.
fn command() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    Some(format!("\"{}\"", exe.to_str()?))
}

/// Lo que hay guardado, si hay algo.
fn saved() -> Option<String> {
    let mut buf = [0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN,
            NAME,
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
    Some(String::from_utf16_lossy(&buf[..n]))
}

/// Harusaka arranca al iniciar sesión, y es este ejecutable. Una entrada
/// que apunta a otro (p. ej. una copia vieja que se movió) cuenta como no.
pub fn enabled() -> bool {
    match (saved(), command()) {
        (Some(s), Some(c)) => s.eq_ignore_ascii_case(&c),
        _ => false,
    }
}

/// Activa o desactiva el inicio con Windows.
pub fn set(on: bool) -> Result<(), String> {
    let r = if on {
        let cmd = command().ok_or(crate::lang::t(
            "Harusaka’s path wasn’t found",
            "no se encontró la ruta de Harusaka",
        ))?;
        let data: Vec<u16> = cmd.encode_utf16().chain([0]).collect();
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN,
                NAME,
                REG_SZ.0,
                Some(data.as_ptr().cast()),
                (data.len() * 2) as u32,
            )
        }
    } else {
        match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME) } {
            ERROR_FILE_NOT_FOUND => ERROR_SUCCESS,
            r => r,
        }
    };
    if r == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(crate::tr!(
            "Windows didn’t allow the change: {}",
            "Windows no dejó cambiarlo: {}",
            windows::core::Error::from(r.to_hresult()).message()
        ))
    }
}
