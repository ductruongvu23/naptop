#![allow(unsafe_code)]

use crate::desktop::Monitor;
use crate::video::{
    CMD_CLOSE, CMD_PAUSE, CMD_PLAY, CMD_STOP, EV_CLOSED, EV_FAILED, EV_SHOWN, Worker,
};
use std::ffi::c_void;
use std::sync::Once;
use std::sync::atomic::{AtomicUsize, Ordering};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{IUnknown, PCWSTR, Result, w};

pub const WM_PLAYER: u32 = WM_APP + 1;
pub(crate) const WM_WALLPAPER_DESTROYED: u32 = WM_APP + 5;

// Unique across all Player instances so a shared notify HWND can fan out WM_PLAYER safely.
static NEXT_TOKEN: AtomicUsize = AtomicUsize::new(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signal {
    Shown,
    Failed(i32),
}

pub fn cover_crop(video: (u32, u32), screen: (u32, u32)) -> [f32; 4] {
    if video.0 == 0 || video.1 == 0 || screen.0 == 0 || screen.1 == 0 {
        return [0.0, 0.0, 1.0, 1.0];
    }
    let (lhs, rhs) = (
        u64::from(video.0) * u64::from(screen.1),
        u64::from(screen.0) * u64::from(video.1),
    );
    if lhs == rhs {
        [0.0, 0.0, 1.0, 1.0]
    } else if lhs > rhs {
        let m = (1.0 - rhs as f64 / lhs as f64) * 0.5;
        [m as f32, 0.0, (1.0 - m) as f32, 1.0]
    } else {
        let m = (1.0 - lhs as f64 / rhs as f64) * 0.5;
        [0.0, m as f32, 1.0, (1.0 - m) as f32]
    }
}

pub struct Player {
    hwnd: HWND,
    backdrop: HWND,
    backdrop_after: HWND,
    backdrop_bmp: Option<HBITMAP>,
    notify: HWND,
    monitor_handle: HMONITOR,
    screen_size: (u32, u32),
    dcomp: IDCompositionDesktopDevice,
    _target: IDCompositionTarget,
    root: IDCompositionVisual2,
    current_surface: Option<IUnknown>,
    visual_token: usize,
    active: Option<Worker>,
    closing: Vec<Worker>,
    paused: bool,
    last_position: f64,
}

impl Drop for Player {
    fn drop(&mut self) {
        if let Some(w) = self.active.take() {
            w.send(CMD_STOP);
        }
        for w in self.closing.drain(..) {
            w.send(CMD_STOP);
        }
        self.current_surface = None;
        self.clear_backdrop();
        // SAFETY: Clearing GWLP_USERDATA marks this destroy as intentional so WM_NCDESTROY does not trigger reattach.
        // Explorer may have already destroyed these child windows when restarting; IsWindow guards both calls.
        unsafe {
            if IsWindow(Some(self.hwnd)).as_bool() {
                SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
                let _ = DestroyWindow(self.hwnd);
            }
            if IsWindow(Some(self.backdrop)).as_bool() {
                let _ = DestroyWindow(self.backdrop);
            }
        }
    }
}

unsafe extern "system" fn wallpaper_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    if msg == WM_NCDESTROY {
        // SAFETY: Reading and clearing the notify HWND stored in GWLP_USERDATA; non-zero means Windows destroyed this window externally.
        unsafe {
            let raw = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
            if raw != 0 {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                let _ = PostMessageW(
                    Some(HWND(raw as *mut c_void)),
                    WM_WALLPAPER_DESTROYED,
                    WPARAM(hwnd.0 as usize),
                    LPARAM(0),
                );
            }
        }
    }
    // SAFETY: Forwarding all messages to the default window procedure.
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

unsafe extern "system" fn backdrop_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    if msg == WM_ERASEBKGND {
        return LRESULT(1);
    }
    if msg == WM_PAINT {
        let mut ps = PAINTSTRUCT::default();
        // SAFETY: Standard WM_PAINT blitting the HBITMAP stored in GWLP_USERDATA.
        unsafe {
            let hdc = BeginPaint(hwnd, &mut ps);
            let raw = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
            if raw != 0 {
                let dc = CreateCompatibleDC(Some(hdc));
                if !dc.is_invalid() {
                    let prev = SelectObject(dc, HGDIOBJ(raw as *mut c_void));
                    let (x, y) = (ps.rcPaint.left, ps.rcPaint.top);
                    let (w, h) = (ps.rcPaint.right - x, ps.rcPaint.bottom - y);
                    let _ = BitBlt(hdc, x, y, w, h, Some(dc), x, y, SRCCOPY);
                    SelectObject(dc, prev);
                    let _ = DeleteDC(dc);
                }
            }
            let _ = EndPaint(hwnd, &ps);
        }
        return LRESULT(0);
    }
    // SAFETY: Forwarding unhandled messages to the default window procedure.
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

fn register_classes(hinst: HINSTANCE) -> Result<()> {
    static ONCE: Once = Once::new();
    let mut err: Option<windows_core::Error> = None;
    ONCE.call_once(|| {
        let classes: [(PCWSTR, WNDPROC); 2] = [
            (w!("NaptopWallpaper"), Some(wallpaper_wnd_proc)),
            (w!("NaptopBackdrop"), Some(backdrop_wnd_proc)),
        ];
        for (name, proc) in classes {
            let wc = WNDCLASSW {
                lpfnWndProc: proc,
                hInstance: hinst,
                lpszClassName: name,
                ..Default::default()
            };
            // SAFETY: Static class name and valid module handle.
            if unsafe { RegisterClassW(&wc) } == 0 {
                let e = windows_core::Error::from_thread();
                if e.code() != ERROR_CLASS_ALREADY_EXISTS.to_hresult() {
                    err = Some(e);
                    break;
                }
            }
        }
    });
    err.map_or(Ok(()), Err)
}

fn map_rect(parent: HWND, m: &Monitor) -> [i32; 4] {
    let mut p = [
        POINT {
            x: m.rect.left,
            y: m.rect.top,
        },
        POINT {
            x: m.rect.right,
            y: m.rect.bottom,
        },
    ];
    // SAFETY: Mapping screen-space monitor corners into `parent` client space.
    unsafe { MapWindowPoints(None, Some(parent), &mut p) };
    [
        p[0].x,
        p[0].y,
        (p[1].x - p[0].x).max(1),
        (p[1].y - p[0].y).max(1),
    ]
}

fn make_win(
    ex: WINDOW_EX_STYLE,
    cls: PCWSTR,
    st: WINDOW_STYLE,
    b: [i32; 4],
    parent: Option<HWND>,
    hi: HINSTANCE,
) -> Result<HWND> {
    // SAFETY: Creating a window of our registered class with valid module handle.
    unsafe {
        CreateWindowExW(
            ex,
            cls,
            w!(""),
            st,
            b[0],
            b[1],
            b[2],
            b[3],
            parent,
            None,
            Some(hi),
            None,
        )
    }
}

fn create_child(
    parent: HWND,
    cls: PCWSTR,
    ex: WINDOW_EX_STYLE,
    vis: bool,
    b: [i32; 4],
    hi: HINSTANCE,
) -> Result<HWND> {
    let v = if vis { WS_VISIBLE } else { WINDOW_STYLE(0) };
    let style = WS_CHILD | WS_CLIPSIBLINGS | v;
    if let Ok(h) = make_win(ex, cls, style, b, Some(parent), hi)
        && !h.is_invalid()
    {
        return Ok(h);
    }
    // Fallback when Windows rejects cross-process WS_CHILD creation directly.
    let h = make_win(ex, cls, WS_POPUP | WS_CLIPSIBLINGS, b, None, hi)?;
    let show = if vis {
        SWP_SHOWWINDOW
    } else {
        Default::default()
    };
    // SAFETY: Reparenting our newly created popup window into `parent`.
    unsafe {
        let _ = SetParent(h, Some(parent));
        if GetAncestor(h, GA_PARENT) != parent {
            // Explorer has just ended. Shown now, this window would lie on top of everything.
            let _ = DestroyWindow(h);
            return Err(ERROR_INVALID_WINDOW_HANDLE.into());
        }
        SetWindowLongW(h, GWL_STYLE, style.0 as i32);
        let _ = SetWindowPos(
            h,
            None,
            b[0],
            b[1],
            b[2],
            b[3],
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED | show,
        );
    }
    Ok(h)
}

fn create_windows(layer: HWND, mon: &Monitor) -> Result<(HWND, HWND, HWND)> {
    // SAFETY: Querying module handle and Progman's SHELLDLL_DefView sibling if present (Win11 24H2+).
    let (hi, defview) = unsafe {
        let hi: HINSTANCE = GetModuleHandleW(None)?.into();
        let parent = GetAncestor(layer, GA_PARENT);
        let dv = (!parent.is_invalid())
            .then(|| FindWindowExW(Some(parent), None, w!("SHELLDLL_DefView"), None).ok())
            .flatten()
            .filter(|h| !h.is_invalid())
            .map(|h| (parent, h));
        (hi, dv)
    };
    register_classes(hi)?;
    let video = create_child(
        layer,
        w!("NaptopWallpaper"),
        WS_EX_NOREDIRECTIONBITMAP | WS_EX_NOACTIVATE,
        true,
        map_rect(layer, mon),
        hi,
    )?;
    // On 24H2, Progman has WS_EX_NOREDIRECTIONBITMAP so GDI children under WorkerW do not composite;
    // a layered child under Progman below SHELLDLL_DefView stays behind icons while GPU memory is freed.
    // Older Windows draws GDI children of WorkerW, but clips what lies below the video window.
    let (bp, after, bex) = match defview {
        Some((p, dv)) => (p, dv, WS_EX_LAYERED | WS_EX_NOACTIVATE),
        None => (layer, HWND_TOP, WS_EX_NOACTIVATE),
    };
    let b = map_rect(bp, mon);
    let backdrop = create_child(bp, w!("NaptopBackdrop"), bex, false, b, hi)?;
    // SAFETY: Setting opaque layered alpha (when layered) and the initial Z-order given by `after`.
    unsafe {
        if (bex.0 & WS_EX_LAYERED.0) != 0 {
            let _ = SetLayeredWindowAttributes(backdrop, COLORREF(0), 255, LWA_ALPHA);
        }
        let _ = SetWindowPos(
            backdrop,
            Some(after),
            b[0],
            b[1],
            b[2],
            b[3],
            SWP_NOACTIVATE,
        );
    }
    Ok((video, backdrop, after))
}

impl Player {
    pub fn new(layer: HWND, monitor: &Monitor, notify: HWND) -> Result<Player> {
        let (hwnd, backdrop, backdrop_after) = create_windows(layer, monitor)?;
        // SAFETY: Recording notify HWND on our wallpaper window so external destruction posts WM_WALLPAPER_DESTROYED.
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, notify.0 as isize);
        }
        // SAFETY: Device-independent DirectComposition device outlives closed workers during rest.
        let (dcomp, _target, root): (IDCompositionDesktopDevice, _, _) = unsafe {
            let d: IDCompositionDesktopDevice = DCompositionCreateDevice2(None)?;
            let t = d.CreateTargetForHwnd(hwnd, true)?;
            let r = d.CreateVisual()?;
            t.SetRoot(&r)?;
            d.Commit()?;
            (d, t, r)
        };
        Ok(Player {
            hwnd,
            backdrop,
            backdrop_after,
            backdrop_bmp: None,
            notify,
            monitor_handle: monitor.handle,
            screen_size: monitor.rect.size(),
            dcomp,
            _target,
            root,
            current_surface: None,
            visual_token: 0,
            active: None,
            closing: Vec::new(),
            paused: false,
            last_position: 0.0,
        })
    }

    pub(crate) fn hwnd(&self) -> HWND {
        self.hwnd
    }

    fn set_backdrop(&mut self, bmp: HBITMAP) {
        let old = self.backdrop_bmp.replace(bmp);
        // SAFETY: Showing the backdrop DIB at the Z-order given by `backdrop_after`.
        unsafe {
            SetWindowLongPtrW(self.backdrop, GWLP_USERDATA, bmp.0 as isize);
            let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW;
            let _ = SetWindowPos(self.backdrop, Some(self.backdrop_after), 0, 0, 0, 0, flags);
            let _ = InvalidateRect(Some(self.backdrop), None, false);
            let _ = UpdateWindow(self.backdrop);
            if let Some(o) = old {
                let _ = DeleteObject(HGDIOBJ(o.0));
            }
        }
    }

    fn clear_backdrop(&mut self) {
        if let Some(old) = self.backdrop_bmp.take() {
            // SAFETY: Hiding the backdrop if still alive and clearing GWLP_USERDATA before deleting the bitmap.
            unsafe {
                if IsWindow(Some(self.backdrop)).as_bool() {
                    let _ = ShowWindow(self.backdrop, SW_HIDE);
                    SetWindowLongPtrW(self.backdrop, GWLP_USERDATA, 0);
                }
                let _ = DeleteObject(HGDIOBJ(old.0));
            }
        }
    }

    pub fn open(&mut self, path: &str, at: f64) -> Result<()> {
        if let Some(old) = self.active.take() {
            old.send(CMD_STOP);
        }
        self.paused = false;
        self.last_position = at.max(0.0);
        let token = NEXT_TOKEN.fetch_add(1, Ordering::Relaxed);
        self.active = Some(Worker::spawn(
            token,
            self.notify,
            self.monitor_handle,
            self.screen_size,
            path.to_owned(),
            self.last_position,
            self.paused,
        )?);
        Ok(())
    }

    pub fn play(&mut self) {
        self.paused = false;
        if let Some(w) = &self.active {
            w.send(CMD_PLAY);
        }
    }

    pub fn pause(&mut self) {
        self.paused = true;
        self.last_position = self.position();
        if let Some(w) = &self.active {
            w.send(CMD_PAUSE);
        }
    }

    pub fn close(&mut self) {
        self.last_position = self.position();
        if let Some(w) = self.active.take() {
            w.send(CMD_CLOSE);
            self.closing.push(w);
        }
    }

    pub fn position(&self) -> f64 {
        self.active
            .as_ref()
            .map(Worker::position)
            .filter(|p| p.is_finite() && *p >= 0.0)
            .unwrap_or(self.last_position)
    }

    pub fn on_message(&mut self, token: usize, lparam: isize) -> Option<Signal> {
        let raw = lparam as u64;
        let (event, code) = ((raw & 0xFFFF_FFFF) as u32, (raw >> 32) as u32 as i32);
        if event == EV_CLOSED {
            if let Some(idx) = self.closing.iter().position(|w| w.token == token) {
                let worker = self.closing.swap_remove(idx);
                if self.visual_token == token {
                    if let Some(bmp) = worker.take_backdrop() {
                        self.set_backdrop(bmp.into_raw());
                    }
                    // Unbind swap chain only after the backdrop is visible so GPU memory frees cleanly.
                    // SAFETY: Clearing visual content and committing the DirectComposition tree.
                    unsafe {
                        let _ = self.root.SetContent(None);
                        let _ = self.dcomp.Commit();
                    }
                    self.current_surface = None;
                    self.visual_token = 0;
                }
            }
            return None;
        }
        let active = self.active.as_ref()?;
        if active.token != token {
            return None;
        }
        match event {
            EV_SHOWN => {
                let surface = active.take_swapchain()?;
                // SAFETY: Committing the new swap chain before hiding the backdrop avoids any flash.
                if let Err(err) = unsafe {
                    self.root
                        .SetContent(&surface)
                        .and_then(|()| self.dcomp.Commit())
                } {
                    return Some(Signal::Failed(err.code().0));
                }
                self.current_surface = Some(surface);
                self.visual_token = token;
                self.clear_backdrop();
                Some(Signal::Shown)
            }
            EV_FAILED => {
                // The worker has ended. Its last frame stays on screen until the next open or drop.
                self.last_position = self.position();
                self.active = None;
                Some(Signal::Failed(code))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coverage::Rect;
    use crate::video::LIVE_WORKERS;
    use std::path::PathBuf;
    use std::time::{Duration, Instant};
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};

    #[test]
    fn same_shape_is_not_cropped() {
        assert_eq!(cover_crop((1920, 1080), (1920, 1080)), [0.0, 0.0, 1.0, 1.0]);
    }

    #[test]
    fn wide_video_loses_equal_left_and_right() {
        let [l, t, r, b] = cover_crop((1920, 1080), (1920, 1200));
        assert!((l - 0.05).abs() < 1e-6 && (r - 0.95).abs() < 1e-6 && t == 0.0 && b == 1.0);
    }

    #[test]
    fn portrait_video_loses_equal_top_and_bottom() {
        let [l, t, r, b] = cover_crop((1080, 1920), (1920, 1080));
        assert!(
            (t - 0.341_796_88).abs() < 1e-6
                && (b - 0.658_203_1).abs() < 1e-6
                && l == 0.0
                && r == 1.0
        );
    }

    #[test]
    fn unknown_size_is_shown_whole() {
        assert_eq!(cover_crop((0, 0), (1920, 1080)), [0.0, 0.0, 1.0, 1.0]);
    }

    #[test]
    fn no_window_is_left_when_the_desktop_layer_is_gone() {
        let gone = HWND(std::ptr::dangling_mut()); // like the layer of an Explorer that has just ended
        let bounds = [-32000, -32000, 10, 10];
        // SAFETY: Asking for the handle of this test program.
        let hi = unsafe { GetModuleHandleW(None) }.unwrap().into();
        register_classes(hi).unwrap();
        let class = w!("NaptopWallpaper");
        assert!(create_child(gone, class, WS_EX_NOACTIVATE, true, bounds, hi).is_err());
        // SAFETY: Looking for a window of ours outside the desktop layer.
        assert!(unsafe { FindWindowW(class, None) }.is_err());
    }

    fn pump(p: &mut Option<Player>) -> Option<Signal> {
        let (mut msg, mut got) = (MSG::default(), None);
        // SAFETY: Draining pending Win32 messages on the test thread.
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            if msg.message == WM_PLAYER
                && let Some(pl) = p.as_mut()
            {
                got = got.or_else(|| pl.on_message(msg.wParam.0, msg.lParam.0));
            } else {
                // SAFETY: Passing on a message taken from this thread's queue.
                unsafe { DispatchMessageW(&msg) };
            }
        }
        got
    }

    struct TestWindow(HWND);
    impl Drop for TestWindow {
        fn drop(&mut self) {
            // SAFETY: Destroying a window made by this test, also when a check failed.
            let _ = unsafe { DestroyWindow(self.0) };
        }
    }

    /// The screen as it is composed right now, as rows of B, G, R, unused.
    fn screenshot(r: Rect) -> Vec<[u8; 4]> {
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let mut px = vec![[0u8; 4]; (w * h) as usize];
        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        // SAFETY: Copying from the screen into a bitmap, and from there into `px`, which has its size.
        unsafe {
            let screen = GetDC(None);
            let (dc, bmp) = (
                CreateCompatibleDC(Some(screen)),
                CreateCompatibleBitmap(screen, w, h),
            );
            let old = SelectObject(dc, HGDIOBJ(bmp.0));
            BitBlt(dc, 0, 0, w, h, Some(screen), r.left, r.top, SRCCOPY).unwrap();
            SelectObject(dc, old);
            let rows = GetDIBits(
                dc,
                bmp,
                0,
                h as u32,
                Some(px.as_mut_ptr().cast()),
                &mut bmi,
                DIB_RGB_COLORS,
            );
            assert_eq!(rows, h);
            let _ = DeleteObject(HGDIOBJ(bmp.0));
            let _ = DeleteDC(dc);
            ReleaseDC(None, screen);
        }
        px
    }

    #[test]
    #[ignore = "needs a desktop"]
    fn last_frame_stays_on_older_windows() {
        // Stands in for the WorkerW of Windows 10: a plain window with no SHELLDLL_DefView beside it.
        // Its colour stands in for the picture Windows draws there.
        const PICTURE: [u8; 3] = [20, 60, 120]; // B, G, R
        let sample =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/samples/Cảnh biển #1 100%.mp4");
        // On the last display, which is seldom the one a person is using.
        let display = crate::desktop::monitors().pop().unwrap();
        let (x, y) = (display.rect.left + 40, display.rect.top + 40);
        let rect = Rect::new(x, y, x + 320, y + 200);
        // SAFETY: Making a small window that stays on top for the length of this test.
        let layer = unsafe {
            let hi: HINSTANCE = GetModuleHandleW(None).unwrap().into();
            let [b, g, r] = PICTURE.map(u32::from);
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(backdrop_test_layer_proc),
                hInstance: hi,
                lpszClassName: w!("NaptopTestLayer"),
                hbrBackground: CreateSolidBrush(COLORREF(b << 16 | g << 8 | r)),
                ..Default::default()
            });
            TestWindow(
                make_win(
                    WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                    w!("NaptopTestLayer"),
                    WS_POPUP | WS_VISIBLE | WS_CLIPSIBLINGS | WS_CLIPCHILDREN,
                    [x, y, 320, 200],
                    None,
                    hi,
                )
                .unwrap(),
            )
        };
        let mon = Monitor {
            id: "t".into(),
            rect,
            work: rect,
            primary: true,
            handle: display.handle,
        };
        let picture_share = |px: &[[u8; 4]]| {
            let hits = px
                .iter()
                .filter(|p| (0..3).all(|c| p[c].abs_diff(PICTURE[c]) < 8))
                .count();
            hits as f64 / px.len() as f64
        };
        let settle = |p: &mut Option<Player>, done: &dyn Fn(&Player, Option<Signal>) -> bool| {
            let end = Instant::now() + Duration::from_secs(4);
            loop {
                let got = pump(p);
                if p.as_ref().is_none_or(|pl| done(pl, got)) {
                    break;
                }
                assert!(Instant::now() < end, "the player did not answer in time");
                std::thread::sleep(Duration::from_millis(5));
            }
            // A few frames for the desktop to be composed again.
            std::thread::sleep(Duration::from_millis(150));
            pump(p);
        };

        let mut p = None;
        settle(&mut p, &|_, _| true);
        assert!(
            picture_share(&screenshot(rect)) > 0.95,
            "test window hidden"
        );

        p = Some(Player::new(layer.0, &mon, layer.0).unwrap());
        p.as_mut()
            .unwrap()
            .open(sample.to_str().unwrap(), 0.0)
            .unwrap();
        settle(&mut p, &|_, got| got == Some(Signal::Shown));
        assert!(picture_share(&screenshot(rect)) < 0.01, "video not visible");

        p.as_mut().unwrap().pause();
        settle(&mut p, &|_, _| true);
        let paused = screenshot(rect);
        p.as_mut().unwrap().close();
        settle(&mut p, &|pl, _| pl.visual_token == 0);
        let resting = screenshot(rect);
        assert!(picture_share(&resting) < 0.01, "last frame not visible");
        let sum: u64 = paused
            .iter()
            .zip(&resting)
            .map(|(a, b)| (0..3).map(|c| u64::from(a[c].abs_diff(b[c]))).sum::<u64>())
            .sum();
        let mean = sum as f64 / (paused.len() * 3) as f64;
        eprintln!("mean difference between paused and resting: {mean:.2}");
        assert!(mean < 4.0, "resting shows another picture: {mean:.2}");
    }

    unsafe extern "system" fn backdrop_test_layer_proc(
        hwnd: HWND,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
    ) -> LRESULT {
        // SAFETY: The default window procedure paints the class background.
        unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
    }

    #[test]
    #[ignore]
    fn rapid_open_close_drop_leaks_nothing() {
        let sample =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/samples/Cảnh biển #1 100%.mp4");
        let path = sample.to_str().unwrap();
        // SAFETY: Creating hidden test parent and notify windows.
        let hi: HINSTANCE = unsafe { GetModuleHandleW(None).unwrap().into() };
        register_classes(hi).unwrap();
        let parent = make_win(
            WINDOW_EX_STYLE(0),
            w!("NaptopWallpaper"),
            WS_POPUP,
            [0, 0, 320, 200],
            None,
            hi,
        )
        .unwrap();
        let notify = make_win(
            WINDOW_EX_STYLE(0),
            w!("NaptopWallpaper"),
            WINDOW_STYLE(0),
            [0, 0, 0, 0],
            Some(HWND_MESSAGE),
            hi,
        )
        .unwrap();
        let mon = Monitor {
            id: "t".into(),
            rect: Rect::new(0, 0, 320, 200),
            work: Rect::new(0, 0, 320, 200),
            primary: true,
            handle: HMONITOR::default(),
        };
        let handles = || -> u32 {
            let mut n = 0u32;
            // SAFETY: Querying process handle count.
            unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut n).unwrap() };
            n
        };

        // Warm up DComp/DXGI/MF process pools once before recording baseline handles.
        {
            let mut p = Some(Player::new(parent, &mon, notify).unwrap());
            p.as_mut().unwrap().open(path, 0.0).unwrap();
            let end = Instant::now() + Duration::from_secs(3);
            while Instant::now() < end && pump(&mut p) != Some(Signal::Shown) {
                std::thread::sleep(Duration::from_millis(5));
            }
            p.as_mut().unwrap().close();
            std::thread::sleep(Duration::from_millis(100));
            pump(&mut p);
        }
        std::thread::sleep(Duration::from_millis(400));
        let mut none = None;
        pump(&mut none);
        let base_handles = handles();
        assert_eq!(LIVE_WORKERS.load(Ordering::SeqCst), 0);

        for i in 0..50 {
            let mut p = Some(Player::new(parent, &mon, notify).unwrap());
            p.as_mut().unwrap().open(path, (i % 5) as f64).unwrap();
            if i % 3 == 0 {
                p.as_mut().unwrap().close();
                p.as_mut().unwrap().open(path, 0.0).unwrap();
            } else if i % 3 == 1 {
                std::thread::sleep(Duration::from_millis(10));
                pump(&mut p);
                p.as_mut().unwrap().close();
            }
            drop(p);
        }

        let settle = Instant::now() + Duration::from_secs(5);
        let mut final_handles = handles();
        while Instant::now() < settle {
            pump(&mut none);
            final_handles = handles();
            if LIVE_WORKERS.load(Ordering::SeqCst) == 0 && final_handles <= base_handles + 8 {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        // SAFETY: Destroying test windows.
        unsafe {
            let _ = DestroyWindow(parent);
            let _ = DestroyWindow(notify);
        }
        let live = LIVE_WORKERS.load(Ordering::SeqCst);
        eprintln!(
            "stress 50x: base_handles={base_handles} final_handles={final_handles} live_workers={live}"
        );
        assert_eq!(live, 0, "leaked worker threads");
        assert!(
            final_handles <= base_handles + 8,
            "handle leak: base={base_handles} final={final_handles}"
        );
    }
}
