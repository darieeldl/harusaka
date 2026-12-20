//! Zonas horarias de Windows, para el buscador de zonas de la página.
//!
//! Se leen aquí, en Studio, y no en el residente: los nombres en el idioma
//! del usuario («(UTC-05:00) Bogotá, Lima, Quito…») cargan `tzres.dll`, y
//! Studio se cierra y se lleva esa memoria. Harusaka solo comprueba que la
//! zona elegida existe.

use serde_json::{Value, json};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    HKEY, HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_SZ, RegCloseKey, RegEnumKeyExW, RegGetValueW,
    RegLoadMUIStringW, RegOpenKeyExW,
};
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

const ZONES_KEY: PCWSTR = w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Time Zones");

/// `[{"id": "SA Pacific Standard Time", "display": "(UTC-05:00) Bogotá, Lima, Quito, Rio Branco"}, …]`,
/// en el orden de Windows (por desfase horario).
pub fn list() -> Value {
    let mut out = Vec::new();
    unsafe {
        let mut root = HKEY::default();
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, ZONES_KEY, None, KEY_READ, &mut root) != ERROR_SUCCESS
        {
            return Value::Array(Vec::new());
        }
        for i in 0.. {
            let mut name = [0u16; 256];
            let mut len = name.len() as u32;
            let r = RegEnumKeyExW(
                root,
                i,
                Some(PWSTR(name.as_mut_ptr())),
                &mut len,
                None,
                None,
                None,
                None,
            );
            if r != ERROR_SUCCESS {
                break;
            }
            let id = String::from_utf16_lossy(&name[..len as usize]);
            let mut key = HKEY::default();
            if RegOpenKeyExW(root, &HSTRING::from(id.as_str()), None, KEY_READ, &mut key)
                != ERROR_SUCCESS
            {
                continue;
            }
            let display = display_name(key).unwrap_or_else(|| id.clone());
            let _ = RegCloseKey(key);
            out.push((offset_of(&display), json!({ "id": id, "display": display })));
        }
        let _ = RegCloseKey(root);
    }
    // El registro las da por orden alfabético de la clave: mejor por desfase.
    out.sort_by_key(|(off, _)| *off);
    Value::Array(out.into_iter().map(|(_, v)| v).collect())
}

/// El nombre en el idioma del usuario (`MUI_Display`) o, si no, `Display`.
unsafe fn display_name(key: HKEY) -> Option<String> {
    let mut buf = [0u16; 256];
    let mut got = 0u32;
    let mui = unsafe {
        RegLoadMUIStringW(
            key,
            w!("MUI_Display"),
            Some(PWSTR(buf.as_mut_ptr())),
            (buf.len() * 2) as u32,
            Some(&mut got),
            0,
            PCWSTR::null(),
        )
    };
    if mui == ERROR_SUCCESS {
        return Some(trim(&buf));
    }
    let mut size = (buf.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(
            key,
            PCWSTR::null(),
            w!("Display"),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    (r == ERROR_SUCCESS).then(|| trim(&buf))
}

fn trim(buf: &[u16]) -> String {
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..n])
}

/// Minutos de desfase de «(UTC-05:00) …» (0 para «(UTC) …»), para ordenar.
fn offset_of(display: &str) -> i32 {
    let Some(rest) = display.strip_prefix("(UTC") else {
        return 0;
    };
    let sign = match rest.as_bytes().first() {
        Some(b'+') => 1,
        Some(b'-') => -1,
        _ => return 0,
    };
    let hm = rest.get(1..6).unwrap_or("");
    let h: i32 = hm.get(0..2).and_then(|s| s.parse().ok()).unwrap_or(0);
    let m: i32 = hm.get(3..5).and_then(|s| s.parse().ok()).unwrap_or(0);
    sign * (h * 60 + m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_windows_zones() {
        let list = list();
        let list = list.as_array().unwrap();
        assert!(list.len() > 100, "{}", list.len());
        let lima = list
            .iter()
            .find(|z| z["id"] == "SA Pacific Standard Time")
            .unwrap();
        assert!(lima["display"].as_str().unwrap().contains("Lima"));
        assert_eq!(offset_of("(UTC-05:00) Bogotá, Lima"), -300);
        assert_eq!(offset_of("(UTC+05:30) Chennai"), 330);
        assert_eq!(offset_of("(UTC) Tiempo universal"), 0);
    }
}
