//! Ventana de un widget: superficie, tema, layout y dibujo.
//!
//! Ventana emergente con capas (alfa por píxel). Direct2D dibuja en modo
//! software sobre una DIB de 32 bits que se entrega con
//! `UpdateLayeredWindowIndirect`. Solo se repinta, y solo se envía al
//! compositor, el rectángulo que cubre los nodos que cambiaron.

use windows::Win32::Foundation::*;
use windows::Win32::Globalization::GetUserDefaultLocaleName;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

use crate::widget::{Node, Style, Surface, Widget};

// --- Tema global (en DIP; se escalan con los ppp) ---------------------------

const RADIUS: f32 = 14.0;
const PADDING: f32 = 16.0;
const ROW_GAP: f32 = 6.0;
const COLUMN_GAP: f32 = 0.0;
const GLASS_BG: D2D1_COLOR_F = rgba(0.08, 0.09, 0.11, 0.62);
const GLASS_EDGE: D2D1_COLOR_F = rgba(1.0, 1.0, 1.0, 0.10);

struct StyleDef {
    family: PCWSTR,
    weight: DWRITE_FONT_WEIGHT,
    size: f32,
    color: D2D1_COLOR_F,
}

/// Indexado por `Style as usize`.
const STYLES: [StyleDef; 2] = [
    StyleDef {
        family: w!("Segoe UI Variable Display"),
        weight: DWRITE_FONT_WEIGHT_SEMI_BOLD,
        size: 48.0,
        color: rgba(1.0, 1.0, 1.0, 0.96),
    },
    StyleDef {
        family: w!("Segoe UI Variable Text"),
        weight: DWRITE_FONT_WEIGHT_REGULAR,
        size: 14.0,
        color: rgba(1.0, 1.0, 1.0, 0.62),
    },
];

const fn rgba(r: f32, g: f32, b: f32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r, g, b, a }
}

// ---------------------------------------------------------------------------

/// Caja de un nodo en píxeles. `base` es la línea base relativa a `y`.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
struct Frame {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    base: f32,
    /// Solo textos: tinta real (izq., arriba, der., abajo) relativa a `x`, `y`.
    ink: [f32; 4],
}

struct TextCache {
    s: String,
    style: Style,
    ink: [f32; 4],
    layout: IDWriteTextLayout,
    w: f32,
    h: f32,
    base: f32,
}

pub struct View {
    hwnd: HWND,
    mem_dc: HDC,
    dib: HBITMAP,
    size: SIZE,
    pos: POINT,
    scale: f32,
    rt: ID2D1DCRenderTarget,
    panel: ID2D1RoundedRectangleGeometry,
    bg: ID2D1SolidColorBrush,
    edge: ID2D1SolidColorBrush,
    brushes: [ID2D1SolidColorBrush; 2],
    formats: [IDWriteTextFormat; 2],
    dw: IDWriteFactory,
    max_text_w: f32,
    frames: Vec<Frame>,
    /// Cajas del layout anterior, para saber qué se movió (se reutiliza).
    old_frames: Vec<Frame>,
    /// Búfer UTF-16 reutilizado al crear layouts de texto.
    wide: Vec<u16>,
    texts: Vec<Option<TextCache>>,
}

impl View {
    pub fn new(hwnd: HWND, widget: &Widget, size: SIZE, pos: POINT, scale: f32) -> Result<Self> {
        let Surface::Glass = widget.surface;
        unsafe {
            // DIB de 32 bpp con alfa premultiplicado: el destino del render por software.
            let screen = GetDC(None);
            let mem_dc = CreateCompatibleDC(Some(screen));
            ReleaseDC(None, screen);
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: size.cx,
                    biHeight: -size.cy, // de arriba abajo
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let dib = CreateDIBSection(Some(mem_dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)?;
            SelectObject(mem_dc, dib.into());

            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                usage: D2D1_RENDER_TARGET_USAGE_NONE,
                minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
            };
            let rt = d2d.CreateDCRenderTarget(&props)?;
            let full = RECT {
                left: 0,
                top: 0,
                right: size.cx,
                bottom: size.cy,
            };
            rt.BindDC(mem_dc, &full)?;
            // Sin ClearType: sobre fondo translúcido solo es válido el gris.
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);

            let r = RADIUS * scale;
            // Medio píxel hacia dentro para que el borde de 1 px quede nítido.
            let panel = d2d.CreateRoundedRectangleGeometry(&D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: 0.5,
                    top: 0.5,
                    right: size.cx as f32 - 0.5,
                    bottom: size.cy as f32 - 0.5,
                },
                radiusX: r,
                radiusY: r,
            })?;
            let bg = rt.CreateSolidColorBrush(&GLASS_BG, None)?;
            let edge = rt.CreateSolidColorBrush(&GLASS_EDGE, None)?;

            let mut locale = [0u16; 85]; // LOCALE_NAME_MAX_LENGTH
            if GetUserDefaultLocaleName(&mut locale) == 0 {
                locale[0] = 0;
            }
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let format = |s: &StyleDef| -> Result<IDWriteTextFormat> {
                let f = dw.CreateTextFormat(
                    s.family,
                    None,
                    s.weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    s.size * scale,
                    PCWSTR(locale.as_ptr()),
                )?;
                f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                let sign = dw.CreateEllipsisTrimmingSign(&f)?;
                let trim = DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    delimiter: 0,
                    delimiterCount: 0,
                };
                f.SetTrimming(&trim, &sign)?;
                Ok(f)
            };
            let formats = [format(&STYLES[0])?, format(&STYLES[1])?];
            let brushes = [
                rt.CreateSolidColorBrush(&STYLES[0].color, None)?,
                rt.CreateSolidColorBrush(&STYLES[1].color, None)?,
            ];

            let n = widget.nodes.len();
            Ok(Self {
                hwnd,
                mem_dc,
                dib,
                size,
                pos,
                scale,
                rt,
                panel,
                bg,
                edge,
                brushes,
                formats,
                dw,
                max_text_w: (size.cx as f32 - 2.0 * PADDING * scale).max(1.0),
                frames: vec![Frame::default(); n],
                old_frames: vec![Frame::default(); n],
                wide: Vec::new(),
                texts: (0..n).map(|_| None).collect(),
            })
        }
    }

    /// Cambia el texto de un nodo. Devuelve `true` si era distinto.
    pub fn set_text(&mut self, node: usize, style: Style, s: &str) -> Result<bool> {
        if self.texts[node]
            .as_ref()
            .is_some_and(|t| t.s == s && t.style == style)
        {
            return Ok(false);
        }
        self.wide.clear();
        self.wide.extend(s.encode_utf16());
        let fmt = &self.formats[style as usize];
        unsafe {
            let layout = self
                .dw
                .CreateTextLayout(&self.wide, fmt, self.max_text_w, f32::MAX)?;
            let mut m = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut m)?;
            let mut line = [DWRITE_LINE_METRICS::default()];
            let mut lines = 0;
            layout.GetLineMetrics(Some(&mut line), &mut lines)?;
            // La tinta se mide respecto a la caja de layout: se ajusta su alto
            // al real (el ancho ya es `max_text_w`, con alineación al inicio).
            layout.SetMaxHeight(m.height)?;
            let o = layout.GetOverhangMetrics()?;
            let ink = [
                -o.left,
                -o.top,
                self.max_text_w + o.right,
                m.height + o.bottom,
            ];
            self.texts[node] = Some(TextCache {
                ink,
                s: s.to_owned(),
                style,
                layout,
                w: m.widthIncludingTrailingWhitespace
                    .min(self.max_text_w)
                    .ceil(),
                h: m.height.ceil(),
                base: line[0].baseline.round(),
            });
        }
        Ok(true)
    }

    /// Recalcula el layout, y repinta y presenta solo lo que cambió: los
    /// textos de `changed` y los que se hayan movido. Con `full`, todo.
    pub fn update(&mut self, widget: &Widget, changed: &[usize], full: bool) -> Result<()> {
        std::mem::swap(&mut self.frames, &mut self.old_frames);
        self.frames.fill(Frame::default());
        self.measure(widget, 0);
        let root = self.frames[0];
        let pad = (PADDING * self.scale).round();
        // Arriba a la izquierda en horizontal; centrado en vertical.
        let y = ((self.size.cy as f32 - root.h) / 2.0).round().max(pad);
        self.place(widget, 0, pad, y);

        let dirty = if full {
            None
        } else {
            let mut d: Option<D2D_RECT_F> = None;
            for (i, (o, n)) in self.old_frames.iter().zip(&self.frames).enumerate() {
                if self.texts[i].is_some() && (o != n || changed.contains(&i)) {
                    for f in [o, n] {
                        d = Some(union(d, self.ink_rect(f)));
                    }
                }
            }
            match d {
                Some(d) => Some(d),
                None => return Ok(()), // nada visible cambió
            }
        };
        self.paint(dirty)
    }

    fn measure(&mut self, widget: &Widget, i: usize) {
        let f = match &widget.nodes[i] {
            Node::Text { .. } => match &self.texts[i] {
                Some(t) => Frame {
                    w: t.w,
                    h: t.h,
                    base: t.base,
                    ink: t.ink,
                    ..Default::default()
                },
                None => Frame::default(),
            },
            Node::Column(kids) => {
                let gap = (COLUMN_GAP * self.scale).round();
                let mut f = Frame::default();
                for (n, &k) in kids.iter().enumerate() {
                    self.measure(widget, k);
                    let c = self.frames[k];
                    if n == 0 {
                        f.base = c.base;
                    } else {
                        f.h += gap;
                    }
                    f.w = f.w.max(c.w);
                    f.h += c.h;
                }
                f
            }
            // Fila: los hijos comparten línea base.
            Node::Row(kids) => {
                let gap = (ROW_GAP * self.scale).round();
                let (mut w, mut asc, mut desc) = (0.0f32, 0.0f32, 0.0f32);
                for (n, &k) in kids.iter().enumerate() {
                    self.measure(widget, k);
                    let c = self.frames[k];
                    if n > 0 {
                        w += gap;
                    }
                    w += c.w;
                    asc = asc.max(c.base);
                    desc = desc.max(c.h - c.base);
                }
                Frame {
                    w,
                    h: asc + desc,
                    base: asc,
                    ..Default::default()
                }
            }
        };
        self.frames[i] = f;
    }

    fn place(&mut self, widget: &Widget, i: usize, x: f32, y: f32) {
        self.frames[i].x = x;
        self.frames[i].y = y;
        match &widget.nodes[i] {
            Node::Text { .. } => {}
            Node::Column(kids) => {
                let gap = (COLUMN_GAP * self.scale).round();
                let mut cy = y;
                for &k in kids {
                    self.place(widget, k, x, cy);
                    cy += self.frames[k].h + gap;
                }
            }
            Node::Row(kids) => {
                let gap = (ROW_GAP * self.scale).round();
                let base = self.frames[i].base;
                let mut cx = x;
                for &k in kids {
                    let c = self.frames[k];
                    self.place(widget, k, cx, y + base - c.base);
                    cx += c.w + gap;
                }
            }
        }
    }

    /// Rectángulo de la tinta del texto (más 1 px de suavizado), en píxeles
    /// enteros y recortado a la ventana.
    fn ink_rect(&self, f: &Frame) -> D2D_RECT_F {
        let [l, t, r, b] = f.ink;
        D2D_RECT_F {
            left: (f.x + l - 1.0).floor().max(0.0),
            top: (f.y + t - 1.0).floor().max(0.0),
            right: (f.x + r + 1.0).ceil().min(self.size.cx as f32),
            bottom: (f.y + b + 1.0).ceil().min(self.size.cy as f32),
        }
    }

    /// `dirty = None` repinta la ventana entera.
    fn paint(&self, dirty: Option<D2D_RECT_F>) -> Result<()> {
        let clip = dirty.unwrap_or(D2D_RECT_F {
            left: 0.0,
            top: 0.0,
            right: self.size.cx as f32,
            bottom: self.size.cy as f32,
        });
        unsafe {
            self.rt.BeginDraw();
            self.rt
                .PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_ALIASED);
            self.rt.Clear(None);
            self.rt.FillGeometry(&self.panel, &self.bg, None);
            self.rt.DrawGeometry(&self.panel, &self.edge, 1.0, None);
            for (i, t) in self.texts.iter().enumerate() {
                let Some(t) = t else { continue };
                let f = &self.frames[i];
                if !intersects(&self.ink_rect(f), &clip) {
                    continue;
                }
                self.rt.DrawTextLayout(
                    windows_numerics::Vector2 { x: f.x, y: f.y },
                    &t.layout,
                    &self.brushes[t.style as usize],
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                );
            }
            self.rt.PopAxisAlignedClip();
            self.rt.EndDraw(None, None)?;
        }
        self.present(dirty.map(|r| RECT {
            left: r.left as i32,
            top: r.top as i32,
            right: r.right as i32,
            bottom: r.bottom as i32,
        }))
    }

    /// Envía la DIB al compositor. `dirty` limita la copia a la región cambiada.
    fn present(&self, dirty: Option<RECT>) -> Result<()> {
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let src = POINT::default();
        let dirty_ptr = dirty
            .as_ref()
            .map_or(std::ptr::null(), |r| r as *const RECT);
        let info = UPDATELAYEREDWINDOWINFO {
            cbSize: size_of::<UPDATELAYEREDWINDOWINFO>() as u32,
            hdcDst: HDC::default(),
            pptDst: &self.pos,
            psize: &self.size,
            hdcSrc: self.mem_dc,
            pptSrc: &src,
            crKey: COLORREF(0),
            pblend: &blend,
            dwFlags: ULW_ALPHA,
            prcDirty: dirty_ptr,
        };
        unsafe { UpdateLayeredWindowIndirect(self.hwnd, &info).ok() }
    }
}

impl Drop for View {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.mem_dc);
            let _ = DeleteObject(self.dib.into());
        }
    }
}

fn union(a: Option<D2D_RECT_F>, b: D2D_RECT_F) -> D2D_RECT_F {
    match a {
        None => b,
        Some(a) => D2D_RECT_F {
            left: a.left.min(b.left),
            top: a.top.min(b.top),
            right: a.right.max(b.right),
            bottom: a.bottom.max(b.bottom),
        },
    }
}

fn intersects(a: &D2D_RECT_F, b: &D2D_RECT_F) -> bool {
    a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
}
