//! Proveedor `system`: CPU total, memoria usada y espacio libre del disco C:.
//!
//! Una sola instancia sirve a todos los widgets que lo usan (la CPU se mide
//! como diferencia entre dos lecturas, así que dos instancias darían cifras
//! distintas). Las lecturas se alinean al segundo del reloj, igual que el
//! proveedor `time`, para que el planificador las despache en el mismo
//! despertar.

use std::fmt::Write;

use windows::Win32::Foundation::FILETIME;
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::SystemInformation::{
    GetSystemTimeAsFileTime, GlobalMemoryStatusEx, MEMORYSTATUSEX,
};
use windows::Win32::System::Threading::GetSystemTimes;
use windows::core::w;

/// Campos que expone, en el orden de los índices de `widget::Seg::Var`.
pub const FIELDS: &[&str] = &["cpu", "mem", "mem_mb", "disk_free"];
/// Campos que son porcentajes (0–100): los únicos que admiten `bar` y `ring`.
pub const PERCENT: &[bool] = &[true, true, false, true];
const CPU: usize = 0;
const MEM: usize = 1;
const MEM_MB: usize = 2;
const DISK_FREE: usize = 3;
const N: usize = FIELDS.len();

/// Tiempos acumulados del sistema, en unidades de 100 ns.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct CpuTimes {
    idle: u64,
    total: u64,
}

pub struct SystemProvider {
    every_ms: u32,
    nums: [f32; N],
    values: [String; N],
    prev: Option<CpuTimes>,
    /// Marcar todos los campos como cambiados en la próxima lectura.
    fresh: bool,
}

impl SystemProvider {
    pub fn new(every_ms: u32) -> Self {
        Self {
            every_ms,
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
    fn alignment() {
        assert_eq!(delay_to_next(10_300, 1000), 705);
        assert_eq!(delay_to_next(10_000, 2000), 2005);
    }

    #[test]
    fn first_update_sets_everything() {
        let mut p = SystemProvider::new(1000);
        let (mask, delay) = p.update();
        assert_eq!(mask, 0b1111);
        assert!((5..=1005).contains(&delay));
        for f in [CPU, MEM, DISK_FREE] {
            assert!((0.0..=100.0).contains(&p.num(f)), "{}", FIELDS[f]);
        }
        assert!(p.num(MEM_MB) > 0.0);
        assert!(!p.get(MEM_MB).is_empty());
    }
}
