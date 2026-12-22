//! Proveedor `media`: la canción que suena (título, artista, álbum) y si
//! está sonando, de la app que Windows considera la sesión actual (la misma
//! que enseña el panel de volumen: Spotify, el navegador, el reproductor…).
//!
//! Va por eventos, sin sondear: Windows avisa (en un hilo suyo) cuando
//! cambia la sesión actual, su canción o su estado, y el aviso solo deja un
//! mensaje (`MSG`) en la ventana principal, que relee en su hilo. Varios
//! avisos seguidos dejan un solo mensaje (`PENDING`).
//!
//! WinRT se usa sin inicializar COM en el hilo principal: basta con que el
//! proceso tenga el apartamento multihilo vivo (`CoIncrementMTAUsage`), que
//! no toca el hilo ni lo que otras partes abren con COM (WIC, el Shell). Lo
//! que carga son bibliotecas compartidas de Windows: sin coste de memoria
//! privada medible (ver `CLAUDE.md`).

use std::sync::atomic::{AtomicBool, Ordering};

use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{CO_MTA_USAGE_COOKIE, CoIncrementMTAUsage};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
use windows::core::HSTRING;

/// Algo cambió en la música: releer (lo procesa `App::media_ready`).
pub const MSG: u32 = WM_APP + 10;
/// Ya hay un `MSG` en la cola: los avisos que llegan mientras tanto no
/// dejan otro.
pub static PENDING: AtomicBool = AtomicBool::new(false);

/// Campos que expone, en el orden de los índices de `widget::Seg::Var`.
pub const FIELDS: &[&str] = &["title", "artist", "album", "playing", "active"];
const TITLE: usize = 0;
const ARTIST: usize = 1;
const ALBUM: usize = 2;
const PLAYING: usize = 3;
const ACTIVE: usize = 4;
const N: usize = FIELDS.len();
/// Lectura de respaldo, por si un aviso se perdiera: una vez por hora.
const FALLBACK_MS: u32 = 3_600_000;
/// Largo máximo de cada texto, en caracteres (los widgets lo recortan con
/// «…» al ancho, pero no hace falta guardar más).
const MAX_CHARS: usize = 200;

pub struct MediaProvider {
    /// Ventana principal, a la que los avisos dejan `MSG`.
    host: isize,
    mgr: Option<Manager>,
    /// La sesión que se vigila, con su app y las marcas de sus avisos.
    session: Option<(Session, HSTRING, i64, i64)>,
    values: [String; N],
    nums: [f32; N],
    fresh: bool,
    _mta: Option<CO_MTA_USAGE_COOKIE>,
}

impl MediaProvider {
    pub fn new(host: HWND) -> Self {
        let host = host.0 as isize;
        let mta = unsafe { CoIncrementMTAUsage() }.ok();
        let mgr = mta.and_then(|_| Manager::RequestAsync().ok()?.join().ok());
        if let Some(m) = &mgr {
            let _ = m.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| {
                notify(host);
                Ok(())
            }));
        }
        Self {
            host,
            mgr,
            session: None,
            values: Default::default(),
            nums: [f32::NAN; N],
            fresh: true,
            _mta: mta,
        }
    }

    pub fn get(&self, field: usize) -> &str {
        &self.values[field]
    }

    pub fn num(&self, field: usize) -> f32 {
        self.nums[field]
    }

    pub fn invalidate(&mut self) {
        self.fresh = true;
    }

    /// Relee la sesión actual y devuelve la máscara de campos que cambiaron
    /// y la espera hasta la lectura de respaldo.
    pub fn update(&mut self) -> (u64, u32) {
        let current = self.mgr.as_ref().and_then(|m| m.GetCurrentSession().ok());
        self.watch(current.as_ref());
        let mut new: [String; N] = Default::default();
        let mut nums = [0.0f32; N];
        if let Some(s) = &current {
            nums[ACTIVE] = 1.0;
            if let Some(p) = s
                .TryGetMediaPropertiesAsync()
                .ok()
                .and_then(|op| op.join().ok())
            {
                let text = |h: windows::core::Result<HSTRING>| {
                    h.map(|h| clean(&h.to_string_lossy())).unwrap_or_default()
                };
                new[TITLE] = text(p.Title());
                new[ARTIST] = text(p.Artist());
                new[ALBUM] = text(p.AlbumTitle());
            }
            let playing = s
                .GetPlaybackInfo()
                .and_then(|i| i.PlaybackStatus())
                .is_ok_and(|st| st == Status::Playing);
            nums[PLAYING] = f32::from(u8::from(playing));
        }
        new[PLAYING] = (nums[PLAYING] as u8).to_string();
        new[ACTIVE] = (nums[ACTIVE] as u8).to_string();
        let mut changed = 0u64;
        for i in 0..N {
            if self.fresh || new[i] != self.values[i] {
                self.values[i] = std::mem::take(&mut new[i]);
                self.nums[i] = nums[i];
                changed |= 1 << i;
            }
        }
        self.fresh = false;
        (changed, FALLBACK_MS)
    }

    /// Vigila los avisos de `current` (la canción y el estado), y deja de
    /// vigilar la sesión anterior si era otra app.
    fn watch(&mut self, current: Option<&Session>) {
        let app = current.and_then(|s| s.SourceAppUserModelId().ok());
        if self.session.as_ref().map(|s| &s.1) == app.as_ref() {
            return;
        }
        if let Some((s, _, a, b)) = self.session.take() {
            let _ = s.RemoveMediaPropertiesChanged(a);
            let _ = s.RemovePlaybackInfoChanged(b);
        }
        let (Some(s), Some(app)) = (current, app) else {
            return;
        };
        let host = self.host;
        let props = s.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
            notify(host);
            Ok(())
        }));
        let state = s.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
            notify(host);
            Ok(())
        }));
        if let (Ok(a), Ok(b)) = (props, state) {
            self.session = Some((s.clone(), app, a, b));
        }
    }
}

impl Drop for MediaProvider {
    fn drop(&mut self) {
        self.watch(None);
        // Los avisos de la sesión actual del gestor se van con él.
        self.mgr = None;
    }
}

/// Desde el hilo del aviso: un solo `MSG` en la cola a la vez.
fn notify(host: isize) {
    if !PENDING.swap(true, Ordering::AcqRel) {
        let ok = unsafe { PostMessageW(Some(HWND(host as *mut _)), MSG, WPARAM(0), LPARAM(0)) };
        if ok.is_err() {
            PENDING.store(false, Ordering::Release);
        }
    }
}

/// Texto de otra app: sin caracteres de control y como mucho `MAX_CHARS`.
fn clean(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MAX_CHARS)
        .collect::<String>()
        .trim()
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_text() {
        assert_eq!(clean("  Canción\n\tNueva "), "Canción  Nueva");
        assert_eq!(clean(&"a".repeat(500)).len(), MAX_CHARS);
    }

    /// Sin música sonando, o con ella: los campos quedan coherentes.
    #[test]
    fn reads_current_session() {
        let mut p = MediaProvider::new(HWND::default());
        let (mask, delay) = p.update();
        assert_eq!(mask, (1 << N) - 1);
        assert_eq!(delay, FALLBACK_MS);
        assert!(matches!(p.get(ACTIVE), "0" | "1"));
        assert!(matches!(p.get(PLAYING), "0" | "1"));
        if p.get(ACTIVE) == "0" {
            assert!(p.get(TITLE).is_empty() && p.num(PLAYING) == 0.0);
        }
        let (mask, _) = p.update();
        assert_eq!(
            mask & !((1 << TITLE) | (1 << ARTIST) | (1 << ALBUM) | (1 << PLAYING)),
            0
        );
    }
}
