//! Proveedor `time`: la hora, la fecha larga en el formato regional del
//! usuario y sus partes (día, mes, año, nombres del mes y del día). La hora
//! local del equipo o, con una zona (ver `settings`, tipo `zone`), la de esa
//! zona, con su horario de verano y su diferencia con la local.

use std::fmt::Write;

use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::Globalization::{
    DATE_LONGDATE, GetDateFormatEx, GetLocaleInfoEx, GetUserDefaultLocaleName,
    LOCALE_IFIRSTDAYOFWEEK, LOCALE_SSHORTESTDAYNAME1,
};
use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime};
use windows::Win32::System::Time::{
    DYNAMIC_TIME_ZONE_INFORMATION, EnumDynamicTimeZoneInformation,
    SystemTimeToTzSpecificLocalTimeEx,
};
use windows::core::{HSTRING, PCWSTR};

/// Campos que expone, en el orden de los índices de `widget::Seg::Var`.
pub const FIELDS: &[&str] = &[
    "hh",
    "mm",
    "ss",
    "date_long",
    "day",
    "month",
    "year",
    "month_name",
    "weekday",
    "diff",
];
const HH: usize = 0;
const MM: usize = 1;
const SS: usize = 2;
const DATE_LONG: usize = 3;
pub const DAY: usize = 4;
pub const MONTH: usize = 5;
pub const YEAR: usize = 6;
const MONTH_NAME: usize = 7;
const WEEKDAY: usize = 8;
const DIFF: usize = 9;
const N: usize = FIELDS.len();
/// Los campos que cambian con la fecha (máscara de bits).
pub const DATE_FIELDS: u64 = (1 << DATE_LONG) | (0b11111 << DAY);

pub struct TimeProvider {
    every_ms: u32,
    /// La zona, o `None` para la hora local.
    zone: Option<Box<DYNAMIC_TIME_ZONE_INFORMATION>>,
    values: [String; N],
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

    /// La hora ahora: la local o la de la zona. Con una zona, también la local
    /// de ese mismo instante, para la diferencia.
    fn now(&self) -> (SYSTEMTIME, Option<SYSTEMTIME>) {
        unsafe {
            let Some(z) = &self.zone else {
                return (GetLocalTime(), None);
            };
            let utc = GetSystemTime();
            let (mut t, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
            if SystemTimeToTzSpecificLocalTimeEx(Some(&**z), &utc, &mut t).is_err() {
                return (GetLocalTime(), None);
            }
            // Sin zona: la del equipo.
            let ok = SystemTimeToTzSpecificLocalTimeEx(None, &utc, &mut local).is_ok();
            (t, ok.then_some(local))
        }
    }

    /// Lee la hora y devuelve la máscara de campos que cambiaron (bit = índice)
    /// y los milisegundos hasta el próximo múltiplo de `every`.
    pub fn update(&mut self) -> (u64, u32) {
        let (t, local) = self.now();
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
            self.values[DATE_LONG] = date_text(&t, None);
            self.values[DAY] = t.wDay.to_string();
            self.values[MONTH] = t.wMonth.to_string();
            self.values[YEAR] = t.wYear.to_string();
            self.values[MONTH_NAME] = capitalized(date_text(&t, Some("MMMM")));
            self.values[WEEKDAY] = capitalized(date_text(&t, Some("dddd")));
            changed |= DATE_FIELDS;
        }
        // La diferencia cambia con el horario de verano y, el «mañana», a
        // medianoche de cualquiera de las dos: basta mirarla cada minuto.
        if differs(|t| t.wMinute) || differs(|t| t.wHour) {
            let diff = local.map(|l| diff_text(&t, &l)).unwrap_or_default();
            if prev.is_none() || diff != self.values[DIFF] {
                self.values[DIFF] = diff;
                changed |= 1 << DIFF;
            }
        }
        self.last = Some(t);
        (changed, delay_to_next(&t, self.every_ms))
    }
}

fn set(s: &mut String, v: u16) {
    s.clear();
    let _ = write!(s, "{v:02}");
}

/// Cuánto va `t` por delante de la hora local `l` (los dos, el mismo
/// instante): «+8 h», «−3:30 h», «+10 h · mañana» o «misma hora».
fn diff_text(t: &SYSTEMTIME, l: &SYSTEMTIME) -> String {
    let date = |t: &SYSTEMTIME| (t.wYear, t.wMonth, t.wDay);
    let minutes = |t: &SYSTEMTIME| i32::from(t.wHour) * 60 + i32::from(t.wMinute);
    // Entre dos zonas nunca hay más de un día y pico: 26 h como mucho.
    let days = match date(t).cmp(&date(l)) {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 1,
    };
    let d = days * 24 * 60 + minutes(t) - minutes(l);
    if d == 0 {
        return crate::lang::t("same time", "misma hora").into();
    }
    let sign = if d < 0 { '−' } else { '+' };
    let (h, m) = (d.abs() / 60, d.abs() % 60);
    let mut s = if m == 0 {
        format!("{sign}{h} h")
    } else {
        format!("{sign}{h}:{m:02} h")
    };
    match days {
        1 => s.push_str(crate::lang::t(" · tomorrow", " · mañana")),
        -1 => s.push_str(crate::lang::t(" · yesterday", " · ayer")),
        _ => {}
    }
    s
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

/// Con mayúscula inicial («diciembre» → «Diciembre»): los nombres van solos,
/// como título.
fn capitalized(s: String) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(first) => first.to_uppercase().chain(c).collect(),
        None => s,
    }
}

/// El formato regional para las fechas: el del usuario si es del idioma de
/// Harusaka (`None`), o el más común de ese idioma. Así un Windows en español
/// con Harusaka en inglés no mezcla los dos.
fn locale() -> Option<HSTRING> {
    let lang = crate::lang::get().code();
    let mut buf = [0u16; 85]; // LOCALE_NAME_MAX_LENGTH
    let n = unsafe { GetUserDefaultLocaleName(&mut buf) };
    let len = usize::try_from(n).unwrap_or(0).saturating_sub(1);
    let user = String::from_utf16_lossy(&buf[..len]);
    let same = user.split('-').next() == Some(lang);
    (!same).then(|| HSTRING::from(crate::lang::t("en-US", "es-ES")))
}

/// [`locale`] para las funciones de Windows: nulo es el del usuario.
fn locale_ptr(l: &Option<HSTRING>) -> PCWSTR {
    l.as_ref().map_or(PCWSTR::null(), |l| PCWSTR(l.as_ptr()))
}

/// La fecha en el idioma de Harusaka: la larga del formato regional (p. ej.
/// «jueves, 17 de diciembre de 2026») o, con `picture`, solo esa parte
/// (`MMMM`: el mes; `dddd`: el día de la semana).
fn date_text(t: &SYSTEMTIME, picture: Option<&str>) -> String {
    let mut buf = [0u16; 128];
    let pic: Option<Vec<u16>> =
        picture.map(|p| p.encode_utf16().chain(std::iter::once(0)).collect());
    let locale = locale();
    let n = unsafe {
        GetDateFormatEx(
            locale_ptr(&locale),
            if pic.is_some() {
                Default::default()
            } else {
                DATE_LONGDATE
            },
            Some(t),
            pic.as_ref().map_or(PCWSTR::null(), |p| PCWSTR(p.as_ptr())),
            Some(&mut buf),
            PCWSTR::null(),
        )
    };
    let len = usize::try_from(n).unwrap_or(0).saturating_sub(1); // sin el NUL
    String::from_utf16_lossy(&buf[..len])
}

/// Días del mes `month` (1–12) de `year`.
pub fn days_in_month(year: u16, month: u8) -> u8 {
    match month {
        2 if year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400)) => {
            29
        }
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Día de la semana de una fecha: 0 = lunes … 6 = domingo (algoritmo de
/// Sakamoto, calendario gregoriano).
pub fn weekday(year: u16, month: u8, day: u8) -> u8 {
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let m = i32::from(month.clamp(1, 12));
    let y = i32::from(year) - i32::from(m < 3);
    let sunday0 = (y + y / 4 - y / 100 + y / 400 + T[m as usize - 1] + i32::from(day)) % 7;
    ((sunday0 + 6) % 7) as u8
}

/// La semana: el primer día según el formato regional del usuario (0 = lunes
/// … 6 = domingo) y el nombre más corto de cada día en el idioma de Harusaka,
/// de lunes a domingo (en español: «L», «M», «X»…).
pub fn week_names() -> (u8, [String; 7]) {
    let locale = locale();
    let info = |ty: u32, locale: PCWSTR| {
        let mut buf = [0u16; 16];
        let n = unsafe { GetLocaleInfoEx(locale, ty, Some(&mut buf)) };
        let len = usize::try_from(n).unwrap_or(0).saturating_sub(1);
        String::from_utf16_lossy(&buf[..len])
    };
    let first = info(LOCALE_IFIRSTDAYOFWEEK, PCWSTR::null())
        .parse::<u8>()
        .ok()
        .filter(|d| *d < 7);
    // Windows los da a veces en mayúsculas («DO», «LU»): como título,
    // «Do», «Lu».
    let names = std::array::from_fn(|i| {
        capitalized(info(LOCALE_SSHORTESTDAYNAME1 + i as u32, locale_ptr(&locale)).to_lowercase())
    });
    (first.unwrap_or(0), names)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn months() {
        assert_eq!(weekday(2026, 12, 21), 0, "lunes");
        assert_eq!(weekday(2027, 1, 1), 4, "viernes");
        assert_eq!(weekday(2000, 2, 29), 1, "martes");
        assert_eq!(weekday(2026, 3, 1), 6, "domingo");
        assert_eq!(days_in_month(2026, 2), 28);
        assert_eq!(days_in_month(2028, 2), 29);
        assert_eq!(days_in_month(2100, 2), 28);
        assert_eq!(days_in_month(2000, 2), 29);
        assert_eq!(days_in_month(2026, 4), 30);
        assert_eq!(days_in_month(2026, 12), 31);
        let (first, names) = week_names();
        assert!(first < 7);
        assert!(names.iter().all(|n| !n.is_empty()), "{names:?}");
    }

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
        assert_eq!(mask, (1 << N) - 1);
        assert!((5..=1005).contains(&delay));
        assert_eq!(p.get(SS).len(), 2);
        assert!(!p.get(DATE_LONG).is_empty());
        let day: u16 = p.get(DAY).parse().unwrap();
        let month: u16 = p.get(MONTH).parse().unwrap();
        assert!((1..=31).contains(&day) && (1..=12).contains(&month));
        assert!(p.get(YEAR).parse::<u16>().unwrap() >= 2026);
        for f in [MONTH_NAME, WEEKDAY] {
            let s = p.get(f);
            assert!(s.chars().next().is_some_and(char::is_uppercase), "{s}");
        }
        // El mes y el día salen en el texto largo de la fecha.
        let long = p.get(DATE_LONG).to_lowercase();
        assert!(long.contains(&p.get(MONTH_NAME).to_lowercase()), "{long}");
    }

    #[test]
    fn zones() {
        assert!(find_zone("SA Pacific Standard Time").is_some());
        assert!(find_zone("Marte Standard Time").is_none());
        // Lima (UTC-5, sin horario de verano) va 5 h por detrás de UTC, y
        // Tokio (UTC+9) 9 h por delante: entre las dos, 14 h.
        let minutes = |z: &str| {
            let (t, _) = TimeProvider::new(1000, Some(z)).now();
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
        // La diferencia, solo con una zona.
        let diff = |z: Option<&str>| {
            let mut p = TimeProvider::new(1000, z);
            p.update();
            p.get(DIFF).to_owned()
        };
        assert_eq!(diff(None), "");
        assert!(!diff(Some("Tokyo Standard Time")).is_empty());
    }

    #[test]
    fn differences() {
        let on = |day: u16, h: u16, m: u16| SYSTEMTIME {
            wYear: 2026,
            wMonth: 12,
            wDay: day,
            wHour: h,
            wMinute: m,
            ..Default::default()
        };
        let local = on(23, 14, 44);
        for (t, text) in [
            (on(23, 14, 44), "misma hora"),
            (on(23, 22, 44), "+8 h"),
            (on(23, 7, 44), "−7 h"),
            (on(23, 11, 14), "−3:30 h"),
            (on(24, 0, 44), "+10 h · mañana"),
        ] {
            assert_eq!(diff_text(&t, &local), text);
        }
        assert_eq!(diff_text(&on(22, 20, 0), &on(23, 3, 0)), "−7 h · ayer");
        // Cambio de mes y de año.
        let (mut eve, mut new) = (on(31, 20, 0), on(1, 4, 0));
        (eve.wYear, new.wYear, new.wMonth) = (2026, 2027, 1);
        assert_eq!(diff_text(&new, &eve), "+8 h · mañana");
    }

    /// Las fechas van en el idioma de Harusaka, sea cual sea el de Windows.
    #[test]
    fn dates_follow_the_language() {
        use crate::lang::{Lang, set};
        let t = SYSTEMTIME {
            wYear: 2026,
            wMonth: 12,
            wDay: 23,
            ..Default::default()
        };
        let es = |p| date_text(&t, p).to_lowercase();
        assert_eq!(es(Some("MMMM")), "diciembre");
        assert!(es(None).contains("diciembre"));
        set(Lang::En);
        assert_eq!(date_text(&t, Some("MMMM")), "December");
        assert!(date_text(&t, None).contains("December"));
        assert_eq!(week_names().1[0], "Mo");
        assert_eq!(diff_text(&t, &t), "same time");
    }
}
