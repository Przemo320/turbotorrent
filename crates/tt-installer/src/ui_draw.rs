use std::ffi::c_void;

use crate::win_sys::to_wide;

// TurboTorrent palette (black window background/border, navy accents matching app/lib/theme.dart)
pub const COL_BG: u32 = 0xFF000000;
pub const COL_SURFACE: u32 = 0xFF0F1B33;
pub const COL_SURFACE_ACTIVE: u32 = 0xFF15294F;
pub const COL_BORDER: u32 = 0xFF1E3563;
pub const COL_WINDOW_BORDER: u32 = 0xFF000000;
pub const COL_PRIMARY: u32 = 0xFF2F6BFF;
pub const COL_PRIMARY_HOVER: u32 = 0xFF477DFF;
pub const COL_ACCENT_GLOW: u32 = 0xFF5C93FF;
pub const COL_BUBBLE: u32 = 0xFF16326B;
pub const COL_TEXT_PRIMARY: u32 = 0xFFFFFFFF;
pub const COL_TEXT_SECONDARY: u32 = 0xFF8DA2C8;
pub const COL_GREEN_OK: u32 = 0xFF4ADE80;
pub const COL_RED_ERR: u32 = 0xFFFF5A6E;

pub const FONT_REGULAR: i32 = 0;
pub const FONT_BOLD: i32 = 1;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct GpRectF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl GpRectF {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct GpPointF {
    pub x: f32,
    pub y: f32,
}

#[repr(C)]
struct GdiplusStartupInput {
    gdiplus_version: u32,
    debug_event_callback: usize,
    suppress_background_thread: i32,
    suppress_external_codecs: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

#[repr(C)]
pub struct PaintStruct {
    pub hdc: isize,
    pub f_erase: i32,
    pub rc_paint: Rect,
    pub f_restore: i32,
    pub f_inc_update: i32,
    pub rgb_reserved: [u8; 32],
}

#[repr(C)]
pub struct Msg {
    pub hwnd: isize,
    pub message: u32,
    pub w_param: usize,
    pub l_param: isize,
    pub time: u32,
    pub pt: Point,
}

#[repr(C)]
pub struct WndClassExW {
    pub cb_size: u32,
    pub style: u32,
    pub lpfn_wnd_proc: extern "system" fn(isize, u32, usize, isize) -> isize,
    pub cb_cls_extra: i32,
    pub cb_wnd_extra: i32,
    pub h_instance: isize,
    pub h_icon: isize,
    pub h_cursor: isize,
    pub hbr_background: isize,
    pub lpsz_menu_name: *const u16,
    pub lpsz_class_name: *const u16,
    pub h_icon_sm: isize,
}

#[link(name = "gdiplus")]
extern "system" {
    fn GdiplusStartup(token: *mut usize, input: *const GdiplusStartupInput, output: *mut c_void) -> i32;
    fn GdiplusShutdown(token: usize);
    fn GdipCreateFromHDC(hdc: isize, graphics: *mut *mut c_void) -> i32;
    fn GdipDeleteGraphics(graphics: *mut c_void) -> i32;
    fn GdipSetSmoothingMode(graphics: *mut c_void, mode: i32) -> i32;
    fn GdipSetTextRenderingHint(graphics: *mut c_void, hint: i32) -> i32;
    fn GdipGraphicsClear(graphics: *mut c_void, color: u32) -> i32;
    fn GdipCreateSolidFill(color: u32, brush: *mut *mut c_void) -> i32;
    fn GdipCreateLineBrush(
        pt1: *const GpPointF,
        pt2: *const GpPointF,
        c1: u32,
        c2: u32,
        wrap: i32,
        brush: *mut *mut c_void,
    ) -> i32;
    fn GdipDeleteBrush(brush: *mut c_void) -> i32;
    fn GdipCreatePen1(color: u32, width: f32, unit: i32, pen: *mut *mut c_void) -> i32;
    fn GdipDeletePen(pen: *mut c_void) -> i32;
    fn GdipCreatePath(brush_mode: i32, path: *mut *mut c_void) -> i32;
    fn GdipDeletePath(path: *mut c_void) -> i32;
    fn GdipAddPathArc(
        path: *mut c_void,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        start_angle: f32,
        sweep_angle: f32,
    ) -> i32;
    fn GdipClosePathFigure(path: *mut c_void) -> i32;
    fn GdipFillPath(graphics: *mut c_void, brush: *mut c_void, path: *mut c_void) -> i32;
    fn GdipDrawPath(graphics: *mut c_void, pen: *mut c_void, path: *mut c_void) -> i32;
    fn GdipFillEllipse(graphics: *mut c_void, brush: *mut c_void, x: f32, y: f32, w: f32, h: f32) -> i32;
    fn GdipFillPolygon(
        graphics: *mut c_void,
        brush: *mut c_void,
        points: *const GpPointF,
        count: i32,
        fill_mode: i32,
    ) -> i32;
    fn GdipDrawLines(graphics: *mut c_void, pen: *mut c_void, points: *const GpPointF, count: i32) -> i32;
    fn GdipCreateFontFamilyFromName(
        name: *const u16,
        font_collection: *mut c_void,
        family: *mut *mut c_void,
    ) -> i32;
    fn GdipDeleteFontFamily(family: *mut c_void) -> i32;
    fn GdipCreateFont(
        family: *const c_void,
        em_size: f32,
        style: i32,
        unit: i32,
        font: *mut *mut c_void,
    ) -> i32;
    fn GdipDeleteFont(font: *mut c_void) -> i32;
    fn GdipCreateStringFormat(attrs: i32, lang: u16, format: *mut *mut c_void) -> i32;
    fn GdipSetStringFormatAlign(format: *mut c_void, align: i32) -> i32;
    fn GdipSetStringFormatLineAlign(format: *mut c_void, align: i32) -> i32;
    fn GdipSetStringFormatTrimming(format: *mut c_void, trimming: i32) -> i32;
    fn GdipDeleteStringFormat(format: *mut c_void) -> i32;
    fn GdipDrawString(
        graphics: *mut c_void,
        string: *const u16,
        length: i32,
        font: *const c_void,
        layout_rect: *const GpRectF,
        string_format: *const c_void,
        brush: *const c_void,
    ) -> i32;
}

#[link(name = "user32")]
extern "system" {
    pub fn GetModuleHandleW(lpModuleName: *const u16) -> isize;
    pub fn LoadIconW(hInstance: isize, lpIconName: *const u16) -> isize;
    pub fn LoadCursorW(hInstance: isize, lpCursorName: *const u16) -> isize;
    pub fn RegisterClassExW(lpWndClass: *const WndClassExW) -> u16;
    pub fn CreateWindowExW(
        dwExStyle: u32,
        lpClassName: *const u16,
        lpWindowName: *const u16,
        dwStyle: u32,
        X: i32,
        Y: i32,
        nWidth: i32,
        nHeight: i32,
        hWndParent: isize,
        hMenu: isize,
        hInstance: isize,
        lpParam: *mut c_void,
    ) -> isize;
    pub fn ShowWindow(hWnd: isize, nCmdShow: i32) -> i32;
    pub fn UpdateWindow(hWnd: isize) -> i32;
    pub fn DestroyWindow(hWnd: isize) -> i32;
    pub fn GetMessageW(lpMsg: *mut Msg, hWnd: isize, wMsgFilterMin: u32, wMsgFilterMax: u32) -> i32;
    pub fn TranslateMessage(lpMsg: *const Msg) -> i32;
    pub fn DispatchMessageW(lpMsg: *const Msg) -> isize;
    pub fn PostQuitMessage(nExitCode: i32);
    pub fn DefWindowProcW(hWnd: isize, Msg: u32, wParam: usize, lParam: isize) -> isize;
    pub fn BeginPaint(hWnd: isize, lpPaint: *mut PaintStruct) -> isize;
    pub fn EndPaint(hWnd: isize, lpPaint: *const PaintStruct) -> i32;
    pub fn InvalidateRect(hWnd: isize, lpRect: *const Rect, bErase: i32) -> i32;
    pub fn GetClientRect(hWnd: isize, lpRect: *mut Rect) -> i32;
    pub fn GetSystemMetrics(nIndex: i32) -> i32;
    pub fn GetDpiForWindow(hwnd: isize) -> u32;
    pub fn PostMessageW(hWnd: isize, Msg: u32, wParam: usize, lParam: isize) -> i32;
    pub fn SendMessageW(hWnd: isize, Msg: u32, wParam: usize, lParam: isize) -> isize;
    pub fn ReleaseCapture() -> i32;
    pub fn SetWindowLongPtrW(hWnd: isize, nIndex: i32, dwNewLong: isize) -> isize;
    pub fn GetWindowLongPtrW(hWnd: isize, nIndex: i32) -> isize;
}

#[link(name = "gdi32")]
extern "system" {
    fn CreateCompatibleDC(hdc: isize) -> isize;
    fn CreateCompatibleBitmap(hdc: isize, cx: i32, cy: i32) -> isize;
    fn SelectObject(hdc: isize, h: isize) -> isize;
    fn BitBlt(hdc: isize, x: i32, y: i32, cx: i32, cy: i32, hdcSrc: isize, x1: i32, y1: i32, rop: u32) -> i32;
    fn DeleteObject(ho: isize) -> i32;
    fn DeleteDC(hdc: isize) -> i32;
}

#[link(name = "dwmapi")]
extern "system" {
    fn DwmSetWindowAttribute(hwnd: isize, dwAttribute: u32, pvAttribute: *const c_void, cbAttribute: u32) -> i32;
}

pub const WM_CREATE: u32 = 0x0001;
pub const WM_DESTROY: u32 = 0x0002;
pub const WM_PAINT: u32 = 0x000F;
pub const WM_ERASEBKGND: u32 = 0x0014;
pub const WM_LBUTTONDOWN: u32 = 0x0201;
pub const WM_LBUTTONUP: u32 = 0x0202;
pub const WM_MOUSEMOVE: u32 = 0x0200;
pub const WM_NCLBUTTONDOWN: u32 = 0x00A1;
pub const WM_APP: u32 = 0x8000;
pub const HTCAPTION: usize = 2;
pub const WS_POPUP: u32 = 0x8000_0000;
pub const WS_MINIMIZEBOX: u32 = 0x0002_0000;
pub const WS_SYSMENU: u32 = 0x0008_0000;
pub const WS_VISIBLE: u32 = 0x1000_0000;
pub const SW_SHOW: i32 = 5;
pub const SW_MINIMIZE: i32 = 6;
pub const GWLP_USERDATA: i32 = -21;
pub const SM_CXSCREEN: i32 = 0;
pub const SM_CYSCREEN: i32 = 1;
pub const IDC_ARROW: *const u16 = 32512 as *const u16;
#[allow(clippy::manual_dangling_ptr)]
pub const IDI_ICON1: *const u16 = 1 as *const u16;

pub struct GdipSession {
    token: usize,
}

impl GdipSession {
    pub fn start() -> Self {
        let input = GdiplusStartupInput {
            gdiplus_version: 1,
            debug_event_callback: 0,
            suppress_background_thread: 0,
            suppress_external_codecs: 0,
        };
        let mut token = 0usize;
        unsafe {
            let _ = GdiplusStartup(&mut token, &input, std::ptr::null_mut());
        }
        Self { token }
    }
}

impl Drop for GdipSession {
    fn drop(&mut self) {
        if self.token != 0 {
            unsafe {
                GdiplusShutdown(self.token);
            }
        }
    }
}

pub fn apply_rounded_win11_corners(hwnd: isize) {
    unsafe {
        let dark: u32 = 1; // DWMWA_USE_IMMERSIVE_DARK_MODE
        let _ = DwmSetWindowAttribute(
            hwnd,
            20,
            &dark as *const u32 as *const c_void,
            std::mem::size_of::<u32>() as u32,
        );
        let pref: u32 = 2; // DWMWCP_ROUND
        let _ = DwmSetWindowAttribute(
            hwnd,
            33, // DWMWA_WINDOW_CORNER_PREFERENCE
            &pref as *const u32 as *const c_void,
            std::mem::size_of::<u32>() as u32,
        );
        let black: u32 = 0x0000_0000; // RGB(0x00, 0x00, 0x00)
        let _ = DwmSetWindowAttribute(
            hwnd,
            34, // DWMWA_BORDER_COLOR
            &black as *const u32 as *const c_void,
            std::mem::size_of::<u32>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            35, // DWMWA_CAPTION_COLOR
            &black as *const u32 as *const c_void,
            std::mem::size_of::<u32>() as u32,
        );
    }
}

pub struct Canvas {
    g: *mut c_void,
    pub scale: f32,
}

impl Canvas {
    pub fn render_double_buffered<F>(hwnd: isize, dpi_scale: f32, draw_fn: F)
    where
        F: FnOnce(&Canvas, f32, f32),
    {
        unsafe {
            let mut ps: PaintStruct = std::mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            if hdc == 0 {
                return;
            }
            let mut rc = Rect::default();
            GetClientRect(hwnd, &mut rc);
            let pw = (rc.right - rc.left).max(1);
            let ph = (rc.bottom - rc.top).max(1);

            let mem_dc = CreateCompatibleDC(hdc);
            let bmp = CreateCompatibleBitmap(hdc, pw, ph);
            let old_bmp = SelectObject(mem_dc, bmp);

            let mut g: *mut c_void = std::ptr::null_mut();
            if GdipCreateFromHDC(mem_dc, &mut g) == 0 && !g.is_null() {
                GdipSetSmoothingMode(g, 4); // AntiAlias
                GdipSetTextRenderingHint(g, 5); // ClearTypeGridFit
                GdipGraphicsClear(g, COL_BG);
                let canvas = Canvas {
                    g,
                    scale: dpi_scale.max(1.0),
                };
                draw_fn(&canvas, pw as f32 / canvas.scale, ph as f32 / canvas.scale);
                GdipDeleteGraphics(g);
            }

            BitBlt(hdc, 0, 0, pw, ph, mem_dc, 0, 0, 0x00CC_0020); // SRCCOPY
            SelectObject(mem_dc, old_bmp);
            DeleteObject(bmp);
            DeleteDC(mem_dc);
            EndPaint(hwnd, &ps);
        }
    }

    #[inline]
    fn s(&self, v: f32) -> f32 {
        v * self.scale
    }

    unsafe fn make_rounded_path(&self, r: GpRectF, radius: f32) -> *mut c_void {
        let mut path: *mut c_void = std::ptr::null_mut();
        GdipCreatePath(0, &mut path);
        let x = self.s(r.x);
        let y = self.s(r.y);
        let w = self.s(r.w).max(1.0);
        let h = self.s(r.h).max(1.0);
        let d = (self.s(radius) * 2.0).min(w).min(h);
        if d <= 0.5 {
            GdipAddPathArc(path, x, y, 1.0, 1.0, 180.0, 90.0);
        } else {
            GdipAddPathArc(path, x, y, d, d, 180.0, 90.0);
            GdipAddPathArc(path, x + w - d, y, d, d, 270.0, 90.0);
            GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
            GdipAddPathArc(path, x, y + h - d, d, d, 90.0, 90.0);
        }
        GdipClosePathFigure(path);
        path
    }

    pub fn fill_rounded_rect(&self, r: GpRectF, radius: f32, color: u32) {
        unsafe {
            let path = self.make_rounded_path(r, radius);
            let mut brush: *mut c_void = std::ptr::null_mut();
            GdipCreateSolidFill(color, &mut brush);
            GdipFillPath(self.g, brush, path);
            GdipDeleteBrush(brush);
            GdipDeletePath(path);
        }
    }

    pub fn stroke_rounded_rect(&self, r: GpRectF, radius: f32, color: u32, width: f32) {
        unsafe {
            let path = self.make_rounded_path(r, radius);
            let mut pen: *mut c_void = std::ptr::null_mut();
            GdipCreatePen1(color, self.s(width).max(1.0), 2, &mut pen);
            GdipDrawPath(self.g, pen, path);
            GdipDeletePen(pen);
            GdipDeletePath(path);
        }
    }

    pub fn fill_gradient_rounded_rect(&self, r: GpRectF, radius: f32, c1: u32, c2: u32) {
        unsafe {
            let path = self.make_rounded_path(r, radius);
            let pt1 = GpPointF {
                x: self.s(r.x),
                y: self.s(r.y),
            };
            let pt2 = GpPointF {
                x: self.s(r.x + r.w.max(1.0)),
                y: self.s(r.y),
            };
            let mut brush: *mut c_void = std::ptr::null_mut();
            if GdipCreateLineBrush(&pt1, &pt2, c1, c2, 3, &mut brush) == 0 && !brush.is_null() {
                GdipFillPath(self.g, brush, path);
                GdipDeleteBrush(brush);
            }
            GdipDeletePath(path);
        }
    }

    pub fn fill_circle(&self, cx: f32, cy: f32, radius: f32, color: u32) {
        unsafe {
            let mut brush: *mut c_void = std::ptr::null_mut();
            GdipCreateSolidFill(color, &mut brush);
            let d = self.s(radius * 2.0);
            GdipFillEllipse(self.g, brush, self.s(cx - radius), self.s(cy - radius), d, d);
            GdipDeleteBrush(brush);
        }
    }

    /// Draws the exact decorative opaque navy bottom bubbles matching `BackgroundBubbles`.
    pub fn draw_background_bubbles(&self, win_w: f32, win_h: f32) {
        let size = (win_w * 0.34).clamp(160.0, 240.0);
        let r = size * 0.5;
        let row1_cy = win_h + r * 0.56;
        let row2_cy = win_h + r * 0.68;
        let xs1 = [
            win_w * 0.05,
            win_w * 0.28,
            win_w * 0.52,
            win_w * 0.76,
            win_w * 0.96,
        ];
        let xs2 = [win_w * 0.16, win_w * 0.40, win_w * 0.64, win_w * 0.87];
        for cx in xs1 {
            self.fill_circle(cx, row1_cy, r, COL_BUBBLE);
        }
        for cx in xs2 {
            self.fill_circle(cx, row2_cy, r, COL_BUBBLE);
        }
    }

    pub fn draw_lightning_logo(&self, r: GpRectF) {
        self.fill_gradient_rounded_rect(r, 12.0, COL_PRIMARY, COL_ACCENT_GLOW);
        let x = r.x;
        let y = r.y;
        let w = r.w;
        let h = r.h;
        let pts = [
            GpPointF { x: self.s(x + w * 0.56), y: self.s(y + h * 0.16) },
            GpPointF { x: self.s(x + w * 0.28), y: self.s(y + h * 0.54) },
            GpPointF { x: self.s(x + w * 0.49), y: self.s(y + h * 0.54) },
            GpPointF { x: self.s(x + w * 0.43), y: self.s(y + h * 0.84) },
            GpPointF { x: self.s(x + w * 0.73), y: self.s(y + h * 0.45) },
            GpPointF { x: self.s(x + w * 0.52), y: self.s(y + h * 0.45) },
        ];
        unsafe {
            let mut brush: *mut c_void = std::ptr::null_mut();
            GdipCreateSolidFill(COL_TEXT_PRIMARY, &mut brush);
            GdipFillPolygon(self.g, brush, pts.as_ptr(), pts.len() as i32, 0);
            GdipDeleteBrush(brush);
        }
    }

    pub fn draw_checkbox(&self, r: GpRectF, checked: bool, hovered: bool) {
        let bg = if checked { COL_PRIMARY } else { COL_BG };
        let border = if checked {
            COL_PRIMARY
        } else if hovered {
            COL_ACCENT_GLOW
        } else {
            COL_BORDER
        };
        self.fill_rounded_rect(r, 6.0, bg);
        self.stroke_rounded_rect(r, 6.0, border, 1.3);
        if checked {
            self.draw_checkmark(r, COL_TEXT_PRIMARY, 2.0);
        }
    }

    pub fn draw_checkmark(&self, r: GpRectF, color: u32, stroke: f32) {
        let pts = [
            GpPointF { x: self.s(r.x + r.w * 0.24), y: self.s(r.y + r.h * 0.52) },
            GpPointF { x: self.s(r.x + r.w * 0.43), y: self.s(r.y + r.h * 0.72) },
            GpPointF { x: self.s(r.x + r.w * 0.77), y: self.s(r.y + r.h * 0.30) },
        ];
        unsafe {
            let mut pen: *mut c_void = std::ptr::null_mut();
            GdipCreatePen1(color, self.s(stroke).max(1.5), 2, &mut pen);
            GdipDrawLines(self.g, pen, pts.as_ptr(), pts.len() as i32);
            GdipDeletePen(pen);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_text(
        &self,
        text: &str,
        r: GpRectF,
        px_size: f32,
        style: i32,
        color: u32,
        align_h: i32,
        align_v: i32,
    ) {
        unsafe {
            let family_w = to_wide("Segoe UI");
            let mut family: *mut c_void = std::ptr::null_mut();
            if GdipCreateFontFamilyFromName(family_w.as_ptr(), std::ptr::null_mut(), &mut family) != 0 {
                return;
            }
            let mut font: *mut c_void = std::ptr::null_mut();
            if GdipCreateFont(family, self.s(px_size), style, 2, &mut font) != 0 {
                GdipDeleteFontFamily(family);
                return;
            }
            let mut fmt: *mut c_void = std::ptr::null_mut();
            GdipCreateStringFormat(0, 0, &mut fmt);
            GdipSetStringFormatAlign(fmt, align_h);
            GdipSetStringFormatLineAlign(fmt, align_v);
            GdipSetStringFormatTrimming(fmt, 3); // EllipsisCharacter

            let mut brush: *mut c_void = std::ptr::null_mut();
            GdipCreateSolidFill(color, &mut brush);

            let text_w = to_wide(text);
            let layout = GpRectF {
                x: self.s(r.x),
                y: self.s(r.y),
                w: self.s(r.w),
                h: self.s(r.h),
            };
            GdipDrawString(
                self.g,
                text_w.as_ptr(),
                (text_w.len() as i32) - 1,
                font,
                &layout,
                fmt,
                brush,
            );

            GdipDeleteBrush(brush);
            GdipDeleteStringFormat(fmt);
            GdipDeleteFont(font);
            GdipDeleteFontFamily(family);
        }
    }
}

pub fn loword(l: isize) -> f32 {
    ((l & 0xFFFF) as i16) as f32
}

pub fn hiword(l: isize) -> f32 {
    (((l >> 16) & 0xFFFF) as i16) as f32
}
