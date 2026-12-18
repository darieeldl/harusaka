//! Ventana de un widget de acción (el buscador): aparece encima de todo con
//! su atajo, recibe el teclado y se destruye al cerrarse.
//!
//! Mientras está cerrada no existe: ni ventana, ni DIB, ni lista de
//! aplicaciones. Al abrirse se dibuja entera en cada tecla (solo hay trabajo
//! mientras el usuario escribe) y no tiene temporizadores: el cursor de
//! texto no parpadea, para no despertar al proceso.

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

use crate::apps::{self, AppItem};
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
/// Caracteres de la búsqueda, como máximo.
const MAX_QUERY: usize = 256;

/// Lo que llega del procedimiento de ventana.
#[derive(Clone, Copy, Debug)]
pub enum Event {
    /// `WM_CHAR`: una unidad UTF-16.
    Char(u16),
    Up,
    Down,
    /// Clic en la coordenada `y` (píxeles de la ventana).
    Click(i32),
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
    panel: ID2D1RoundedRectangleGeometry,
    bg: ID2D1SolidColorBrush,
    selected: ID2D1SolidColorBrush,
    placeholder: String,
    /// `None` si el widget no tiene `list`.
    max: Option<usize>,
    web: Option<String>,
    apps: Vec<AppItem>,
    query: String,
    /// Primera mitad de un par sustituto UTF-16 recibida por `WM_CHAR`.
    high: Option<u16>,
    /// Aplicaciones que casan, en orden.
    hits: Vec<usize>,
    /// Fila elegida (las de `hits` y, al final, la de la web).
    sel: usize,
    /// Alto de línea de los estilos `title` y `body`, en píxeles.
    title_h: f32,
    body_h: f32,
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
        let size = SIZE {
            cx: (widget.w * scale).round() as i32,
            cy: (widget.h * scale).round() as i32,
        };
        let pos = place(size);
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
                size.cx,
                size.cy,
                None,
                None,
                Some(instance.into()),
                None,
            )?;
            let c = match Canvas::new(gfx, hwnd, size, pos) {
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
            let mut s = Self {
                panel: panel_geometry(gfx, size)?.0,
                c,
                bg,
                selected,
                placeholder,
                max,
                web: action.web.clone(),
                apps: Vec::new(),
                query: String::new(),
                high: None,
                hits: Vec::new(),
                sel: 0,
                title_h: 0.0,
                body_h: 0.0,
                wide: Vec::new(),
            };
            s.title_h = s.line_height(gfx, Style::Title)?;
            s.body_h = s.line_height(gfx, Style::Body)?;
            s.paint(gfx)?;
            let _ = ShowWindow(hwnd, SW_SHOW);
            // Lo permite Windows: el proceso acaba de recibir el atajo.
            let _ = SetForegroundWindow(hwnd);
            // Con la búsqueda vacía no se ve ninguna fila: leer las
            // aplicaciones después de mostrar la ventana no cambia nada en
            // pantalla y la hace aparecer antes.
            if s.max.is_some() {
                s.apps = apps::load();
            }
            Ok(s)
        }
    }

    pub fn hwnd(&self) -> HWND {
        self.c.hwnd
    }

    pub fn handle(&mut self, gfx: &Gfx, ev: Event) -> Result<Outcome> {
        let rows = self.rows();
        match ev {
            Event::Deactivate => return Ok(Outcome::Close),
            Event::Up | Event::Down if rows == 0 => return Ok(Outcome::Keep),
            Event::Up => self.sel = (self.sel + rows - 1) % rows,
            Event::Down => self.sel = (self.sel + 1) % rows,
            Event::Click(y) => {
                return Ok(match self.row_at(gfx, y) {
                    Some(r) => self.activate(r),
                    None => Outcome::Keep,
                });
            }
            Event::Char(u) => match u {
                0x1B => return Ok(Outcome::Close),
                0x0D => return Ok(self.activate(self.sel)),
                // Retroceso; con Ctrl (0x7F), la última palabra.
                0x08 => {
                    self.query.pop();
                }
                0x7F => {
                    let kept = self.query.trim_end().len();
                    self.query.truncate(kept);
                    let cut = self.query.rfind(' ').map_or(0, |i| i + 1);
                    self.query.truncate(cut);
                }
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
                        Some(Ok(c)) if self.query.chars().count() < MAX_QUERY => self.query.push(c),
                        _ => return Ok(Outcome::Keep),
                    }
                }
            },
        }
        if matches!(ev, Event::Char(_)) {
            self.research();
        }
        self.paint(gfx)?;
        Ok(Outcome::Keep)
    }

    fn research(&mut self) {
        self.sel = 0;
        let fit = self.max.unwrap_or(0);
        let q = apps::fold(self.query.trim());
        apps::search(&self.apps, &q, fit, &mut self.hits);
    }

    fn has_web(&self) -> bool {
        self.web.is_some() && self.max.is_some() && !self.query.trim().is_empty()
    }

    /// Filas visibles: aplicaciones y, al final, la búsqueda web.
    fn rows(&self) -> usize {
        self.hits.len() + usize::from(self.has_web())
    }

    fn activate(&self, row: usize) -> Outcome {
        if let Some(&i) = self.hits.get(row) {
            return Outcome::Open(apps::app(&self.apps[i]));
        }
        match &self.web {
            Some(t) if row == self.hits.len() && self.has_web() => {
                Outcome::Open(apps::web(t, self.query.trim()))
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

    /// Dibuja la ventana entera y la entrega al compositor.
    fn paint(&mut self, gfx: &Gfx) -> Result<()> {
        let (w, h) = (self.c.size.cx as f32, self.c.size.cy as f32);
        let pad = gfx.px(PADDING);
        let input_h = gfx.px(INPUT_H);
        // Fuera del préstamo del render target: crean layouts de texto.
        let (text, style) = if self.query.is_empty() {
            (self.placeholder.clone(), Style::Caption)
        } else {
            (self.query.clone(), Style::Title)
        };
        let typed = self.layout(gfx, style, &text)?;
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe { typed.GetMetrics(&mut m)? };
        let text_w = m.widthIncludingTrailingWhitespace;
        let line_h = if self.query.is_empty() {
            m.height
        } else {
            self.title_h
        };
        // Si el texto no cabe, se desplaza a la izquierda para ver el final.
        let avail = w - 2.0 * pad - gfx.px(CARET_W);
        let shift = (text_w - avail).max(0.0);
        let ty = ((input_h - line_h) / 2.0).round();

        let mut rows: Vec<IDWriteTextLayout> = Vec::with_capacity(self.rows());
        for k in 0..self.hits.len() {
            let name = self.apps[self.hits[k]].name.clone();
            let l = self.layout(gfx, Style::Body, &name)?;
            rows.push(l);
        }
        if self.has_web() {
            let label = format!("Buscar «{}» en la web", self.query.trim());
            let l = self.layout(gfx, Style::Body, &label)?;
            rows.push(l);
        }

        let t = &self.c.t;
        let rt = &t.rt;
        unsafe {
            rt.BeginDraw();
            rt.Clear(None);
            rt.FillGeometry(&self.panel, &self.bg, None);
            rt.DrawGeometry(&self.panel, &t.edge, 1.0, None);

            // Campo de texto.
            let field = D2D_RECT_F {
                left: pad,
                top: 0.0,
                right: w - pad,
                bottom: input_h,
            };
            rt.PushAxisAlignedClip(&field, D2D1_ANTIALIAS_MODE_ALIASED);
            rt.DrawTextLayout(
                windows_numerics::Vector2 {
                    x: pad - shift,
                    y: ty,
                },
                &typed,
                &t.brushes[style as usize],
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
            let caret_x = if self.query.is_empty() {
                pad
            } else {
                (pad + text_w - shift).round()
            };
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
            let (inset, row_h) = (gfx.px(ROW_INSET), gfx.px(ROW_H));
            let mut y = input_h + inset;
            for (k, layout) in rows.iter().enumerate() {
                if y + row_h > h - inset {
                    break; // no cabe: el alto del widget manda sobre `max`
                }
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
                rt.PushAxisAlignedClip(
                    &D2D_RECT_F {
                        left: pad,
                        right: w - pad,
                        ..row
                    },
                    D2D1_ANTIALIAS_MODE_ALIASED,
                );
                rt.DrawTextLayout(
                    windows_numerics::Vector2 {
                        x: pad,
                        y: y + ((row_h - self.body_h) / 2.0).round(),
                    },
                    layout,
                    brush,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                );
                rt.PopAxisAlignedClip();
                y += row_h;
            }
            rt.EndDraw(None, None)?;
        }
        self.c.present(None)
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
