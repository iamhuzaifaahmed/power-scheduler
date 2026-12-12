//! A small drawing and window toolkit shared by both windows. All sizes are
//! given at 96 DPI and scaled here.

use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForSystem, GetDpiForWindow};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use winreg::enums::HKEY_CURRENT_USER;
use winreg::RegKey;

pub type WndProc = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

fn light_apps() -> bool {
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
        .and_then(|k| k.get_value::<u32, _>("AppsUseLightTheme"))
        .map(|v| v != 0)
        .unwrap_or(true)
}

#[derive(Clone, Copy)]
pub struct Theme {
    pub background: u32,
    pub surface: u32,
    pub hover: u32,
    pub text: u32,
    pub muted: u32,
    pub accent: u32,
    pub accent_hover: u32,
    pub on_accent: u32,
    pub warning: u32,
}

impl Theme {
    pub fn current() -> Self {
        if light_apps() {
            Theme {
                background: rgb(249, 249, 251),
                surface: rgb(234, 234, 240),
                hover: rgb(220, 220, 229),
                text: rgb(28, 28, 32),
                muted: rgb(100, 100, 112),
                accent: rgb(29, 78, 216),
                accent_hover: rgb(37, 99, 235),
                on_accent: rgb(255, 255, 255),
                warning: rgb(178, 62, 0),
            }
        } else {
            Theme {
                background: rgb(32, 32, 38),
                surface: rgb(48, 48, 57),
                hover: rgb(64, 64, 75),
                text: rgb(235, 235, 240),
                muted: rgb(154, 154, 166),
                accent: rgb(110, 215, 255),
                accent_hover: rgb(160, 228, 255),
                on_accent: rgb(12, 28, 40),
                warning: rgb(255, 160, 70),
            }
        }
    }
}

#[derive(Clone, Copy)]
pub enum Font {
    Title,
    Huge,
    Big,
    Bold,
    Normal,
    Small,
}

pub const LEFT: u32 = DT_LEFT;
pub const CENTER: u32 = DT_CENTER;
pub const RIGHT: u32 = DT_RIGHT;

/// (left, top, width, height) at 96 DPI.
pub type Area = (i32, i32, i32, i32);

/// Draws one frame off screen and copies it to the window when dropped.
pub struct Canvas {
    hwnd: HWND,
    paint: PAINTSTRUCT,
    screen: HDC,
    dc: HDC,
    bitmap: HBITMAP,
    old_bitmap: HGDIOBJ,
    size: (i32, i32),
    dpi: i32,
    fonts: [HFONT; 6],
    pub theme: Theme,
}

impl Canvas {
    pub unsafe fn begin(hwnd: HWND) -> Self {
        let mut paint: PAINTSTRUCT = std::mem::zeroed();
        let screen = BeginPaint(hwnd, &mut paint);
        let mut rc: RECT = std::mem::zeroed();
        GetClientRect(hwnd, &mut rc);
        let dc = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, rc.right, rc.bottom);
        let old_bitmap = SelectObject(dc, bitmap);
        let dpi = GetDpiForWindow(hwnd).max(96) as i32;
        let font = |px: i32, weight: i32| {
            CreateFontW(
                -(px * dpi / 96), 0, 0, 0, weight, 0, 0, 0,
                DEFAULT_CHARSET as u32, OUT_DEFAULT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32,
                CLEARTYPE_QUALITY as u32, DEFAULT_PITCH as u32, wide("Segoe UI").as_ptr(),
            )
        };
        let fonts = [font(20, 700), font(44, 700), font(17, 700), font(13, 600), font(13, 400), font(11, 700)];
        let theme = Theme::current();
        let brush = CreateSolidBrush(theme.background);
        FillRect(dc, &rc, brush);
        DeleteObject(brush);
        SetBkMode(dc, TRANSPARENT as i32);
        Canvas { hwnd, paint, screen, dc, bitmap, old_bitmap, size: (rc.right, rc.bottom), dpi, fonts, theme }
    }

    fn s(&self, v: i32) -> i32 {
        v * self.dpi / 96
    }

    /// The area in window pixels, for hit testing.
    pub fn rect(&self, a: Area) -> RECT {
        RECT { left: self.s(a.0), top: self.s(a.1), right: self.s(a.0 + a.2), bottom: self.s(a.1 + a.3) }
    }

    pub unsafe fn fill(&self, a: Area, radius: i32, color: u32) {
        let r = self.rect(a);
        let brush = CreateSolidBrush(color);
        let pen = CreatePen(PS_SOLID, 1, color);
        let old_brush = SelectObject(self.dc, brush);
        let old_pen = SelectObject(self.dc, pen);
        RoundRect(self.dc, r.left, r.top, r.right, r.bottom, self.s(radius), self.s(radius));
        SelectObject(self.dc, old_brush);
        SelectObject(self.dc, old_pen);
        DeleteObject(brush);
        DeleteObject(pen);
    }

    /// One line, vertically centred, cut off with "..." if it does not fit.
    pub unsafe fn text(&self, a: Area, text: &str, font: Font, color: u32, align: u32) {
        SelectObject(self.dc, self.fonts[font as usize]);
        SetTextColor(self.dc, color);
        let t = wide(text);
        let mut r = self.rect(a);
        DrawTextW(self.dc, t.as_ptr(), -1, &mut r, align | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            BitBlt(self.screen, 0, 0, self.size.0, self.size.1, self.dc, 0, 0, SRCCOPY);
            SelectObject(self.dc, GetStockObject(SYSTEM_FONT));
            for f in self.fonts {
                DeleteObject(f);
            }
            SelectObject(self.dc, self.old_bitmap);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
            EndPaint(self.hwnd, &self.paint);
        }
    }
}

pub fn contains(r: &RECT, p: POINT) -> bool {
    p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
}

pub fn point(lp: LPARAM) -> POINT {
    POINT { x: (lp & 0xFFFF) as i16 as i32, y: ((lp >> 16) & 0xFFFF) as i16 as i32 }
}

/// A fixed-size window of `width` x `height` (client area), centred.
pub unsafe fn create_window(class: &str, title: &str, proc: WndProc, width: i32, height: i32, ex_style: u32) -> HWND {
    let instance = GetModuleHandleW(null());
    let class_w = wide(class);
    // Resource id 1 is the icon winres embeds.
    let icon = LoadIconW(instance, 1 as *const u16);
    let wc = WNDCLASSW {
        style: 0,
        lpfnWndProc: Some(proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: instance,
        hIcon: icon,
        hCursor: LoadCursorW(null_mut(), IDC_ARROW),
        hbrBackground: null_mut(),
        lpszMenuName: null(),
        lpszClassName: class_w.as_ptr(),
    };
    RegisterClassW(&wc);
    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
    let dpi = GetDpiForSystem().max(96) as i32;
    let mut r = RECT { left: 0, top: 0, right: width * dpi / 96, bottom: height * dpi / 96 };
    AdjustWindowRectExForDpi(&mut r, style, 0, ex_style, dpi as u32);
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    let mut work: RECT = std::mem::zeroed();
    SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut work as *mut RECT as *mut _, 0);
    let x = (work.left + work.right - w) / 2;
    let y = ((work.top + work.bottom - h) / 2).max(work.top);
    let hwnd = CreateWindowExW(
        ex_style, class_w.as_ptr(), wide(title).as_ptr(), style,
        x, y, w, h, null_mut(), null_mut(), instance, null(),
    );
    if !hwnd.is_null() {
        let dark: i32 = i32::from(!light_apps());
        DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE as u32, &dark as *const i32 as *const _, 4);
    }
    hwnd
}

pub unsafe fn run_loop() {
    let mut msg: MSG = std::mem::zeroed();
    while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
}
