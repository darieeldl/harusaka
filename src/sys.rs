//! Proveedor `system`: CPU total, memoria usada, espacio libre del disco C:,
//! batería y velocidad de la red.
//!
//! Una sola instancia sirve a todos los widgets que lo usan (la CPU se mide
//! como diferencia entre dos lecturas, así que dos instancias darían cifras
//! distintas). Las lecturas se alinean al segundo del reloj, igual que el
//! proveedor `time`, para que el planificador las despache en el mismo
//! despertar.
//!
//! Solo se lee lo que algún widget usa (`wanted`): la red, sobre todo, porque
//! `GetIfTable2` está en `iphlpapi.dll`, que se carga en diferido (ver
//! `build.rs`) y así no entra en el residente de quien no la muestra.

use std::fmt::Write;

use windows::Win32::Foundation::FILETIME;
use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::SystemInformation::{
    GetSystemTimeAsFileTime, GlobalMemoryStatusEx, MEMORYSTATUSEX,
};
use windows::Win32::System::Threading::GetSystemTimes;
use windows::core::w;

/// Campos que expone, en el orden de los índices de `widget::Seg::Var`.
pub const FIELDS: &[&str] = &[
    "cpu",
    "mem",
    "mem_mb",
    "disk_free",
    "battery",
    "battery_min",
    "plugged",
    "charging",
    "net_down",
    "net_up",
];
/// Campos que son porcentajes (0–100): los únicos que admiten `bar` y `ring`.
pub const PERCENT: &[bool] = &[
    true, true, false, true, true, false, false, false, false, false,
];
const CPU: usize = 0;
const MEM: usize = 1;
const MEM_MB: usize = 2;
const DISK_FREE: usize = 3;
const BATTERY: usize = 4;
const NET_DOWN: usize = 8;
const NET_UP: usize = 9;
const N: usize = FIELDS.len();
/// Campos de la batería y de la red, como máscara de bits de `FIELDS`.
const BATTERY_FIELDS: u64 = 0b1111 << BATTERY;
const NET_FIELDS: u64 = 0b11 << NET_DOWN;

/// Bytes recibidos y enviados por las interfaces de red físicas, y cuándo.
#[derive(Clone, Copy, Debug, PartialEq)]
struct NetBytes {
    down: u64,
    up: u64,
    ms: u64,
}

/// Tiempos acumulados del sistema, en unidades de 100 ns.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct CpuTimes {
    idle: u64,
    total: u64,
}

pub struct SystemProvider {
    every_ms: u32,
    /// Campos que usa algún widget (máscara de bits de `FIELDS`).
    wanted: u64,
    net_prev: Option<NetBytes>,
    nums: [f32; N],
    values: [String; N],
    prev: Option<CpuTimes>,
    /// Marcar todos los campos como cambiados en la próxima lectura.
    fresh: bool,
}

impl SystemProvider {
    pub fn new(every_ms: u32, wanted: u64) -> Self {
        Self {
            every_ms,
            wanted,
            net_prev: None,
            nums: [f32::NAN; N],
            values: Default::default(),
            prev: None,
            fresh: true,
        }
    }

    pub fn get(&self, field: usize) -> &str {
        &self.values[field]
    }

    /// Valor numérico del campo (NaN si aún no se pudo leer).
    pub fn num(&self, field: usize) -> f32 {
        self.nums[field]
    }

    pub fn invalidate(&mut self) {
        self.fresh = true;
    }

    /// Lee el sistema y devuelve la máscara de campos que cambiaron y los
    /// milisegundos hasta la próxima lectura. Si una llamada falla, el campo
    /// conserva su último valor.
    pub fn update(&mut self) -> (u64, u32) {
        let mut new = self.nums;
        if let Some(now) = cpu_times() {
            // Primera lectura: media desde el arranque del sistema.
            if let Some(c) = cpu_percent(self.prev.unwrap_or_default(), now) {
                new[CPU] = c;
            }
            self.prev = Some(now);
        }
        if let Some((pct, mb)) = memory() {
            new[MEM] = pct;
            new[MEM_MB] = mb;
        }
        if let Some(free) = disk_free() {
            new[DISK_FREE] = free;
        }
        if self.wanted & BATTERY_FIELDS != 0 {
            let mut s = SYSTEM_POWER_STATUS::default();
            if unsafe { GetSystemPowerStatus(&mut s) }.is_ok() {
                new[BATTERY..BATTERY + 4].copy_from_slice(&battery(&s));
            }
        }
        if self.wanted & NET_FIELDS != 0
            && let Some(now) = net_bytes()
        {
            // Primera lectura: sin dato hasta la siguiente.
            if let Some((down, up)) = self.net_prev.and_then(|p| net_rate(p, now)) {
                new[NET_DOWN] = down;
                new[NET_UP] = up;
            }
            self.net_prev = Some(now);
        }

        let mut changed = 0u64;
        for (i, (&n, old)) in new.iter().zip(&mut self.nums).enumerate() {
            if self.fresh || n.to_bits() != old.to_bits() {
                *old = n;
                let s = &mut self.values[i];
                s.clear();
                if n.is_nan() {
                    s.push('–');
                } else {
                    let _ = write!(s, "{n:.0}");
                }
                changed |= 1 << i;
            }
        }
        self.fresh = false;
        let ms = unsafe { filetime_u64(GetSystemTimeAsFileTime()) } / 10_000;
        (changed, delay_to_next(ms, self.every_ms))
    }
}

fn filetime_u64(t: FILETIME) -> u64 {
    (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)
}

fn cpu_times() -> Option<CpuTimes> {
    let (mut idle, mut kernel, mut user) = Default::default();
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).ok()? };
    // El tiempo de núcleo incluye el ocioso.
    Some(CpuTimes {
        idle: filetime_u64(idle),
        total: filetime_u64(kernel) + filetime_u64(user),
    })
}

/// Porcentaje de CPU ocupada entre dos lecturas, redondeado al entero.
/// `None` si no ha pasado tiempo (o los contadores retrocedieron).
fn cpu_percent(prev: CpuTimes, now: CpuTimes) -> Option<f32> {
    let total = now.total.checked_sub(prev.total).filter(|&t| t > 0)?;
    let idle = now.idle.checked_sub(prev.idle)?.min(total);
    Some(((total - idle) as f64 * 100.0 / total as f64).round() as f32)
}

/// Memoria física usada: (porcentaje, MB).
fn memory() -> Option<(f32, f32)> {
    let mut m = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    unsafe { GlobalMemoryStatusEx(&mut m).ok()? };
    used(m.ullTotalPhys, m.ullAvailPhys)
}

fn used(total: u64, avail: u64) -> Option<(f32, f32)> {
    if total == 0 {
        return None;
    }
    let used = total.saturating_sub(avail);
    Some((
        (used as f64 * 100.0 / total as f64).round() as f32,
        (used as f64 / (1024.0 * 1024.0)).round() as f32,
    ))
}

/// Porcentaje libre del volumen C:.
fn disk_free() -> Option<f32> {
    let (mut total, mut free) = (0u64, 0u64);
    unsafe { GetDiskFreeSpaceExW(w!("C:\\"), None, Some(&mut total), Some(&mut free)).ok()? };
    (total > 0).then(|| (free as f64 * 100.0 / total as f64).round() as f32)
}

/// `battery` (%), `battery_min` (minutos que quedan), `plugged` (1 o 0, si
/// está enchufado) y `charging` (1 o 0). Sin batería (un equipo de
/// sobremesa), `battery` y `battery_min` sin dato, `charging` a 0. Lo que
/// Windows no sabe (255, o -1 en el tiempo), sin dato.
fn battery(s: &SYSTEM_POWER_STATUS) -> [f32; 4] {
    const NO_BATTERY: u8 = 128;
    const CHARGING: u8 = 8;
    const UNKNOWN: u8 = 255;
    let none = s.BatteryFlag == UNKNOWN || s.BatteryFlag & NO_BATTERY != 0;
    let pct = if none || s.BatteryLifePercent > 100 {
        f32::NAN
    } else {
        f32::from(s.BatteryLifePercent)
    };
    let min = if none || s.BatteryLifeTime == u32::MAX {
        f32::NAN
    } else {
        (s.BatteryLifeTime as f32 / 60.0).round()
    };
    let plugged = match s.ACLineStatus {
        0 => 0.0,
        1 => 1.0,
        _ => f32::NAN,
    };
    let charging = match s.BatteryFlag {
        UNKNOWN => f32::NAN,
        f if f & NO_BATTERY != 0 => 0.0,
        f => f32::from(u8::from(f & CHARGING != 0)),
    };
    [pct, min, plugged, charging]
}

/// Bytes de las interfaces físicas (Wi-Fi, Ethernet) conectadas. Las
/// virtuales (VPN, Hyper-V, filtros) se dejan fuera: su tráfico ya pasa por
/// una física y se contaría dos veces.
fn net_bytes() -> Option<NetBytes> {
    const HARDWARE: u8 = 1; // `HardwareInterface`, el primer bit
    const UP: i32 = 1; // `IfOperStatusUp`
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    unsafe {
        GetIfTable2(&mut table).ok().ok()?;
        if table.is_null() {
            return None;
        }
        // SAFETY: `GetIfTable2` devuelve `NumEntries` filas seguidas, que
        // viven hasta `FreeMibTable`.
        let rows =
            std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
        let (mut down, mut up) = (0u64, 0u64);
        for r in rows {
            if r.InterfaceAndOperStatusFlags._bitfield & HARDWARE != 0 && r.OperStatus.0 == UP {
                down = down.wrapping_add(r.InOctets);
                up = up.wrapping_add(r.OutOctets);
            }
        }
        FreeMibTable(table as *const _);
        let ms = filetime_u64(GetSystemTimeAsFileTime()) / 10_000;
        Some(NetBytes { down, up, ms })
    }
}

/// KB/s de bajada y de subida entre dos lecturas. `None` si no pasó tiempo
/// o un contador retrocedió (una interfaz que se desconecta): mejor sin dato
/// que una cifra absurda.
fn net_rate(prev: NetBytes, now: NetBytes) -> Option<(f32, f32)> {
    let ms = now.ms.checked_sub(prev.ms).filter(|&m| m > 0)?;
    let rate = |a: u64, b: u64| -> Option<f32> {
        Some((b.checked_sub(a)? as f64 * 1000.0 / ms as f64 / 1024.0).round() as f32)
    };
    Some((rate(prev.down, now.down)?, rate(prev.up, now.up)?))
}

/// Espera hasta el siguiente múltiplo de `every` (más 5 ms de margen), para
/// coincidir con el cambio de segundo que usa el proveedor `time`.
fn delay_to_next(now_ms: u64, every_ms: u32) -> u32 {
    every_ms - (now_ms % u64::from(every_ms)) as u32 + 5
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_from_deltas() {
        let t = |idle, total| CpuTimes { idle, total };
        assert_eq!(cpu_percent(t(0, 0), t(750, 1000)), Some(25.0));
        assert_eq!(cpu_percent(t(100, 1000), t(100, 2000)), Some(100.0));
        assert_eq!(cpu_percent(t(100, 1000), t(1100, 2000)), Some(0.0));
        // Sin tiempo transcurrido o con contadores que retroceden: sin dato.
        assert_eq!(cpu_percent(t(5, 10), t(5, 10)), None);
        assert_eq!(cpu_percent(t(5, 10), t(4, 9)), None);
        // Más ocioso que total (redondeos del sistema): se acota a 0 %.
        assert_eq!(cpu_percent(t(0, 0), t(1200, 1000)), Some(0.0));
    }

    #[test]
    fn memory_used() {
        let gb = 1024 * 1024 * 1024;
        assert_eq!(used(16 * gb, 12 * gb), Some((25.0, 4096.0)));
        assert_eq!(used(0, 0), None);
    }

    #[test]
    fn battery_states() {
        let st = |ac: u8, flag: u8, pct: u8, secs: u32| SYSTEM_POWER_STATUS {
            ACLineStatus: ac,
            BatteryFlag: flag,
            BatteryLifePercent: pct,
            BatteryLifeTime: secs,
            ..Default::default()
        };
        let eq = |a: [f32; 4], b: [f32; 4]| {
            a.iter()
                .zip(b)
                .all(|(x, y)| x == &y || (x.is_nan() && y.is_nan()))
        };
        let nan = f32::NAN;
        // Portátil con batería, sin enchufar, 2 h 30 min.
        assert!(eq(battery(&st(0, 1, 64, 9000)), [64.0, 150.0, 0.0, 0.0]));
        // Enchufado y cargando: Windows no sabe el tiempo.
        assert!(eq(battery(&st(1, 8, 80, u32::MAX)), [80.0, nan, 1.0, 1.0]));
        // Sobremesa: sin batería.
        assert!(eq(
            battery(&st(1, 128, 255, u32::MAX)),
            [nan, nan, 1.0, 0.0]
        ));
        // Windows no sabe nada.
        assert!(eq(
            battery(&st(255, 255, 255, u32::MAX)),
            [nan, nan, nan, nan]
        ));
    }

    #[test]
    fn net_rates() {
        let b = |down, up, ms| NetBytes { down, up, ms };
        // 2 MB bajados y 200 KB subidos en 2 s.
        assert_eq!(
            net_rate(b(0, 0, 1000), b(2 * 1024 * 1024, 200 * 1024, 3000)),
            Some((1024.0, 100.0))
        );
        assert_eq!(net_rate(b(0, 0, 5), b(9, 9, 5)), None, "sin tiempo");
        assert_eq!(net_rate(b(500, 0, 0), b(100, 0, 1000)), None, "retrocede");
    }

    /// Sin widgets que la usen, la red no se lee (ni se carga
    /// `iphlpapi.dll`); con ellos, la primera lectura aún no tiene velocidad.
    #[test]
    fn reads_only_what_is_wanted() {
        let mut p = SystemProvider::new(1000, 0b1111);
        p.update();
        assert!(p.net_prev.is_none());
        assert!(p.num(NET_DOWN).is_nan());
        let mut p = SystemProvider::new(1000, NET_FIELDS);
        p.update();
        assert!(p.net_prev.is_some());
        assert!(p.num(NET_DOWN).is_nan(), "sin velocidad hasta la segunda");
        p.net_prev.as_mut().unwrap().ms -= 1000;
        p.update();
        assert!(p.num(NET_DOWN) >= 0.0 && p.num(NET_UP) >= 0.0);
    }

    #[test]
    fn alignment() {
        assert_eq!(delay_to_next(10_300, 1000), 705);
        assert_eq!(delay_to_next(10_000, 2000), 2005);
    }

    #[test]
    fn first_update_sets_everything() {
        let mut p = SystemProvider::new(1000, 0b1111);
        let (mask, delay) = p.update();
        assert_eq!(mask, (1 << N) - 1);
        assert!((5..=1005).contains(&delay));
        for f in [CPU, MEM, DISK_FREE] {
            assert!((0.0..=100.0).contains(&p.num(f)), "{}", FIELDS[f]);
        }
        assert!(p.num(MEM_MB) > 0.0);
        assert!(!p.get(MEM_MB).is_empty());
    }
}
