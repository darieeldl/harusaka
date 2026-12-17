//! Proveedor `time`: hora local y fecha larga en el formato regional del usuario.

use std::fmt::Write;

use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::Globalization::{DATE_LONGDATE, GetDateFormatEx};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::core::PCWSTR;

/// Campos que expone, en el orden de los índices de `widget::Seg::Var`.
pub const FIELDS: &[&str] = &["hh", "mm", "ss", "date_long"];
const HH: usize = 0;
const MM: usize = 1;
const SS: usize = 2;
const DATE_LONG: usize = 3;

pub struct TimeProvider {
    every_ms: u32,
    values: [String; 4],
    last: Option<SYSTEMTIME>,
}

impl TimeProvider {
    pub fn new(every_ms: u32) -> Self {
        Self {
            every_ms,
            values: Default::default(),
            last: None,
        }
    }

    pub fn get(&self, field: usize) -> &str {
        &self.values[field]
    }

    /// Fuerza a recalcular todo en la próxima actualización (p. ej. al cambiar
    /// el formato regional de Windows).
    pub fn invalidate(&mut self) {
        self.last = None;
    }

    /// Lee la hora y devuelve la máscara de campos que cambiaron (bit = índice)
    /// y los milisegundos hasta el próximo múltiplo de `every`.
    pub fn update(&mut self) -> (u64, u32) {
        let t = unsafe { GetLocalTime() };
        let mut changed = 0u64;
        let prev = self.last;
        let differs = |f: fn(&SYSTEMTIME) -> u16| prev.as_ref().is_none_or(|p| f(p) != f(&t));
        if differs(|t| t.wHour) {
            set(&mut self.values[HH], t.wHour);
            changed |= 1 << HH;
        }
        if differs(|t| t.wMinute) {
            set(&mut self.values[MM], t.wMinute);
            changed |= 1 << MM;
        }
        if differs(|t| t.wSecond) {
            set(&mut self.values[SS], t.wSecond);
            changed |= 1 << SS;
        }
        if differs(|t| t.wDay) || differs(|t| t.wMonth) || differs(|t| t.wYear) {
            self.values[DATE_LONG] = long_date(&t);
            changed |= 1 << DATE_LONG;
        }
        self.last = Some(t);
        (changed, delay_to_next(&t, self.every_ms))
    }
}

fn set(s: &mut String, v: u16) {
    s.clear();
    let _ = write!(s, "{v:02}");
}

/// Espera hasta el siguiente múltiplo de `every` contado desde medianoche,
/// más un margen para despertar ya pasado el cambio.
fn delay_to_next(t: &SYSTEMTIME, every_ms: u32) -> u32 {
    let ms_of_day = ((u32::from(t.wHour) * 60 + u32::from(t.wMinute)) * 60 + u32::from(t.wSecond))
        * 1000
        + u32::from(t.wMilliseconds.min(999));
    every_ms - ms_of_day % every_ms + 5
}

/// Fecha larga según el formato regional del usuario (p. ej. «jueves, 17 de
/// diciembre de 2026»).
fn long_date(t: &SYSTEMTIME) -> String {
    let mut buf = [0u16; 128];
    // Localizador nulo = LOCALE_NAME_USER_DEFAULT.
    let n = unsafe {
        GetDateFormatEx(
            PCWSTR::null(),
            DATE_LONGDATE,
            Some(t),
            PCWSTR::null(),
            Some(&mut buf),
            PCWSTR::null(),
        )
    };
    let len = usize::try_from(n).unwrap_or(0).saturating_sub(1); // sin el NUL
    String::from_utf16_lossy(&buf[..len])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(h: u16, m: u16, s: u16, ms: u16) -> SYSTEMTIME {
        SYSTEMTIME {
            wHour: h,
            wMinute: m,
            wSecond: s,
            wMilliseconds: ms,
            ..Default::default()
        }
    }

    #[test]
    fn alignment() {
        assert_eq!(delay_to_next(&at(10, 0, 0, 300), 1000), 705);
        assert_eq!(delay_to_next(&at(10, 0, 59, 0), 60_000), 1005);
        assert_eq!(delay_to_next(&at(10, 7, 30, 0), 300_000), 150_005);
    }

    #[test]
    fn first_update_sets_everything() {
        let mut p = TimeProvider::new(1000);
        let (mask, delay) = p.update();
        assert_eq!(mask, 0b1111);
        assert!((5..=1005).contains(&delay));
        assert_eq!(p.get(SS).len(), 2);
        assert!(!p.get(DATE_LONG).is_empty());
    }
}
