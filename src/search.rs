//! Ventana de un widget de acción (el buscador): aparece encima de todo con
//! su atajo, recibe el teclado y se destruye al cerrarse.
//!
//! Mientras está cerrada no existe: ni ventana, ni DIB, ni lista de
//! aplicaciones. Al abrirse se dibuja entera en cada tecla (solo hay trabajo
//! mientras el usuario escribe) y no tiene temporizadores: el cursor de
//! texto no parpadea, para no despertar al proceso.
//!
//! La DIB tiene el tamaño del widget, pero al compositor solo se entrega la
//! parte de arriba que hace falta: el campo de texto y las filas que haya.
//! Así la ventana crece y encoge con los resultados sin rehacer la DIB.

use std::collections::HashMap;
use std::path::PathBuf;

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

use crate::apps::{self, AppItem};
use crate::icons;
use crate::view::{Canvas, Gfx, panel_geometry};
use crate::widget::{Node, Style, Widget};

pub const ACTION_CLASS: PCWSTR = w!("HarusakaAction");

// --- Tema del buscador (DIP) ------------------------------------------------

const PADDING: f32 = 16.0;
/// Alto de la zona del campo de texto.
const INPUT_H: f32 = 56.0;
const ROW_H: f32 = 36.0;
/// Margen lateral de las filas y radio de la fila elegida.
const ROW_INSET: f32 = 8.0;
const ROW_RADIUS: f32 = 8.0;
const CARET_W: f32 = 2.0;
/// Separación entre el icono y el nombre.
const ICON_GAP: f32 = 10.0;
/// Delante de otras ventanas el fondo desenfocado de escritorio no
/// correspondería con lo que hay detrás: tinte oscuro casi opaco.
const SEARCH_BG: D2D1_COLOR_F = D2D1_COLOR_F {
    r: 0.08,
    g: 0.09,
    b: 0.11,
    a: 0.94,
};
const SELECTED: D2D1_COLOR_F = D2D1_COLOR_F {
    r: 0.91,
    g: 0.38,
    b: 0.55,
    a: 0.28,
};
/// Fondo del texto seleccionado: el mismo rosa que la fila elegida, más
/// visible.
const HIGHLIGHT: D2D1_COLOR_F = D2D1_COLOR_F {
    r: 0.91,
    g: 0.38,
    b: 0.55,
    a: 0.5,
};
/// Pista en la fila elegida de recientes.
const FORGET_HINT: &str = "Supr: quitar";
/// Caracteres de la búsqueda, como máximo.
const MAX_QUERY: usize = 256;

/// Teclas que no escriben (`WM_KEYDOWN`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    Delete,
}

/// Teclas modificadoras pulsadas con una tecla o un clic.
#[derive(Clone, Copy, Debug, Default)]
pub struct Mods {
    pub ctrl: bool,
    pub shift: bool,
}

/// Lo que llega del procedimiento de ventana.
#[derive(Clone, Copy, Debug)]
pub enum Event {
    /// `WM_CHAR`: una unidad UTF-16.
    Char(u16),
    /// Una tecla y sus modificadoras.
    Key(Key, Mods),
    /// Clic en `(x, y)` (píxeles de la ventana), y si Shift estaba pulsada.
    Click(i32, i32, bool),
    /// El ratón se movió a `x` con el botón izquierdo pulsado.
    Drag(i32),
    /// La ventana perdió el foco.
    Deactivate,
}

/// Qué hacer después de un evento.
#[derive(Debug, PartialEq)]
pub enum Outcome {
    Keep,
    Close,
    /// Cerrar y abrir este destino (aplicación o URL).
    Open(apps::Launch),
}

pub struct Search {
    c: Canvas,
    /// Tamaño del widget: el máximo que puede ocupar la ventana.
    full: SIZE,
    bg: ID2D1SolidColorBrush,
    selected: ID2D1SolidColorBrush,
    /// Fondo del texto seleccionado.
    highlight: ID2D1SolidColorBrush,
    placeholder: String,
    /// `None` si el widget no tiene `list`.
    max: Option<usize>,
    /// Filas que caben en el alto del widget.
    fit: usize,
    web: Option<String>,
    apps: Vec<AppItem>,
    recent: Vec<AppItem>,
    recent_path: Option<PathBuf>,
    /// Caché de iconos (ver `icons`), si existe, y los ya leídos de ella.
    icons: Option<icons::Cache>,
    icon_px: u32,
    pixels: HashMap<String, Option<Vec<u32>>>,
    /// Lupa de la fila de la web (Segoe Fluent Icons), si hay iconos.
    glyph: Option<IDWriteTextLayout>,
    field: TextField,
    /// El último clic fue en el texto: arrastrar selecciona.
    dragging: bool,
    /// Desplazamiento del texto hacia la izquierda, para que se vea el cursor.
    scroll: f32,
    /// Primera mitad de un par sustituto UTF-16 recibida por `WM_CHAR`.
    high: Option<u16>,
    /// Aplicaciones que casan, en orden (con la búsqueda vacía, las recientes).
    hits: Vec<usize>,
    /// Fila elegida (las de `hits` y, al final, la de la web).
    sel: usize,
    /// Alto de línea de los estilos `title`, `body` y `caption`, en píxeles.
    title_h: f32,
    body_h: f32,
    caption_h: f32,
    wide: Vec<u16>,
}

impl Drop for Search {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.c.hwnd);
        }
    }
}

impl Search {
    /// Crea la ventana, la muestra encima con el foco del teclado y lee las
    /// aplicaciones (si el widget tiene `list`).
    pub fn open(gfx: &Gfx, widget: &Widget) -> Result<Self> {
        let action = widget.action.as_ref().expect("widget de acción");
        let mut placeholder = String::new();
        let mut max = None;
        for n in &widget.nodes {
            match n {
                Node::Input { placeholder: p } => placeholder = p.clone(),
                Node::List { max: m, .. } => max = Some(*m),
                _ => {}
            }
        }
        let scale = gfx.scale();
        let full = SIZE {
            cx: (widget.w * scale).round() as i32,
            cy: (widget.h * scale).round() as i32,
        };
        let pos = place(full);
        let list_h = full.cy as f32 - gfx.px(INPUT_H) - 2.0 * gfx.px(ROW_INSET);
        let fit = (list_h / gfx.px(ROW_H)).floor().max(0.0) as usize;
        let icon_px = (icons::ICON_DIP * scale).round() as u32;
        unsafe {
            let instance = GetModuleHandleW(None)?;
            let title = HSTRING::from(widget.name.as_str());
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                ACTION_CLASS,
                &title,
                WS_POPUP,
                pos.x,
                pos.y,
                full.cx,
                full.cy,
                None,
                None,
                Some(instance.into()),
                None,
            )?;
            let c = match Canvas::new(gfx, hwnd, full, pos) {
                Ok(c) => c,
                Err(e) => {
                    let _ = DestroyWindow(hwnd);
                    return Err(e);
                }
            };
            // A partir de aquí, `Drop` destruye la ventana ante un error.
            let rt = &c.t.rt;
            let bg = rt.CreateSolidColorBrush(&SEARCH_BG, None)?;
            let selected = rt.CreateSolidColorBrush(&SELECTED, None)?;
            let highlight = rt.CreateSolidColorBrush(&HIGHLIGHT, None)?;
            let recent_path = apps::recent_path().filter(|_| max.is_some());
            let recent = recent_path
                .as_deref()
                .map(apps::read_recent)
                .unwrap_or_default();
            let mut s = Self {
                c,
                full,
                bg,
                selected,
                highlight,
                placeholder,
                max,
                fit,
                web: action.web.clone(),
                // Hasta que llegue la lista, las recientes guardadas.
                apps: recent.clone(),
                recent,
                recent_path,
                icons: max.and_then(|_| icons::Cache::open(icon_px)),
                icon_px,
                pixels: HashMap::new(),
                glyph: None,
                field: TextField::default(),
                dragging: false,
                scroll: 0.0,
                high: None,
                hits: Vec::new(),
                sel: 0,
                title_h: 0.0,
                body_h: 0.0,
                caption_h: 0.0,
                wide: Vec::new(),
            };
            s.title_h = s.line_height(gfx, Style::Title)?;
            s.body_h = s.line_height(gfx, Style::Body)?;
            s.caption_h = s.line_height(gfx, Style::Caption)?;
            if s.icons.is_some() {
                s.glyph = search_glyph(gfx, s.icon_px as f32 * 0.7).ok();
            }
            s.research();
            s.paint(gfx)?;
            let _ = ShowWindow(hwnd, SW_SHOW);
            // Lo permite Windows: el proceso acaba de recibir el atajo.
            let _ = SetForegroundWindow(hwnd);
            // Se leen después de mostrar la ventana, que así aparece antes:
            // con la búsqueda vacía solo se ven las recientes, ya guardadas.
            if s.max.is_some() {
                let list = apps::load(s.icon_px);
                // Si el hijo falla, al menos quedan las recientes.
                if !list.is_empty() {
                    let before = s.shown();
                    s.apps = list;
                    s.research();
                    if s.shown() != before {
                        s.paint(gfx)?;
                    }
                }
            }
            Ok(s)
        }
    }

    pub fn hwnd(&self) -> HWND {
        self.c.hwnd
    }

    pub fn handle(&mut self, gfx: &Gfx, ev: Event) -> Result<Outcome> {
        let rows = self.rows();
        let mut edited = false;
        match ev {
            Event::Deactivate => return Ok(Outcome::Close),
            Event::Key(Key::Up | Key::Down, _) if rows == 0 => return Ok(Outcome::Keep),
            Event::Key(Key::Up, _) => self.sel = (self.sel + rows - 1) % rows,
            Event::Key(Key::Down, _) => self.sel = (self.sel + 1) % rows,
            Event::Key(Key::Left, m) => self.field.arrow(false, m.ctrl, m.shift),
            Event::Key(Key::Right, m) => self.field.arrow(true, m.ctrl, m.shift),
            Event::Key(Key::Home, m) => self.field.move_to(0, m.shift),
            Event::Key(Key::End, m) => self.field.move_to(self.field.text.len(), m.shift),
            // Con la búsqueda vacía, Supr quita la app elegida de recientes.
            Event::Key(Key::Delete, _) if self.field.text.is_empty() => {
                if !self.forget_recent() {
                    return Ok(Outcome::Keep);
                }
            }
            Event::Key(Key::Delete, m) => edited = self.field.delete(m.ctrl),
            Event::Click(x, y, shift) => {
                self.dragging = false;
                if (y as f32) < gfx.px(INPUT_H) {
                    let pos = self.text_pos_at(gfx, x as f32)?;
                    self.field.move_to(pos, shift);
                    self.dragging = true;
                } else {
                    return Ok(match self.row_at(gfx, y) {
                        Some(r) => self.activate(r),
                        None => Outcome::Keep,
                    });
                }
            }
            // Arrastrar tras un clic en el texto lo selecciona.
            Event::Drag(x) => {
                if !self.dragging {
                    return Ok(Outcome::Keep);
                }
                let pos = self.text_pos_at(gfx, x as f32)?;
                if pos == self.field.caret {
                    return Ok(Outcome::Keep);
                }
                self.field.move_to(pos, true);
            }
            Event::Char(u) => match u {
                0x1B => return Ok(Outcome::Close),
                0x0D => return Ok(self.activate(self.sel)),
                // Retroceso; con Ctrl (0x7F), la palabra anterior.
                0x08 => edited = self.field.backspace(false),
                0x7F => edited = self.field.backspace(true),
                // Ctrl+A.
                0x01 => self.field.select_all(),
                // Ctrl+C y Ctrl+X.
                0x03 | 0x18 => {
                    let Some(text) = self.field.selected() else {
                        return Ok(Outcome::Keep);
                    };
                    copy(self.c.hwnd, text);
                    if u == 0x03 {
                        return Ok(Outcome::Keep);
                    }
                    edited = self.field.delete_selection();
                }
                // Ctrl+V.
                0x16 => edited = paste().is_some_and(|t| self.field.insert_str(&t)),
                0xD800..=0xDBFF => {
                    self.high = Some(u);
                    return Ok(Outcome::Keep);
                }
                _ if u < 0x20 => return Ok(Outcome::Keep),
                _ => {
                    let c = match self.high.take() {
                        Some(h) => char::decode_utf16([h, u]).next(),
                        None => char::decode_utf16([u]).next(),
                    };
                    match c {
                        Some(Ok(c)) if self.field.insert(c) => edited = true,
                        _ => return Ok(Outcome::Keep),
                    }
                }
            },
        }
        if edited {
            self.research();
        }
        self.paint(gfx)?;
        Ok(Outcome::Keep)
    }

    fn query(&self) -> &str {
        self.field.text.trim()
    }

    fn research(&mut self) {
        self.sel = 0;
        let Some(max) = self.max else {
            return;
        };
        if self.query().is_empty() {
            apps::recent_hits(&self.apps, &self.recent, max.min(self.fit), &mut self.hits);
            return;
        }
        // Que la fila de la web quepa siempre.
        let limit = max.min(self.fit.saturating_sub(usize::from(self.web.is_some())));
        let q = apps::fold(self.query());
        apps::search(&self.apps, &self.recent, &q, limit, &mut self.hits);
    }

    /// Destinos de las filas de aplicaciones que se ven.
    fn shown(&self) -> Vec<String> {
        self.hits
            .iter()
            .map(|&i| apps::app(&self.apps[i]))
            .map(|l| format!("{l:?}"))
            .collect()
    }

    fn has_web(&self) -> bool {
        self.web.is_some() && self.max.is_some() && !self.query().is_empty()
    }

    /// Filas visibles: aplicaciones y, al final, la búsqueda web.
    fn rows(&self) -> usize {
        (self.hits.len() + usize::from(self.has_web())).min(self.fit)
    }

    fn activate(&mut self, row: usize) -> Outcome {
        if let Some(&i) = self.hits.get(row) {
            let item = self.apps[i].clone();
            if let Some(path) = &self.recent_path {
                apps::push_recent(path, &mut self.recent, &item);
            }
            return Outcome::Open(apps::app(&item));
        }
        match &self.web {
            Some(t) if row == self.hits.len() && self.has_web() => {
                Outcome::Open(apps::web(t, self.query()))
            }
            _ => Outcome::Keep,
        }
    }

    fn row_at(&self, gfx: &Gfx, y: i32) -> Option<usize> {
        let top = gfx.px(INPUT_H) + gfx.px(ROW_INSET);
        let y = y as f32 - top;
        if y < 0.0 {
            return None;
        }
        let r = (y / gfx.px(ROW_H)) as usize;
        (r < self.rows()).then_some(r)
    }

    /// Compone los iconos de las filas de aplicaciones sobre la DIB, encima
    /// de lo que ha dibujado Direct2D (sin bitmaps de Direct2D: ver `icons`).
    fn blend_icons(&mut self, gfx: &Gfx, top: f32, n_rows: usize) {
        let Some(cache) = &self.icons else {
            return;
        };
        let px = cache.px() as usize;
        let (w, h) = (self.full.cx as usize, self.full.cy as usize);
        // SAFETY: `bits` es la DIB de la ventana, de `w × h` píxeles, y nadie
        // más la toca mientras se pinta (Direct2D ya terminó con `EndDraw`).
        let dib = unsafe { std::slice::from_raw_parts_mut(self.c.bits, w * h) };
        let x = gfx.px(PADDING).round() as i32;
        let row_h = gfx.px(ROW_H);
        for (k, &i) in self.hits.iter().take(n_rows).enumerate() {
            let Some(Some(icon)) = self.pixels.get(&self.apps[i].target) else {
                continue;
            };
            let y = (top + k as f32 * row_h + (row_h - px as f32) / 2.0).round() as i32;
            icons::blend(dib, w, x, y, icon, px);
        }
    }
    /// Con la búsqueda vacía: quita de recientes la app de la fila elegida y
    /// la guarda. `false` si no había ninguna.
    fn forget_recent(&mut self) -> bool {
        let Some(&i) = self.hits.get(self.sel) else {
            return false;
        };
        let target = self.apps[i].target.clone();
        let Some(path) = &self.recent_path else {
            return false;
        };
        apps::forget_recent(path, &mut self.recent, &target);
        // La elección se queda en el mismo sitio (o en la última fila).
        let sel = self.sel;
        self.research();
        self.sel = sel.min(self.rows().saturating_sub(1));
        true
    }

    /// Posición (de byte) del texto bajo la coordenada `x` de la ventana.
    fn text_pos_at(&mut self, gfx: &Gfx, x: f32) -> Result<usize> {
        if self.field.text.is_empty() {
            return Ok(0);
        }
        let text = self.field.text.clone();
        let layout = self.layout(gfx, Style::Title, &text)?;
        let local = x - gfx.px(PADDING) + self.scroll;
        let (mut trailing, mut inside) = (BOOL(0), BOOL(0));
        let mut m = DWRITE_HIT_TEST_METRICS::default();
        unsafe { layout.HitTestPoint(local, 1.0, &mut trailing, &mut inside, &mut m)? };
        let pos = m.textPosition as usize
            + if trailing.as_bool() {
                m.length as usize
            } else {
                0
            };
        Ok(self.field.byte_at_utf16(pos))
    }

    /// La caché de iconos se acaba de escribir (la primera vez, o porque
    /// cambiaron las aplicaciones): se vuelve a abrir y se repinta con los
    /// iconos que falten.
    pub fn icons_ready(&mut self, gfx: &Gfx) -> Result<()> {
        if self.max.is_none() {
            return Ok(());
        }
        let Some(cache) = icons::Cache::open(self.icon_px) else {
            return Ok(());
        };
        self.icons = Some(cache);
        self.pixels.clear();
        if self.glyph.is_none() {
            self.glyph = search_glyph(gfx, self.icon_px as f32 * 0.7).ok();
        }
        self.paint(gfx)
    }

    fn line_height(&mut self, gfx: &Gfx, style: Style) -> Result<f32> {
        let layout = self.layout(gfx, style, "Ag")?;
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe { layout.GetMetrics(&mut m)? };
        Ok(m.height.ceil())
    }

    fn layout(&mut self, gfx: &Gfx, style: Style, s: &str) -> Result<IDWriteTextLayout> {
        self.wide.clear();
        self.wide.extend(s.encode_utf16());
        unsafe {
            gfx.dw
                .CreateTextLayout(&self.wide, &gfx.formats[style as usize], f32::MAX, f32::MAX)
        }
    }

    /// Dibuja la ventana entera, con el alto justo para lo que se ve, y la
    /// entrega al compositor.
    fn paint(&mut self, gfx: &Gfx) -> Result<()> {
        let w = self.full.cx as f32;
        let pad = gfx.px(PADDING);
        let input_h = gfx.px(INPUT_H);
        let (inset, row_h) = (gfx.px(ROW_INSET), gfx.px(ROW_H));
        let n_rows = self.rows();
        let h = if n_rows == 0 {
            input_h
        } else {
            input_h + 2.0 * inset + n_rows as f32 * row_h
        };
        let size = SIZE {
            cx: self.full.cx,
            cy: (h.ceil() as i32).min(self.full.cy),
        };
        let panel = panel_geometry(gfx, size)?.0;

        // Fuera del préstamo del render target: crean layouts de texto.
        let empty = self.field.text.is_empty();
        let (text, style) = if empty {
            (self.placeholder.clone(), Style::Caption)
        } else {
            (self.field.text.clone(), Style::Title)
        };
        let typed = self.layout(gfx, style, &text)?;
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe { typed.GetMetrics(&mut m)? };
        let text_w = m.widthIncludingTrailingWhitespace;
        let line_h = if empty { m.height } else { self.title_h };
        // Coordenada x, dentro del texto, de una posición UTF-16.
        let x_at = |pos: usize| -> Result<f32> {
            let (mut x, mut y) = (0.0, 0.0);
            let mut hm = DWRITE_HIT_TEST_METRICS::default();
            unsafe { typed.HitTestTextPosition(pos as u32, false, &mut x, &mut y, &mut hm)? };
            Ok(x)
        };
        let caret_in_text = if empty {
            0.0
        } else {
            x_at(self.field.utf16_caret())?
        };
        // Tramo seleccionado, en coordenadas del texto.
        let selection = match self.field.selection() {
            Some(r) if !empty => Some((
                x_at(self.field.utf16_at(r.start))?,
                x_at(self.field.utf16_at(r.end))?,
            )),
            _ => None,
        };
        // Desplaza el texto lo justo para que el cursor quede a la vista.
        let avail = w - 2.0 * pad - gfx.px(CARET_W);
        if caret_in_text - self.scroll > avail {
            self.scroll = caret_in_text - avail;
        }
        if caret_in_text < self.scroll {
            self.scroll = caret_in_text;
        }
        self.scroll = self.scroll.min((text_w - avail).max(0.0)).max(0.0);
        let shift = if empty { 0.0 } else { self.scroll };
        let ty = ((input_h - line_h) / 2.0).round();

        // Iconos de las filas que se ven, leídos de la caché una sola vez.
        if let Some(cache) = self.icons.as_mut() {
            for &i in self.hits.iter().take(n_rows) {
                let target = &self.apps[i].target;
                if !self.pixels.contains_key(target) {
                    let p = cache.read(target);
                    self.pixels.insert(target.clone(), p);
                }
            }
        }
        let text_x = if self.icons.is_some() {
            pad + self.icon_px as f32 + gfx.px(ICON_GAP)
        } else {
            pad
        };

        let mut rows: Vec<IDWriteTextLayout> = Vec::with_capacity(n_rows);
        for k in 0..self.hits.len().min(n_rows) {
            let name = self.apps[self.hits[k]].name.clone();
            let l = self.layout(gfx, Style::Body, &name)?;
            rows.push(l);
        }
        if self.has_web() && rows.len() < n_rows {
            let label = format!("Buscar «{}» en la web", self.query());
            let l = self.layout(gfx, Style::Body, &label)?;
            rows.push(l);
        }
        // Con la búsqueda vacía, las filas son recientes: la elegida dice
        // cómo quitarla. (layout, ancho)
        let hint = if self.query().is_empty() && self.sel < self.hits.len().min(n_rows) {
            let l = self.layout(gfx, Style::Caption, FORGET_HINT)?;
            let mut hm = DWRITE_TEXT_METRICS::default();
            unsafe { l.GetMetrics(&mut hm)? };
            Some((l, hm.width.ceil()))
        } else {
            None
        };
        let caption_h = self.caption_h;

        let t = &self.c.t;
        let rt = &t.rt;
        unsafe {
            rt.BeginDraw();
            rt.Clear(None);
            rt.FillGeometry(&panel, &self.bg, None);
            rt.DrawGeometry(&panel, &t.edge, 1.0, None);

            // Campo de texto.
            let field = D2D_RECT_F {
                left: pad,
                top: 0.0,
                right: w - pad,
                bottom: input_h,
            };
            rt.PushAxisAlignedClip(&field, D2D1_ANTIALIAS_MODE_ALIASED);
            if let Some((x0, x1)) = selection {
                rt.FillRectangle(
                    &D2D_RECT_F {
                        left: (pad + x0 - shift).round(),
                        top: ty,
                        right: (pad + x1 - shift).round(),
                        bottom: ty + self.title_h,
                    },
                    &self.highlight,
                );
            }
            rt.DrawTextLayout(
                windows_numerics::Vector2 {
                    x: pad - shift,
                    y: ty,
                },
                &typed,
                &t.brushes[style as usize],
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
            let caret_x = (pad + caret_in_text - shift).round();
            rt.FillRectangle(
                &D2D_RECT_F {
                    left: caret_x,
                    top: ty + 2.0,
                    right: caret_x + gfx.px(CARET_W),
                    bottom: ty + self.title_h - 2.0,
                },
                &t.accent,
            );
            rt.PopAxisAlignedClip();

            // Resultados, con una línea de separación si hay alguno.
            if !rows.is_empty() {
                rt.FillRectangle(
                    &D2D_RECT_F {
                        left: pad,
                        top: input_h - 1.0,
                        right: w - pad,
                        bottom: input_h,
                    },
                    &t.edge,
                );
            }
            let mut y = input_h + inset;
            for (k, layout) in rows.iter().enumerate() {
                let row = D2D_RECT_F {
                    left: inset,
                    top: y,
                    right: w - inset,
                    bottom: y + row_h,
                };
                if k == self.sel {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: row,
                            radiusX: gfx.px(ROW_RADIUS),
                            radiusY: gfx.px(ROW_RADIUS),
                        },
                        &self.selected,
                    );
                }
                let is_web = k >= self.hits.len();
                let brush = &t.brushes[if is_web { Style::Caption } else { Style::Body } as usize];
                // La pista, a la derecha de la fila elegida; el nombre se
                // corta antes de llegar a ella.
                let mut name_right = w - pad;
                if let (true, Some((hl, hw))) = (k == self.sel, &hint) {
                    let hx = (w - pad - hw).round();
                    rt.DrawTextLayout(
                        windows_numerics::Vector2 {
                            x: hx,
                            y: y + ((row_h - caption_h) / 2.0).round(),
                        },
                        hl,
                        &t.brushes[Style::Caption as usize],
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                    );
                    name_right = hx - gfx.px(ICON_GAP);
                }
                rt.PushAxisAlignedClip(
                    &D2D_RECT_F {
                        left: pad,
                        right: name_right,
                        ..row
                    },
                    D2D1_ANTIALIAS_MODE_ALIASED,
                );
                rt.DrawTextLayout(
                    windows_numerics::Vector2 {
                        x: text_x,
                        y: y + ((row_h - self.body_h) / 2.0).round(),
                    },
                    layout,
                    brush,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                );
                if let (true, Some(glyph)) = (is_web, &self.glyph) {
                    let mut gm = DWRITE_TEXT_METRICS::default();
                    glyph.GetMetrics(&mut gm)?;
                    let slot = self.icon_px as f32;
                    rt.DrawTextLayout(
                        windows_numerics::Vector2 {
                            x: (pad + (slot - gm.width) / 2.0).round(),
                            y: (y + (row_h - gm.height) / 2.0).round(),
                        },
                        glyph,
                        brush,
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                    );
                }
                rt.PopAxisAlignedClip();
                y += row_h;
            }
            rt.EndDraw(None, None)?;
        }
        self.blend_icons(gfx, input_h + inset, n_rows);
        // Solo la parte de arriba de la DIB: la ventana toma ese tamaño.
        self.c.size = size;
        self.c.present(None)
    }
}

/// Texto del campo con su cursor y, si hay selección, su otro extremo
/// (índices de byte, siempre en el límite de un carácter).
#[derive(Default)]
struct TextField {
    text: String,
    caret: usize,
    /// Donde empezó la selección; el cursor es el extremo que se mueve.
    anchor: Option<usize>,
}

impl TextField {
    /// Lo seleccionado, si hay algo.
    fn selection(&self) -> Option<std::ops::Range<usize>> {
        let a = self.anchor.filter(|&a| a != self.caret)?;
        Some(a.min(self.caret)..a.max(self.caret))
    }

    fn selected(&self) -> Option<&str> {
        self.selection().map(|r| &self.text[r])
    }

    /// Lleva el cursor a `pos`; con `extend`, amplía (o empieza) la
    /// selección, y sin él la quita.
    fn move_to(&mut self, pos: usize, extend: bool) {
        if extend {
            self.anchor.get_or_insert(self.caret);
        } else {
            self.anchor = None;
        }
        self.caret = pos;
    }

    fn select_all(&mut self) {
        self.anchor = Some(0);
        self.caret = self.text.len();
    }

    /// Borra lo seleccionado. `false` si no había selección.
    fn delete_selection(&mut self) -> bool {
        let sel = self.selection();
        self.anchor = None;
        let Some(r) = sel else {
            return false;
        };
        self.caret = r.start;
        self.text.replace_range(r, "");
        true
    }

    /// Escribe `c` en el cursor, en lugar de lo seleccionado. `false` si no
    /// cambió nada (se llegó al máximo y no había selección).
    fn insert(&mut self, c: char) -> bool {
        let replaced = self.delete_selection();
        if self.text.chars().count() >= MAX_QUERY {
            return replaced;
        }
        self.text.insert(self.caret, c);
        self.caret += c.len_utf8();
        true
    }

    /// Pega `s` en el cursor, en lugar de lo seleccionado: cada grupo de
    /// espacios, tabuladores o saltos de línea queda en un espacio, sin otros
    /// caracteres de control, hasta el máximo.
    fn insert_str(&mut self, s: &str) -> bool {
        let mut any = self.delete_selection();
        let mut prev_space = false;
        for c in s.chars() {
            let space = c.is_whitespace();
            if (space && prev_space) || (!space && c.is_control()) {
                continue;
            }
            prev_space = space;
            let c = if space { ' ' } else { c };
            if !self.insert(c) {
                break;
            }
            any = true;
        }
        any
    }

    /// Posición a la izquierda del cursor: un carácter o, con `word`, el
    /// principio de la palabra (saltando antes los espacios).
    fn left(&self, word: bool) -> usize {
        let before = &self.text[..self.caret];
        if !word {
            return before.char_indices().next_back().map_or(0, |(i, _)| i);
        }
        let t = before.trim_end();
        t.char_indices()
            .rev()
            .find(|(_, c)| c.is_whitespace())
            .map_or(0, |(i, c)| i + c.len_utf8())
    }

    /// Posición a la derecha: un carácter o, con `word`, el principio de la
    /// palabra siguiente (como en los cuadros de texto de Windows).
    fn right(&self, word: bool) -> usize {
        let after = &self.text[self.caret..];
        if !word {
            return after
                .chars()
                .next()
                .map_or(self.caret, |c| self.caret + c.len_utf8());
        }
        let end_word = after.find(char::is_whitespace).unwrap_or(after.len());
        let rest = &after[end_word..];
        self.caret + end_word + (rest.len() - rest.trim_start().len())
    }

    /// Flecha izquierda o derecha (`right`), con Ctrl (`word`) y Shift
    /// (`extend`). Sin Shift ni Ctrl y con selección, el cursor va al extremo
    /// de la selección de ese lado, como en los cuadros de texto de Windows.
    fn arrow(&mut self, right: bool, word: bool, extend: bool) {
        if let (false, false, Some(r)) = (extend, word, self.selection()) {
            self.move_to(if right { r.end } else { r.start }, false);
            return;
        }
        let pos = if right {
            self.right(word)
        } else {
            self.left(word)
        };
        self.move_to(pos, extend);
    }

    /// Borra hacia atrás (o lo seleccionado). `false` si no había nada.
    fn backspace(&mut self, word: bool) -> bool {
        if self.delete_selection() {
            return true;
        }
        let from = self.left(word);
        self.text.replace_range(from..self.caret, "");
        let changed = from != self.caret;
        self.caret = from;
        changed
    }

    /// Borra hacia delante (Supr), o lo seleccionado. `false` si no había
    /// nada.
    fn delete(&mut self, word: bool) -> bool {
        if self.delete_selection() {
            return true;
        }
        let to = self.right(word);
        self.text.replace_range(self.caret..to, "");
        to != self.caret
    }

    /// Una posición de byte en unidades UTF-16, como las cuenta DirectWrite.
    fn utf16_at(&self, pos: usize) -> usize {
        self.text[..pos].encode_utf16().count()
    }

    fn utf16_caret(&self) -> usize {
        self.utf16_at(self.caret)
    }

    /// La posición de byte de `pos` unidades UTF-16.
    fn byte_at_utf16(&self, pos: usize) -> usize {
        let mut units = 0;
        for (i, c) in self.text.char_indices() {
            if units >= pos {
                return i;
            }
            units += c.len_utf16();
        }
        self.text.len()
    }
}

/// Texto del portapapeles, si lo hay (como mucho unos miles de caracteres:
/// el campo admite `MAX_QUERY`).
fn paste() -> Option<String> {
    use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
    use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    use windows::Win32::System::Ole::CF_UNICODETEXT;
    unsafe {
        OpenClipboard(None).ok()?;
        let text = (|| {
            let h = GetClipboardData(u32::from(CF_UNICODETEXT.0)).ok()?;
            let global = HGLOBAL(h.0);
            let p = GlobalLock(global) as *const u16;
            if p.is_null() {
                return None;
            }
            let units = (GlobalSize(global) / 2).min(4 * MAX_QUERY);
            let slice = std::slice::from_raw_parts(p, units);
            let end = slice.iter().position(|&u| u == 0).unwrap_or(units);
            let s = String::from_utf16_lossy(&slice[..end]);
            let _ = GlobalUnlock(global);
            Some(s)
        })();
        let _ = CloseClipboard();
        text
    }
}

/// Pone `text` en el portapapeles. `owner` es la ventana del buscador: sin
/// dueño, Windows rechaza el contenido. El texto queda en el portapapeles
/// aunque la ventana se cierre (no se usa el renderizado diferido).
fn copy(owner: HWND, text: &str) {
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
    use windows::Win32::System::Ole::CF_UNICODETEXT;
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    wide.push(0);
    unsafe {
        if OpenClipboard(Some(owner)).is_err() {
            return;
        }
        let _ = EmptyClipboard();
        if let Ok(global) = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2) {
            let p = GlobalLock(global) as *mut u16;
            let mut handed = false;
            if !p.is_null() {
                std::ptr::copy_nonoverlapping(wide.as_ptr(), p, wide.len());
                let _ = GlobalUnlock(global);
                // Si sale bien, el portapapeles se queda la memoria.
                handed =
                    SetClipboardData(u32::from(CF_UNICODETEXT.0), Some(HANDLE(global.0))).is_ok();
            }
            if !handed {
                let _ = GlobalFree(Some(global));
            }
        }
        let _ = CloseClipboard();
    }
}

/// Lupa (U+E721 de Segoe Fluent Icons, la fuente de iconos de Windows 11)
/// para la fila de la búsqueda web. Es texto: no cuesta un bitmap.
fn search_glyph(gfx: &Gfx, size: f32) -> Result<IDWriteTextLayout> {
    unsafe {
        let format = gfx.dw.CreateTextFormat(
            w!("Segoe Fluent Icons"),
            None,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            w!(""),
        )?;
        let glyph: Vec<u16> = "\u{E721}".encode_utf16().collect();
        gfx.dw.CreateTextLayout(&glyph, &format, f32::MAX, f32::MAX)
    }
}

/// En el monitor del ratón, centrado en horizontal y a un cuarto de la
/// altura del área de trabajo.
fn place(size: SIZE) -> POINT {
    unsafe {
        let mut cursor = POINT::default();
        let _ = GetCursorPos(&mut cursor);
        let mon = MonitorFromPoint(cursor, MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let work = if GetMonitorInfoW(mon, &mut info).as_bool() {
            info.rcWork
        } else {
            RECT {
                right: GetSystemMetrics(SM_CXSCREEN),
                bottom: GetSystemMetrics(SM_CYSCREEN),
                ..Default::default()
            }
        };
        let (ww, wh) = (work.right - work.left, work.bottom - work.top);
        POINT {
            x: work.left + (ww - size.cx) / 2,
            y: work.top + ((wh - size.cy) / 4).max(0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(text: &str, caret: usize) -> TextField {
        TextField {
            text: text.into(),
            caret,
            anchor: None,
        }
    }

    #[test]
    fn selecting_with_shift() {
        let mut f = field("abre el navegador", 8);
        // Shift+Ctrl+→ selecciona «navegador»; Shift+← suelta una letra.
        f.arrow(true, true, true);
        assert_eq!(f.selected(), Some("navegador"));
        f.arrow(false, false, true);
        assert_eq!(f.selected(), Some("navegado"));
        // ← sin Shift va al principio de la selección y la quita.
        f.arrow(false, false, false);
        assert_eq!((f.caret, f.selected()), (8, None));
        // Shift+Inicio desde el final selecciona todo hacia atrás.
        f.move_to(f.text.len(), false);
        f.move_to(0, true);
        assert_eq!(f.selected(), Some("abre el navegador"));
        // → sin Shift va al final de la selección.
        f.arrow(true, false, false);
        assert_eq!((f.caret, f.selected()), (17, None));
        // Volver al mismo punto no deja selección.
        f.arrow(false, false, true);
        f.arrow(true, false, true);
        assert_eq!(f.selected(), None);
    }

    #[test]
    fn editing_a_selection() {
        // Escribir sustituye lo seleccionado.
        let mut f = field("abre el navegador", 0);
        f.select_all();
        assert!(f.insert('x'));
        assert_eq!((f.text.as_str(), f.caret, f.selected()), ("x", 1, None));
        // Retroceso y Supr borran lo seleccionado, sin más.
        let mut f = field("abre el navegador", 5);
        f.move_to(8, true);
        assert!(f.backspace(true));
        assert_eq!((f.text.as_str(), f.caret), ("abre navegador", 5));
        f.move_to(0, true);
        assert!(f.delete(false));
        assert_eq!((f.text.as_str(), f.caret), ("navegador", 0));
        // Pegar sustituye lo seleccionado.
        f.select_all();
        assert!(f.insert_str("hola\nmundo"));
        assert_eq!(f.text, "hola mundo");
        // Con el campo lleno, escribir sobre una selección sí cabe.
        let mut f = TextField::default();
        f.insert_str(&"a".repeat(MAX_QUERY));
        assert!(!f.insert('b'));
        f.move_to(0, true);
        assert!(f.insert('b'));
        assert_eq!(f.text, "b");
        // Ctrl+X: borrar lo seleccionado; sin selección, nada.
        let mut f = field("hola", 4);
        assert!(!f.delete_selection());
        f.move_to(2, true);
        assert_eq!(f.selected(), Some("la"));
        assert!(f.delete_selection());
        assert_eq!(f.text, "ho");
    }

    #[test]
    fn typing_in_the_middle() {
        let mut f = field("hola", 2);
        f.insert('X');
        assert_eq!((f.text.as_str(), f.caret), ("hoXla", 3));
        f.insert('ñ');
        assert_eq!((f.text.as_str(), f.caret), ("hoXñla", 5));
        assert!(f.backspace(false));
        assert!(f.backspace(false));
        assert_eq!((f.text.as_str(), f.caret), ("hola", 2));
        assert!(f.delete(false));
        assert_eq!(f.text, "hoa");
        let mut f = field("", 0);
        assert!(!f.backspace(false) && !f.delete(false));
    }

    #[test]
    fn moving_by_words() {
        let f = field("abre el  navegador", 18);
        assert_eq!(f.left(true), 9);
        let f = field("abre el  navegador", 9);
        assert_eq!(f.left(true), 5);
        assert_eq!(field("abre el", 0).right(true), 5);
        assert_eq!(field("abre el  navegador", 5).right(true), 9);
        assert_eq!(field("abre", 2).right(true), 4);
        assert_eq!(field("ñandú", 2).left(false), 0);
        assert_eq!(field("ñandú", 0).right(false), 2);
        // Ctrl+Retroceso y Ctrl+Supr.
        let mut f = field("abre el navegador", 17);
        f.backspace(true);
        assert_eq!(f.text, "abre el ");
        let mut f = field("abre el navegador", 0);
        f.delete(true);
        assert_eq!(f.text, "el navegador");
    }

    #[test]
    fn utf16_positions() {
        // 😀 ocupa 2 unidades UTF-16 y 4 bytes.
        let f = field("a😀b", 5);
        assert_eq!(f.utf16_caret(), 3);
        assert_eq!(f.utf16_at(1), 1);
        assert_eq!(f.byte_at_utf16(1), 1);
        assert_eq!(f.byte_at_utf16(3), 5);
        assert_eq!(f.byte_at_utf16(99), f.text.len());
    }

    #[test]
    fn pasting() {
        let mut f = field("ab", 1);
        assert!(f.insert_str("x\r\ny\tz\u{7}"));
        assert_eq!((f.text.as_str(), f.caret), ("ax y zb", 6));
        let mut f = TextField::default();
        let long = "a".repeat(MAX_QUERY + 10);
        assert!(f.insert_str(&long));
        assert_eq!(f.text.len(), MAX_QUERY);
        assert!(!f.insert_str("b"));
    }
    #[test]
    fn query_limit() {
        let mut f = TextField::default();
        for _ in 0..MAX_QUERY {
            assert!(f.insert('a'));
        }
        assert!(!f.insert('a'));
    }
}
