//! Proveedor `time`: la hora y la fecha larga en el formato regional del
//! usuario. La hora local del equipo o, con una zona (ver `settings`, tipo
//! `zone`), la de esa zona, con su horario de verano.

use std::fmt::Write;

use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::Globalization::{DATE_LONGDATE, GetDateFormatEx};
use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime};
use windows::Win32::System::Time::{
    DYNAMIC_TIME_ZONE_INFORMATION, EnumDynamicTimeZoneInformation,
    SystemTimeToTzSpecificLocalTimeEx,
};
use windows::core::PCWSTR;

/// Campos que expone, en el orden de los índices de `widget::Seg::Var`.
pub const FIELDS: &[&str] = &["hh", "mm", "ss", "date_long"];
const HH: usize = 0;
const MM: usize = 1;
const SS: usize = 2;
const DATE_LONG: usize = 3;

pub struct TimeProvider {
    every_ms: u32,
    /// La zona, o `None` para la hora local.
    zone: Option<Box<DYNAMIC_TIME_ZONE_INFORMATION>>,
    values: [String; 4],
    last: Option<SYSTEMTIME>,
}

impl TimeProvider {
    /// `zone`: la clave de Windows de una zona horaria (ya comprobada), o
    /// `None` para la hora local. Una zona que no se encuentra da la local.
    pub fn new(every_ms: u32, zone: Option<&str>) -> Self {
        Self {
            every_ms,
            zone: zone.and_then(find_zone).map(Box::new),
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

    /// La hora ahora: la local o la de la zona.
    fn now(&self) -> SYSTEMTIME {
        unsafe {
            match &self.zone {
                None => GetLocalTime(),
                Some(z) => {
                    let utc = GetSystemTime();
                    let mut t = SYSTEMTIME::default();
                    match SystemTimeToTzSpecificLocalTimeEx(Some(&**z), &utc, &mut t) {
                        Ok(()) => t,
                        Err(_) => GetLocalTime(),
                    }
                }
            }
        }
    }

    /// Lee la hora y devuelve la máscara de campos que cambiaron (bit = índice)
    /// y los milisegundos hasta el próximo múltiplo de `every`.
    pub fn update(&mut self) -> (u64, u32) {
        let t = self.now();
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

/// La zona horaria de Windows con la clave `id`, con sus reglas de horario
/// de verano por año.
fn find_zone(id: &str) -> Option<DYNAMIC_TIME_ZONE_INFORMATION> {
    let wide: Vec<u16> = id.encode_utf16().collect();
    for i in 0.. {
        let mut z = DYNAMIC_TIME_ZONE_INFORMATION::default();
        if unsafe { EnumDynamicTimeZoneInformation(i, &mut z) } != 0 {
            return None; // ERROR_NO_MORE_ITEMS u otro error
        }
        let key = &z.TimeZoneKeyName;
        let len = key.iter().position(|&c| c == 0).unwrap_or(key.len());
        if key[..len] == wide[..] {
            return Some(z);
        }
    }
    None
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
        let mut p = TimeProvider::new(1000, None);
        let (mask, delay) = p.update();
        assert_eq!(mask, 0b1111);
        assert!((5..=1005).contains(&delay));
        assert_eq!(p.get(SS).len(), 2);
        assert!(!p.get(DATE_LONG).is_empty());
    }

    #[test]
    fn zones() {
        assert!(find_zone("SA Pacific Standard Time").is_some());
        assert!(find_zone("Marte Standard Time").is_none());
        // Lima (UTC-5, sin horario de verano) va 5 h por detrás de UTC, y
        // Tokio (UTC+9) 9 h por delante: entre las dos, 14 h.
        let minutes = |z: &str| {
            let t = TimeProvider::new(1000, Some(z)).now();
            i32::from(t.wHour) * 60 + i32::from(t.wMinute)
        };
        let utc = minutes("UTC");
        let lima = minutes("SA Pacific Standard Time");
        let tokyo = minutes("Tokyo Standard Time");
        let diff = |a: i32, b: i32| (a - b).rem_euclid(24 * 60);
        // Con margen de 1 min, por si cambia el minuto entre lecturas.
        assert!((299..=301).contains(&diff(utc, lima)), "{utc} {lima}");
        assert!((539..=541).contains(&diff(tokyo, utc)), "{tokyo} {utc}");
        // Una zona que no existe da la hora local.
        assert!(TimeProvider::new(1000, Some("Marte")).zone.is_none());
    }
}
