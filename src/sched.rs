//! Planificador central: una lista de vencimientos y un único temporizador de
//! Win32 armado al más próximo. Sin tareas no hay temporizador y el proceso
//! no despierta.

/// Tolerancia al comparar vencimientos: `GetTickCount64` avanza a saltos de
/// ~15,6 ms, así que un vencimiento «casi alcanzado» se da por cumplido.
pub const SLACK_MS: u64 = 16;

#[derive(Default)]
pub struct Scheduler {
    /// (fuente de datos, vencimiento en ms de `GetTickCount64`)
    tasks: Vec<(usize, u64)>,
}

impl Scheduler {
    pub fn set(&mut self, src: usize, now: u64, delay_ms: u32) {
        let due = now + u64::from(delay_ms);
        match self.tasks.iter_mut().find(|(s, _)| *s == src) {
            Some(t) => t.1 = due,
            None => self.tasks.push((src, due)),
        }
    }

    /// Fuentes vencidas en `now`, en orden de registro.
    pub fn due(&self, now: u64) -> impl Iterator<Item = usize> + '_ {
        self.tasks
            .iter()
            .filter(move |(_, due)| *due <= now + SLACK_MS)
            .map(|(s, _)| *s)
    }

    /// Milisegundos hasta el próximo vencimiento, o `None` si no hay tareas.
    pub fn next_delay(&self, now: u64) -> Option<u32> {
        self.tasks
            .iter()
            .map(|(_, due)| due.saturating_sub(now).clamp(1, u64::from(u32::MAX - 1)) as u32)
            .min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn earliest_wins() {
        let mut s = Scheduler::default();
        assert_eq!(s.next_delay(0), None);
        s.set(0, 100, 1000);
        s.set(1, 100, 300);
        assert_eq!(s.next_delay(100), Some(300));
        assert_eq!(s.due(395).collect::<Vec<_>>(), vec![1]);
        s.set(1, 400, 5000);
        assert_eq!(s.next_delay(400), Some(700));
        assert_eq!(s.tasks.len(), 2);
    }
}
