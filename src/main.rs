//! Harusaka — Prototipo 0: un reloj de escritorio para medir consumo.
//!
//! Ventana emergente con capas (alfa por píxel), sin borde, fuera de la barra
//! de tareas y pegada al fondo del orden Z. Dibuja con Direct2D en modo
//! software sobre una DIB de 32 bits y la muestra con `UpdateLayeredWindowIndirect`.
//! Cada segundo solo se repinta y se envía al compositor el rectángulo de los
//! segundos; el rectángulo completo solo cambia cuando cambia el minuto.

#![windows_subsystem = "windows"]

use std::cell::RefCell;
use std::ffi::c_void;

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

/// Tamaño lógico (a 96 ppp) del widget.
const W: f32 = 200.0;
const H: f32 = 84.0;
const RADIUS: f32 = 14.0;
const BIG_PT: f32 = 52.0;
const SMALL_PT: f32 = 20.0;
const MARGIN: i32 = 24;
const TIMER_ID: usize = 1;

struct App {
    hwnd: HWND,
    mem_dc: HDC,
    _dib: HBITMAP,
    size: SIZE,
    pos: POINT,
    scale: f32,
    rt: ID2D1DCRenderTarget,
    bg: ID2D1SolidColorBrush,
    fg: ID2D1SolidColorBrush,
    fg_dim: ID2D1SolidColorBrush,
    panel: ID2D1RoundedRectangleGeometry,
    dw: IDWriteFactory,
    big: IDWriteTextFormat,
    small: IDWriteTextFormat,
    last_minute: Option<(u16, u16)>,
    /// Rectángulo (en píxeles) que ocupan los segundos; se calcula al pintar el minuto.
    sec_rect: D2D_RECT_F,
    sec_baseline_y: f32,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

fn main() -> Result<()> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let instance = GetModuleHandleW(None)?;
        let class = w!("HarusakaWidget");
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: class,
            ..Default::default()
        };
        if RegisterClassExW(&wc) == 0 {
            return Err(Error::from_thread());
        }

        let scale = GetDpiForSystem() as f32 / 96.0;
        let size = SIZE {
            cx: (W * scale).round() as i32,
            cy: (H * scale).round() as i32,
        };
        // Esquina superior derecha del área de trabajo del monitor principal.
        let mut work = RECT::default();
        SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut work as *mut _ as *mut c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )?;
        let m = (MARGIN as f32 * scale) as i32;
        let pos = POINT {
            x: work.right - size.cx - m,
            y: work.top + m,
        };

        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class,
            w!("Harusaka"),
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

        let app = App::new(hwnd, size, pos, scale)?;
        APP.with(|a| *a.borrow_mut() = Some(app));
        APP.with(|a| {
            if let Some(app) = a.borrow_mut().as_mut() {
                app.tick();
            }
        });

        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        SetWindowPos(
            hwnd,
            Some(HWND_BOTTOM),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        )?;

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        APP.with(|a| a.borrow_mut().take());
    }
    Ok(())
}

impl App {
    unsafe fn new(hwnd: HWND, size: SIZE, pos: POINT, scale: f32) -> Result<Self> {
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

            let color = |r: f32, g: f32, b: f32, a: f32| D2D1_COLOR_F { r, g, b, a };
            let bg = rt.CreateSolidColorBrush(&color(0.08, 0.09, 0.11, 0.62), None)?;
            let fg = rt.CreateSolidColorBrush(&color(1.0, 1.0, 1.0, 0.96), None)?;
            let fg_dim = rt.CreateSolidColorBrush(&color(1.0, 1.0, 1.0, 0.60), None)?;
            let r = RADIUS * scale;
            let panel = d2d.CreateRoundedRectangleGeometry(&D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: 0.0,
                    top: 0.0,
                    right: size.cx as f32,
                    bottom: size.cy as f32,
                },
                radiusX: r,
                radiusY: r,
            })?;

            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let font = w!("Segoe UI Variable Display");
            let big = dw.CreateTextFormat(
                font,
                None,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                BIG_PT * scale,
                w!(""),
            )?;
            let small = dw.CreateTextFormat(
                font,
                None,
                DWRITE_FONT_WEIGHT_REGULAR,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                SMALL_PT * scale,
                w!(""),
            )?;
            for f in [&big, &small] {
                f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            }

            Ok(Self {
                hwnd,
                mem_dc,
                _dib: dib,
                size,
                pos,
                scale,
                rt,
                bg,
                fg,
                fg_dim,
                panel,
                dw,
                big,
                small,
                last_minute: None,
                sec_rect: D2D_RECT_F::default(),
                sec_baseline_y: 0.0,
            })
        }
    }

    fn layout(&self, text: &str, fmt: &IDWriteTextFormat) -> Result<(IDWriteTextLayout, f32, f32)> {
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let l = self.dw.CreateTextLayout(&wide, fmt, f32::MAX, f32::MAX)?;
            let mut m = DWRITE_TEXT_METRICS::default();
            l.GetMetrics(&mut m)?;
            let mut line = [DWRITE_LINE_METRICS::default()];
            let mut n = 0;
            l.GetLineMetrics(Some(&mut line), &mut n)?;
            Ok((l, m.widthIncludingTrailingWhitespace, line[0].baseline))
        }
    }

    /// Llamado por el temporizador. Repinta lo mínimo y rearma el temporizador
    /// para el siguiente cambio de segundo (sin deriva acumulada).
    fn tick(&mut self) {
        let t = unsafe { GetLocalTime() };
        let minute = (t.wHour, t.wMinute);
        let res = if self.last_minute != Some(minute) {
            self.last_minute = Some(minute);
            self.paint_full(t.wHour, t.wMinute, t.wSecond)
        } else {
            self.paint_seconds(t.wSecond)
        };
        debug_assert!(res.is_ok(), "{res:?}");
        let wait = 1000 - u32::from(t.wMilliseconds.min(999)) + 5;
        unsafe {
            SetTimer(Some(self.hwnd), TIMER_ID, wait, None);
        }
    }

    fn paint_full(&mut self, h: u16, m: u16, s: u16) -> Result<()> {
        let s_pad = 6.0 * self.scale;
        let (hm, hm_w, hm_base) = self.layout(&format!("{h:02}:{m:02}"), &self.big)?;
        let (_, sec_w, sec_base) = self.layout("88", &self.small)?;
        let total = hm_w + s_pad + sec_w;
        let x0 = ((self.size.cx as f32 - total) / 2.0).round();
        let mut big_m = DWRITE_TEXT_METRICS::default();
        unsafe { hm.GetMetrics(&mut big_m)? };
        let y0 = ((self.size.cy as f32 - big_m.height) / 2.0).round();
        let baseline = y0 + hm_base;
        let sx = (x0 + hm_w + s_pad).floor();
        self.sec_rect = D2D_RECT_F {
            left: sx,
            top: (baseline - sec_base).floor(),
            right: (sx + sec_w + 2.0 * self.scale).ceil(),
            bottom: (baseline + 6.0 * self.scale).ceil(),
        };
        self.sec_baseline_y = baseline - sec_base;
        unsafe {
            self.rt.BeginDraw();
            self.rt.Clear(None);
            self.rt.FillGeometry(&self.panel, &self.bg, None);
            self.rt.DrawTextLayout(
                windows_numerics::Vector2 { x: x0, y: y0 },
                &hm,
                &self.fg,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
            self.draw_seconds(s)?;
            self.rt.EndDraw(None, None)?;
        }
        self.present(None)
    }

    fn paint_seconds(&mut self, s: u16) -> Result<()> {
        unsafe {
            self.rt.BeginDraw();
            self.rt
                .PushAxisAlignedClip(&self.sec_rect, D2D1_ANTIALIAS_MODE_ALIASED);
            self.rt.Clear(None);
            self.rt.FillGeometry(&self.panel, &self.bg, None);
            self.draw_seconds(s)?;
            self.rt.PopAxisAlignedClip();
            self.rt.EndDraw(None, None)?;
        }
        let r = self.sec_rect;
        self.present(Some(RECT {
            left: r.left as i32,
            top: r.top as i32,
            right: r.right as i32,
            bottom: r.bottom as i32,
        }))
    }

    unsafe fn draw_seconds(&self, s: u16) -> Result<()> {
        let (l, _, _) = self.layout(&format!("{s:02}"), &self.small)?;
        unsafe {
            self.rt.DrawTextLayout(
                windows_numerics::Vector2 {
                    x: self.sec_rect.left,
                    y: self.sec_baseline_y,
                },
                &l,
                &self.fg_dim,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
        }
        Ok(())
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

impl Drop for App {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.mem_dc);
            let _ = DeleteObject(self._dib.into());
        }
    }
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_TIMER if wp.0 == TIMER_ID => {
                APP.with(|a| {
                    if let Some(app) = a.borrow_mut().as_mut() {
                        app.tick();
                    }
                });
                LRESULT(0)
            }
            // Mantenerla siempre al fondo, aunque alguien intente subirla.
            WM_WINDOWPOSCHANGING => {
                let wp = &mut *(lp.0 as *mut WINDOWPOS);
                wp.hwndInsertAfter = HWND_BOTTOM;
                wp.flags &= !SWP_NOZORDER;
                LRESULT(0)
            }
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            // Prototipo: clic derecho para salir (todavía no hay bandeja).
            WM_RBUTTONUP => {
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}
