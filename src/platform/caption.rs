//! Custom title bar. The native caption is removed while the native frame stays
//! (resize borders, shadow, rounded corners, Snap), and egui draws the window
//! controls in the space it frees.
//!
//! The zoom (maximize) control answers `HTMAXBUTTON` for Windows 11 Snap
//! Layouts. Its mouse input arrives as non-client messages, which this
//! subclass turns into hover/press state for
//! the UI and into the maximize or restore command.

use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, ScreenToClient,
};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_STYLE, GetClientRect, GetWindowLongPtrW, GetWindowRect, HTCAPTION, HTCLIENT, HTMAXBUTTON, HTTOP, HTTOPLEFT,
    HTTOPRIGHT, IsZoomed, MINMAXINFO, NCCALCSIZE_PARAMS, PostMessageW, SC_MAXIMIZE, SC_RESTORE, SM_CXFRAME,
    SM_CXPADDEDBORDER, SM_CYFRAME, STYLESTRUCT, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
    SetWindowLongPtrW, SetWindowPos, WM_CANCELMODE, WM_CAPTURECHANGED, WM_GETMINMAXINFO, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_NCACTIVATE, WM_NCCALCSIZE, WM_NCDESTROY, WM_NCHITTEST, WM_NCLBUTTONDBLCLK, WM_NCLBUTTONDOWN, WM_NCLBUTTONUP,
    WM_NCMOUSELEAVE, WM_NCMOUSEMOVE, WM_STYLECHANGING, WM_SYSCOMMAND, WS_DLGFRAME,
};

use super::window::Hwnd;

const SUBCLASS_ID: usize = 0x474d_4354;
/// Without the caption style DWM draws no caption buttons over the extended
/// glass frame; the thick frame, system menu and min/max styles stay for Snap,
/// the taskbar and keyboard shortcuts.
const REMOVED_STYLE: u32 = WS_DLGFRAME.0;

/// Where the title bar and its controls are, in physical pixels of the client area.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    pub height: i32,
    /// Controls egui handles itself (close, minimize and the view switcher).
    pub controls: Vec<RECT>,
    /// The zoom control, handled here so Snap Layouts keeps working.
    pub zoom: Option<RECT>,
}

struct State {
    layout: Mutex<Layout>,
    zoom_hover: AtomicBool,
    zoom_pressed: AtomicBool,
    tracking: AtomicBool,
    attached: AtomicBool,
    ctx: egui::Context,
}

pub struct Caption {
    hwnd: Hwnd,
    state: Box<State>,
}

impl Caption {
    /// Removes the native caption. The client area keeps its size, so saved
    /// window geometry stays valid.
    pub fn attach(hwnd: Hwnd, ctx: egui::Context) -> Option<Self> {
        let state = Box::new(State {
            layout: Mutex::new(Layout::default()),
            zoom_hover: AtomicBool::new(false),
            zoom_pressed: AtomicBool::new(false),
            tracking: AtomicBool::new(false),
            attached: AtomicBool::new(false),
            ctx,
        });
        let h = hwnd.get();
        let data = (&*state as *const State) as usize;
        if !unsafe { SetWindowSubclass(h, Some(subclass), SUBCLASS_ID, data) }.as_bool() {
            log::warn!("custom title bar unavailable: SetWindowSubclass failed");
            return None;
        }
        state.attached.store(true, Ordering::Release);
        let before = client_height(h);
        let style = unsafe { GetWindowLongPtrW(h, GWL_STYLE) };
        unsafe { SetWindowLongPtrW(h, GWL_STYLE, style & !(REMOVED_STYLE as isize)) };
        let flags = SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
        if let Err(e) = unsafe { SetWindowPos(h, None, 0, 0, 0, 0, flags) } {
            log::warn!("custom title bar frame update failed: {e}");
        }
        let grown = client_height(h).zip(before).map_or(0, |(after, before)| after - before);
        if grown > 0 && !unsafe { IsZoomed(h) }.as_bool() {
            let mut rect = RECT::default();
            if unsafe { GetWindowRect(h, &mut rect) }.is_ok() {
                let (w, height) = (rect.right - rect.left, rect.bottom - rect.top - grown);
                let flags = SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE;
                if let Err(e) = unsafe { SetWindowPos(h, None, 0, 0, w, height, flags) } {
                    log::warn!("custom title bar resize failed: {e}");
                }
            }
        }
        Some(Self { hwnd, state })
    }

    pub fn set_layout(&self, layout: Layout) {
        if let Ok(mut current) = self.state.layout.lock()
            && *current != layout
        {
            *current = layout;
        }
    }

    pub fn zoom_hovered(&self) -> bool {
        self.state.zoom_hover.load(Ordering::Acquire)
    }

    pub fn zoom_pressed(&self) -> bool {
        self.state.zoom_pressed.load(Ordering::Acquire)
    }

    pub fn top_resize_px(&self) -> i32 {
        let hwnd = self.hwnd.get();
        if unsafe { IsZoomed(hwnd) }.as_bool() { 0 } else { frame(unsafe { GetDpiForWindow(hwnd) }).1 }
    }
}

impl Drop for Caption {
    fn drop(&mut self) {
        if self.state.attached.swap(false, Ordering::AcqRel) {
            unsafe {
                let _ = RemoveWindowSubclass(self.hwnd.get(), Some(subclass), SUBCLASS_ID);
            }
        }
    }
}

/// Maximizes or restores the window, as the zoom control does.
pub fn toggle_zoom(hwnd: Hwnd) {
    let h = hwnd.get();
    let command = if unsafe { IsZoomed(h) }.as_bool() { SC_RESTORE } else { SC_MAXIMIZE };
    let _ = unsafe { PostMessageW(Some(h), WM_SYSCOMMAND, WPARAM(command as usize), LPARAM(0)) };
}

fn client_height(h: HWND) -> Option<i32> {
    let mut rect = RECT::default();
    unsafe { GetClientRect(h, &mut rect) }.ok().map(|_| rect.bottom - rect.top)
}

fn metric(index: windows::Win32::UI::WindowsAndMessaging::SYSTEM_METRICS_INDEX, dpi: u32) -> i32 {
    unsafe { GetSystemMetricsForDpi(index, dpi) }
}

/// The resize border thickness (x, y) Windows uses at `dpi`.
fn frame(dpi: u32) -> (i32, i32) {
    let padded = metric(SM_CXPADDEDBORDER, dpi);
    (metric(SM_CXFRAME, dpi) + padded, metric(SM_CYFRAME, dpi) + padded)
}

fn contains(rect: &RECT, x: i32, y: i32) -> bool {
    x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom
}

/// What a point in the client area is, for `WM_NCHITTEST`.
fn hit(layout: &Layout, width: i32, border: (i32, i32), zoomed: bool, x: i32, y: i32) -> u32 {
    if !zoomed && y < border.1 {
        return if x < border.0 {
            HTTOPLEFT
        } else if x >= width - border.0 {
            HTTOPRIGHT
        } else {
            HTTOP
        };
    }
    if y >= layout.height {
        return HTCLIENT;
    }
    if layout.zoom.as_ref().is_some_and(|r| contains(r, x, y)) {
        return HTMAXBUTTON;
    }
    if layout.controls.iter().any(|r| contains(r, x, y)) { HTCLIENT } else { HTCAPTION }
}

fn set_flag(state: &State, flag: &AtomicBool, value: bool) {
    if flag.swap(value, Ordering::AcqRel) != value {
        state.ctx.request_repaint();
    }
}

enum ZoomPress {
    Down,
    Cancel,
    Release { over: bool },
}

impl ZoomPress {
    fn apply(self, pressed: bool) -> (bool, bool) {
        match self {
            Self::Down => (true, false),
            Self::Cancel => (false, false),
            Self::Release { over } => (false, pressed && over),
        }
    }
}

fn update_zoom_press(state: &State, event: ZoomPress) -> bool {
    let (pressed, toggle) = event.apply(state.zoom_pressed.load(Ordering::Acquire));
    set_flag(state, &state.zoom_pressed, pressed);
    toggle
}

fn hit_at_screen_point(hwnd: HWND, state: &State, lp: LPARAM) -> Option<u32> {
    let mut pt = POINT { x: (lp.0 & 0xffff) as i16 as i32, y: ((lp.0 >> 16) & 0xffff) as i16 as i32 };
    let mut client = RECT::default();
    if !unsafe { ScreenToClient(hwnd, &mut pt) }.as_bool()
        || unsafe { GetClientRect(hwnd, &mut client) }.is_err()
        || !contains(&client, pt.x, pt.y)
    {
        return None;
    }
    let border = frame(unsafe { GetDpiForWindow(hwnd) });
    let zoomed = unsafe { IsZoomed(hwnd) }.as_bool();
    let layout = state.layout.lock().ok()?;
    Some(hit(&layout, client.right, border, zoomed, pt.x, pt.y))
}

unsafe extern "system" fn subclass(hwnd: HWND, message: u32, wp: WPARAM, lp: LPARAM, _: usize, data: usize) -> LRESULT {
    let state = unsafe { &*(data as *const State) };
    match message {
        WM_NCCALCSIZE if wp.0 != 0 => {
            let params = unsafe { &mut *(lp.0 as *mut NCCALCSIZE_PARAMS) };
            let top = params.rgrc[0].top;
            let result = unsafe { DefSubclassProc(hwnd, message, wp, lp) };
            if result.0 != 0 {
                return result;
            }
            // A maximized window hangs its resize border off the screen edge.
            let inset = if unsafe { IsZoomed(hwnd) }.as_bool() { frame(unsafe { GetDpiForWindow(hwnd) }).1 } else { 0 };
            params.rgrc[0].top = top + inset;
            LRESULT(0)
        }
        // On activation Windows paints its own top frame edge over the client area, and it
        // stays until the next repaint. -1 skips only that painting: the activation itself,
        // winit's focus handling and the DWM shadow are unchanged.
        WM_NCACTIVATE => unsafe { DefSubclassProc(hwnd, message, wp, LPARAM(-1)) },
        WM_NCHITTEST => {
            let result = unsafe { DefSubclassProc(hwnd, message, wp, lp) };
            if result.0 as u32 != HTCLIENT {
                return result;
            }
            hit_at_screen_point(hwnd, state, lp).map_or(result, |hit| LRESULT(hit as isize))
        }
        // Without a caption Windows would maximize over the taskbar; keep to the work area.
        WM_GETMINMAXINFO => {
            let result = unsafe { DefSubclassProc(hwnd, message, wp, lp) };
            let info = unsafe { &mut *(lp.0 as *mut MINMAXINFO) };
            let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
            let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            if unsafe { GetMonitorInfoW(monitor, &mut mi) }.as_bool() {
                let (fx, fy) = frame(unsafe { GetDpiForWindow(hwnd) });
                let (work, screen) = (mi.rcWork, mi.rcMonitor);
                info.ptMaxPosition = POINT { x: work.left - screen.left - fx, y: work.top - screen.top - fy };
                info.ptMaxSize = POINT { x: work.right - work.left + 2 * fx, y: work.bottom - work.top + 2 * fy };
            }
            result
        }
        // winit rebuilds the style from its own flags; keep the caption off.
        WM_STYLECHANGING if wp.0 as i32 == GWL_STYLE.0 => {
            let change = unsafe { &mut *(lp.0 as *mut STYLESTRUCT) };
            change.styleNew &= !REMOVED_STYLE;
            unsafe { DefSubclassProc(hwnd, message, wp, lp) }
        }
        WM_NCMOUSEMOVE => {
            let over = wp.0 as u32 == HTMAXBUTTON;
            set_flag(state, &state.zoom_hover, over);
            if !over {
                update_zoom_press(state, ZoomPress::Cancel);
            }
            if over && !state.tracking.swap(true, Ordering::AcqRel) {
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE | TME_NONCLIENT,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                if unsafe { TrackMouseEvent(&mut track) }.is_err() {
                    state.tracking.store(false, Ordering::Release);
                }
            }
            unsafe { DefSubclassProc(hwnd, message, wp, lp) }
        }
        WM_NCMOUSELEAVE | WM_MOUSEMOVE => {
            if message == WM_NCMOUSELEAVE {
                state.tracking.store(false, Ordering::Release);
            }
            set_flag(state, &state.zoom_hover, false);
            update_zoom_press(state, ZoomPress::Cancel);
            unsafe { DefSubclassProc(hwnd, message, wp, lp) }
        }
        WM_CANCELMODE | WM_CAPTURECHANGED | WM_LBUTTONUP => {
            update_zoom_press(state, ZoomPress::Cancel);
            unsafe { DefSubclassProc(hwnd, message, wp, lp) }
        }
        // The native button would otherwise track the press itself.
        WM_NCLBUTTONDOWN if wp.0 as u32 == HTMAXBUTTON => {
            update_zoom_press(state, ZoomPress::Down);
            LRESULT(0)
        }
        // A double click is two clicks: the first one already toggled.
        WM_NCLBUTTONDBLCLK if wp.0 as u32 == HTMAXBUTTON => LRESULT(0),
        WM_NCLBUTTONUP => {
            let zoom_hit = wp.0 as u32 == HTMAXBUTTON;
            let over = zoom_hit && hit_at_screen_point(hwnd, state, lp) == Some(HTMAXBUTTON);
            if update_zoom_press(state, ZoomPress::Release { over }) {
                toggle_zoom(Hwnd(hwnd.0 as isize));
            }
            if zoom_hit { LRESULT(0) } else { unsafe { DefSubclassProc(hwnd, message, wp, lp) } }
        }
        WM_NCDESTROY => {
            if state.attached.swap(false, Ordering::AcqRel) {
                let _ = unsafe { RemoveWindowSubclass(hwnd, Some(subclass), SUBCLASS_ID) };
            }
            unsafe { DefSubclassProc(hwnd, message, wp, lp) }
        }
        _ => unsafe { DefSubclassProc(hwnd, message, wp, lp) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_toggles_only_for_an_uncancelled_press_released_over_zoom() {
        assert_eq!(ZoomPress::Release { over: true }.apply(false), (false, false));
        let (pressed, toggled) = ZoomPress::Down.apply(false);
        assert!(pressed && !toggled);
        assert_eq!(ZoomPress::Release { over: true }.apply(pressed), (false, true));
        assert_eq!(ZoomPress::Release { over: false }.apply(pressed), (false, false));
        let (cancelled, toggled) = ZoomPress::Cancel.apply(pressed);
        assert!(!cancelled && !toggled);
        assert_eq!(ZoomPress::Release { over: true }.apply(cancelled), (false, false));
    }

    #[test]
    fn activation_reaches_the_window_without_painting_the_native_frame() {
        use std::sync::atomic::AtomicIsize;
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, GWLP_WNDPROC, HWND_MESSAGE, SendMessageW, WINDOW_EX_STYLE, WINDOW_STYLE,
        };
        static SEEN: [AtomicIsize; 2] = [AtomicIsize::new(-9), AtomicIsize::new(0)];
        unsafe extern "system" fn record(_: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
            if message == WM_NCACTIVATE {
                SEEN[0].store(wp.0 as isize, Ordering::SeqCst);
                SEEN[1].store(lp.0, Ordering::SeqCst);
            }
            LRESULT(1)
        }
        let (style, name) = (WINDOW_STYLE::default(), windows::core::w!("STATIC"));
        // A message-only window: never shown, never active.
        let hwnd = unsafe {
            CreateWindowExW(WINDOW_EX_STYLE(0), name, name, style, 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None)
        }
        .unwrap();
        unsafe { SetWindowLongPtrW(hwnd, GWLP_WNDPROC, record as *const () as isize) };
        let state = State {
            layout: Mutex::default(),
            zoom_hover: AtomicBool::new(false),
            zoom_pressed: AtomicBool::new(false),
            tracking: AtomicBool::new(false),
            attached: AtomicBool::new(false),
            ctx: egui::Context::default(),
        };
        let data = (&raw const state) as usize;
        assert!(unsafe { SetWindowSubclass(hwnd, Some(subclass), SUBCLASS_ID, data) }.as_bool());
        for active in [1_usize, 0] {
            let result = unsafe { SendMessageW(hwnd, WM_NCACTIVATE, Some(WPARAM(active)), Some(LPARAM(0))) };
            assert_eq!(result, LRESULT(1), "the window's own answer is returned");
            assert_eq!(SEEN[0].load(Ordering::SeqCst), active as isize);
            assert_eq!(SEEN[1].load(Ordering::SeqCst), -1, "native frame painting must stay off");
        }
        unsafe {
            let _ = RemoveWindowSubclass(hwnd, Some(subclass), SUBCLASS_ID);
            DestroyWindow(hwnd).unwrap();
        }
    }

    #[test]
    fn hit_test_separates_resize_edge_drag_area_and_controls() {
        let r = |left, right| RECT { left, top: 8, right, bottom: 24 };
        let layout = Layout { height: 40, controls: vec![r(10, 22), r(30, 42)], zoom: Some(r(50, 62)) };
        let border = (8, 8);
        assert_eq!(hit(&layout, 400, border, false, 200, 2), HTTOP);
        assert_eq!(hit(&layout, 400, border, false, 2, 2), HTTOPLEFT);
        assert_eq!(hit(&layout, 400, border, false, 396, 2), HTTOPRIGHT);
        assert_eq!(hit(&layout, 400, border, true, 200, 2), HTCAPTION, "no top resize edge while maximized");
        assert_eq!(hit(&layout, 400, border, false, 15, 12), HTCLIENT);
        assert_eq!(hit(&layout, 400, border, false, 55, 12), HTMAXBUTTON);
        assert_eq!(hit(&layout, 400, border, false, 200, 20), HTCAPTION);
        assert_eq!(hit(&layout, 400, border, false, 200, 40), HTCLIENT);
    }
}
