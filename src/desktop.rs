#![allow(unsafe_code)]

use crate::coverage::Rect;
use std::mem::size_of;
use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_HEADER,
    DISPLAYCONFIG_SOURCE_DEVICE_NAME, DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes,
    QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
};
use windows::Win32::Foundation::{HWND, LPARAM, LUID, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    DISPLAY_DEVICEW, EnumDisplayDevicesW, EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR,
    MONITORINFO, MONITORINFOEXW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EDD_GET_DEVICE_INTERFACE_NAME, EnumWindows, FindWindowExW, FindWindowW, GA_ROOT, GWL_EXSTYLE,
    GWL_STYLE, GetAncestor, GetClassNameW, GetForegroundWindow, GetLayeredWindowAttributes,
    GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindowVisible, IsZoomed,
    LAYERED_WINDOW_ATTRIBUTES_FLAGS, LWA_ALPHA, MONITORINFOF_PRIMARY, SMTO_ABORTIFHUNG,
    SMTO_NORMAL, SendMessageTimeoutW, WS_CAPTION, WS_EX_LAYERED, WS_EX_TRANSPARENT,
    WindowFromPoint,
};
use windows::core::{BOOL, PCWSTR, w};

#[derive(Clone, Debug)]
pub struct Monitor {
    pub id: String,
    pub rect: Rect,
    pub work: Rect,
    pub primary: bool,
    pub handle: HMONITOR,
    /// How often it refreshes in a second, 0 when Windows does not say.
    pub refresh: u32,
    /// The graphics card that it hangs on.
    pub card: Option<LUID>,
}

fn order(monitors: &mut [Monitor]) {
    monitors.sort_by_key(|m| (!m.primary, m.rect.left, m.rect.top));
}

fn utf16_z(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

fn device_id(sz_device: &[u16; 32]) -> String {
    let mut dd = DISPLAY_DEVICEW {
        cb: size_of::<DISPLAY_DEVICEW>() as u32,
        ..Default::default()
    };
    // SAFETY: sz_device is a null-terminated UTF-16 buffer from GetMonitorInfoW and dd is valid with cb initialized.
    let ok = unsafe {
        EnumDisplayDevicesW(
            PCWSTR(sz_device.as_ptr()),
            0,
            &mut dd,
            EDD_GET_DEVICE_INTERFACE_NAME,
        )
    };
    if ok.as_bool() {
        let id = utf16_z(&dd.DeviceID);
        if !id.is_empty() {
            return id;
        }
    }
    utf16_z(sz_device)
}

/// Refresh rate and graphics card of each display, by the name that Windows gives it.
fn outputs() -> Vec<([u16; 32], u32, LUID)> {
    let (mut paths, mut modes, mut path_count, mut mode_count) = (vec![], vec![], 0, 0);
    // SAFETY: Windows gets the room of both lists, and tells how much of it was used.
    unsafe {
        let flags = QDC_ONLY_ACTIVE_PATHS;
        if GetDisplayConfigBufferSizes(flags, &mut path_count, &mut mode_count).is_err() {
            return Vec::new();
        }
        paths.resize(path_count as usize, Default::default());
        modes.resize(mode_count as usize, Default::default());
        let (p, m) = (paths.as_mut_ptr(), modes.as_mut_ptr());
        if QueryDisplayConfig(flags, &mut path_count, p, &mut mode_count, m, None).is_err() {
            return Vec::new();
        }
    }
    paths.truncate(path_count as usize);
    let one = |p: &windows::Win32::Devices::Display::DISPLAYCONFIG_PATH_INFO| {
        let card = p.sourceInfo.adapterId;
        let mut name = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                adapterId: card,
                id: p.sourceInfo.id,
            },
            ..Default::default()
        };
        // SAFETY: The header is the first field and says how large the whole is.
        let done = unsafe { DisplayConfigGetDeviceInfo((&raw mut name).cast()) };
        let rate = p.targetInfo.refreshRate;
        let rate = (f64::from(rate.Numerator) / f64::from(rate.Denominator.max(1))).round();
        (done == 0).then_some((name.viewGdiDeviceName, rate as u32, card))
    };
    paths.iter().filter_map(one).collect()
}

struct Found {
    outputs: Vec<([u16; 32], u32, LUID)>,
    monitors: Vec<Monitor>,
}

unsafe extern "system" fn enum_monitor_proc(
    handle: HMONITOR,
    _hdc: HDC,
    _rect: *mut RECT,
    data: LPARAM,
) -> BOOL {
    // SAFETY: `data` is a valid pointer to the `Found` of `monitors()`.
    let found = unsafe { &mut *(data.0 as *mut Found) };
    let mut info = MONITORINFOEXW {
        monitorInfo: MONITORINFO {
            cbSize: size_of::<MONITORINFOEXW>() as u32,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: `info` is a properly sized `MONITORINFOEXW` cast to its first field `MONITORINFO`.
    let ok = unsafe { GetMonitorInfoW(handle, (&mut info as *mut MONITORINFOEXW).cast()) };
    if ok.as_bool() {
        let r = info.monitorInfo.rcMonitor;
        let w = info.monitorInfo.rcWork;
        let primary = (info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY) != 0;
        let output = found.outputs.iter().find(|o| o.0 == info.szDevice);
        found.monitors.push(Monitor {
            id: device_id(&info.szDevice),
            rect: Rect::new(r.left, r.top, r.right, r.bottom),
            work: Rect::new(w.left, w.top, w.right, w.bottom),
            primary,
            handle,
            refresh: output.map_or(0, |o| o.1),
            card: output.map(|o| o.2),
        });
    }
    BOOL(1)
}

pub fn work_area(handle: HMONITOR) -> Option<Rect> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` has its size set; a handle that is no longer valid only makes the call fail.
    let ok = unsafe { GetMonitorInfoW(handle, &mut info) };
    let w = info.rcWork;
    ok.as_bool()
        .then(|| Rect::new(w.left, w.top, w.right, w.bottom))
}

pub fn monitors() -> Vec<Monitor> {
    let mut found = Found {
        outputs: outputs(),
        monitors: Vec::new(),
    };
    let ptr = (&raw mut found) as isize;
    // SAFETY: `enum_monitor_proc` receives a live pointer to `found` for the synchronous duration of `EnumDisplayMonitors`.
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(enum_monitor_proc), LPARAM(ptr)) };
    order(&mut found.monitors);
    found.monitors
}

unsafe extern "system" fn find_defview_worker(hwnd: HWND, data: LPARAM) -> BOOL {
    // SAFETY: `hwnd` is enumerated by Windows; `FindWindowExW` safely checks for a child named `SHELLDLL_DefView`.
    let has_defview = unsafe { FindWindowExW(Some(hwnd), None, w!("SHELLDLL_DefView"), None) };
    if has_defview.is_ok_and(|h| !h.is_invalid()) {
        // SAFETY: Query the next top-level WorkerW immediately after the window hosting SHELLDLL_DefView.
        if let Ok(worker) = unsafe { FindWindowExW(None, Some(hwnd), w!("WorkerW"), None) }
            && !worker.is_invalid()
        {
            // SAFETY: `data` points to `Option<HWND>` owned by `icon_layer()`.
            let slot = unsafe { &mut *(data.0 as *mut Option<HWND>) };
            *slot = Some(worker);
            return BOOL(0);
        }
    }
    BOOL(1)
}

pub fn icon_layer() -> Option<HWND> {
    // SAFETY: Standard top-level lookup for the Windows desktop Program Manager window.
    let progman = unsafe { FindWindowW(w!("Progman"), None) }.ok()?;
    if progman.is_invalid() {
        return None;
    }

    // Undocumented message that asks Progman to spawn/prepare the wallpaper WorkerW layer.
    let mut ignored = 0usize;
    // SAFETY: `progman` is a valid HWND and `ignored` is a valid stack slot for the result.
    let sent = unsafe {
        SendMessageTimeoutW(
            progman,
            0x052C,
            WPARAM(0xD),
            LPARAM(1),
            SMTO_NORMAL | SMTO_ABORTIFHUNG,
            1000,
            Some(&mut ignored),
        )
    };
    if sent.0 == 0 {
        return None;
    }

    // Windows 11 24H2+: WorkerW is a child of Progman behind SHELLDLL_DefView.
    // SAFETY: `progman` is a valid HWND.
    if let Ok(worker) = unsafe { FindWindowExW(Some(progman), None, w!("WorkerW"), None) }
        && !worker.is_invalid()
    {
        return Some(worker);
    }

    // Older Windows: WorkerW is a top-level sibling directly after the window hosting SHELLDLL_DefView.
    let mut found: Option<HWND> = None;
    let ptr = (&mut found as *mut Option<HWND>) as isize;
    // SAFETY: `find_defview_worker` receives a live pointer to `found` for the synchronous duration of `EnumWindows`.
    let _ = unsafe { EnumWindows(Some(find_defview_worker), LPARAM(ptr)) };
    found
}

pub fn locale() -> (String, u16) {
    use windows::Win32::Globalization::{GetUserDefaultGeoName, GetUserDefaultUILanguage};

    let mut buf = [0u16; 16];
    // SAFETY: `buf` is a writable UTF-16 buffer passed to `GetUserDefaultGeoName`.
    let len = unsafe { GetUserDefaultGeoName(&mut buf) };
    let region = if len > 0 {
        let count = (len as usize).min(buf.len());
        utf16_z(&buf[..count])
    } else {
        String::new()
    };
    // SAFETY: `GetUserDefaultUILanguage` takes no pointers and reads the current user's UI LANGID.
    let ui_language = unsafe { GetUserDefaultUILanguage() };
    (region, ui_language)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opacity {
    Solid,
    Alpha(u8),
    SeeThrough,
}

#[derive(Clone, Debug)]
pub struct TopWindow {
    pub class: String,
    pub rect: Rect,
    pub opacity: Opacity,
    pub minimized: bool,
    pub cloaked: bool,
    pub maximized: bool,
    pub captioned: bool,
    pub click_through: bool,
    pub ours: bool,
}

const SHELL_CLASSES: &[&str] = &[
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "Windows.UI.Core.CoreWindow",
    "ForegroundStaging",
    "MultitaskingViewFrame",
    "TaskSwitcherWnd",
    "SnipOverlayRootWindow",
    "MicrosoftWindowsTooltip",
];

fn is_shell_surface(class: &str) -> bool {
    class.starts_with("XamlExplorerHostIslandWindow") || SHELL_CLASSES.contains(&class)
}

/// Whether a click at this place goes to the desktop.
pub fn is_desktop_at(x: i32, y: i32) -> bool {
    let mut class = [0; 32];
    // SAFETY: Both calls take any handle, and the text gets the room that it is told about.
    let len = unsafe {
        let root = GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT);
        GetClassNameW(root, &mut class) as usize
    };
    matches!(utf16_z(&class[..len]).as_str(), "Progman" | "WorkerW")
}

pub fn hides_wallpaper(w: &TopWindow) -> bool {
    if w.minimized || w.cloaked || w.click_through || w.ours {
        return false;
    }
    if w.rect.right <= w.rect.left || w.rect.bottom <= w.rect.top {
        return false;
    }
    if !matches!(w.opacity, Opacity::Solid | Opacity::Alpha(255)) {
        return false;
    }
    !is_shell_surface(&w.class)
}

pub fn is_fullscreen(w: &TopWindow, monitor: Rect) -> bool {
    if monitor.right <= monitor.left || monitor.bottom <= monitor.top {
        return false;
    }
    hides_wallpaper(w)
        && !(w.maximized && w.captioned)
        && w.rect.left <= monitor.left
        && w.rect.top <= monitor.top
        && w.rect.right >= monitor.right
        && w.rect.bottom >= monitor.bottom
}

fn window_rect(hwnd: HWND) -> Rect {
    let mut r = RECT::default();
    // SAFETY: `r` is a valid stack `RECT` matching `DWMWA_EXTENDED_FRAME_BOUNDS`.
    let dwm_ok = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&mut r as *mut RECT).cast(),
            size_of::<RECT>() as u32,
        )
    }
    .is_ok();
    if !dwm_ok {
        // SAFETY: `r` is a valid stack `RECT` passed to `GetWindowRect`.
        if unsafe { GetWindowRect(hwnd, &mut r) }.is_err() {
            return Rect::new(0, 0, 0, 0);
        }
    }
    Rect::new(r.left, r.top, r.right, r.bottom)
}

fn window_opacity(hwnd: HWND, ex_style: u32) -> Opacity {
    if (ex_style & WS_EX_LAYERED.0) == 0 {
        return Opacity::Solid;
    }
    let mut alpha = 0u8;
    let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS(0);
    // SAFETY: `alpha` and `flags` are valid stack slots for `GetLayeredWindowAttributes`.
    let ok = unsafe { GetLayeredWindowAttributes(hwnd, None, Some(&mut alpha), Some(&mut flags)) };
    if ok.is_ok() && flags == LWA_ALPHA {
        Opacity::Alpha(alpha)
    } else {
        Opacity::SeeThrough
    }
}

fn window_cloaked(hwnd: HWND) -> bool {
    let mut cloaked = 0u32;
    // SAFETY: `cloaked` is a valid `u32` slot matching `DWMWA_CLOAKED`.
    let ok = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&mut cloaked as *mut u32).cast(),
            size_of::<u32>() as u32,
        )
    };
    ok.is_ok() && cloaked != 0
}

fn inspect_window(hwnd: HWND, current_pid: u32) -> TopWindow {
    let mut class_buf = [0u16; 256];
    // SAFETY: `class_buf` is a writable UTF-16 buffer passed to `GetClassNameW`.
    let len = unsafe { GetClassNameW(hwnd, &mut class_buf) } as usize;
    let class = utf16_z(&class_buf[..len.min(class_buf.len())]);

    // SAFETY: Querying style bits, window state, and owning PID for an enumerated or foreground HWND.
    let (style, ex_style, minimized, maximized, pid) = unsafe {
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        let minimized = IsIconic(hwnd).as_bool();
        let maximized = IsZoomed(hwnd).as_bool();
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        (style, ex_style, minimized, maximized, pid)
    };

    TopWindow {
        class,
        rect: window_rect(hwnd),
        opacity: window_opacity(hwnd, ex_style),
        minimized,
        cloaked: window_cloaked(hwnd),
        maximized,
        captioned: (style & WS_CAPTION.0) == WS_CAPTION.0,
        click_through: (ex_style & WS_EX_TRANSPARENT.0) != 0,
        ours: pid == current_pid,
    }
}

struct TopEnumState {
    current_pid: u32,
    out: Vec<(HWND, TopWindow)>,
}

unsafe extern "system" fn enum_top_window_proc(hwnd: HWND, data: LPARAM) -> BOOL {
    // SAFETY: `IsWindowVisible` safely inspects the enumerated HWND.
    if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
        return BOOL(1);
    }
    // SAFETY: `data` is a live pointer to `TopEnumState` owned by `visible_top_windows()`.
    let state = unsafe { &mut *(data.0 as *mut TopEnumState) };
    state
        .out
        .push((hwnd, inspect_window(hwnd, state.current_pid)));
    BOOL(1)
}

fn visible_top_windows() -> Vec<(HWND, TopWindow)> {
    let mut state = TopEnumState {
        current_pid: std::process::id(),
        out: Vec::new(),
    };
    let ptr = (&mut state as *mut TopEnumState) as isize;
    // SAFETY: `enum_top_window_proc` receives a live pointer to `state` for the synchronous duration of `EnumWindows`.
    let _ = unsafe { EnumWindows(Some(enum_top_window_proc), LPARAM(ptr)) };
    state.out
}

pub fn top_windows() -> Vec<TopWindow> {
    visible_top_windows().into_iter().map(|(_, w)| w).collect()
}

pub fn foreground() -> Option<TopWindow> {
    // SAFETY: `GetForegroundWindow` takes no pointers and returns the active top-level HWND or null.
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.is_invalid() {
        return None;
    }
    // SAFETY: `hwnd` is non-null; confirm it is visible before reporting it as an active foreground window.
    if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
        return None;
    }
    Some(inspect_window(hwnd, std::process::id()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_monitor(left: i32, primary: bool) -> Monitor {
        Monitor {
            id: format!("M{left}"),
            rect: Rect::new(left, 0, left + 1920, 1080),
            work: Rect::new(left, 0, left + 1920, 1040),
            primary,
            handle: HMONITOR::default(),
            refresh: 60,
            card: None,
        }
    }

    fn window() -> TopWindow {
        TopWindow {
            class: "Chrome_WidgetWin_1".into(),
            rect: Rect::new(0, 0, 1920, 1032),
            opacity: Opacity::Solid,
            minimized: false,
            cloaked: false,
            maximized: false,
            captioned: true,
            click_through: false,
            ours: false,
        }
    }

    #[test]
    fn main_monitor_is_first_then_left_to_right() {
        let mut list = vec![
            fake_monitor(1920, false),
            fake_monitor(-1920, false),
            fake_monitor(0, true),
        ];
        order(&mut list);
        let lefts: Vec<i32> = list.iter().map(|m| m.rect.left).collect();
        assert_eq!(lefts, [0, -1920, 1920]);
    }

    #[test]
    fn locale_returns_windows_ui_language_and_region() {
        let (region, ui_language) = locale();
        assert!(ui_language != 0);
        assert!(region.len() <= 3);
    }

    #[test]
    fn solid_windows_hide_the_wallpaper() {
        assert!(hides_wallpaper(&window()));
        assert!(hides_wallpaper(&TopWindow {
            opacity: Opacity::Alpha(255),
            ..window()
        })); // the Claude app does this
    }

    #[test]
    fn windows_you_can_see_through_or_past_do_not() {
        for w in [
            TopWindow {
                opacity: Opacity::Alpha(0),
                ..window()
            }, // NVIDIA Overlay, always full screen
            TopWindow {
                opacity: Opacity::Alpha(230),
                ..window()
            },
            TopWindow {
                opacity: Opacity::SeeThrough,
                ..window()
            },
            TopWindow {
                minimized: true,
                ..window()
            },
            TopWindow {
                cloaked: true,
                ..window()
            },
            TopWindow {
                click_through: true,
                ..window()
            },
            TopWindow {
                ours: true,
                ..window()
            },
            TopWindow {
                rect: Rect::new(0, 0, 0, 0),
                ..window()
            },
        ] {
            assert!(!hides_wallpaper(&w), "{w:?}");
        }
    }

    #[test]
    fn windows_shell_surfaces_do_not() {
        for class in [
            "Progman",
            "WorkerW",
            "Shell_TrayWnd",
            "Shell_SecondaryTrayWnd",
            "Windows.UI.Core.CoreWindow",
            "XamlExplorerHostIslandWindow",
            "XamlExplorerHostIslandWindow_WASDK",
            "ForegroundStaging",
            "MultitaskingViewFrame",
            "TaskSwitcherWnd",
            "SnipOverlayRootWindow",
            "MicrosoftWindowsTooltip",
        ] {
            assert!(
                !hides_wallpaper(&TopWindow {
                    class: class.into(),
                    ..window()
                }),
                "{class}"
            );
        }
    }

    #[test]
    fn fullscreen_is_not_the_same_as_maximized() {
        let screen = Rect::new(0, 0, 1920, 1080);
        let game = TopWindow {
            rect: screen,
            captioned: false,
            ..window()
        };
        assert!(is_fullscreen(&game, screen));
        assert!(!is_fullscreen(
            &TopWindow {
                maximized: true,
                ..window()
            },
            screen
        ));
        assert!(!is_fullscreen(
            &TopWindow {
                rect: screen,
                maximized: true,
                ..window()
            },
            screen
        )); // auto-hidden taskbar
        assert!(!is_fullscreen(
            &TopWindow {
                opacity: Opacity::Alpha(0),
                ..game
            },
            screen
        ));
    }

    #[test]
    #[ignore]
    fn real_windows_with_keys_pressed() {
        use std::collections::{BTreeSet, HashSet};
        use std::process::{Child, Command};
        use std::thread;
        use std::time::{Duration, Instant};
        use windows::Win32::Foundation::GetLastError;
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP,
            SendInput, VIRTUAL_KEY, VK_ESCAPE, VK_LSHIFT, VK_LWIN, VK_S, VK_TAB,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            IsWindow, PostMessageW, SW_SHOWMAXIMIZED, ShowWindow, WM_CLOSE,
        };

        fn is_shown(w: &TopWindow) -> bool {
            !w.cloaked && !w.minimized && w.rect.right > w.rect.left && w.rect.bottom > w.rect.top
        }

        unsafe extern "system" fn collect_hwnds(hwnd: HWND, data: LPARAM) -> BOOL {
            // SAFETY: `data` points to a live `HashSet<isize>` owned by `all_top_hwnds()`.
            let set = unsafe { &mut *(data.0 as *mut HashSet<isize>) };
            set.insert(hwnd.0 as isize);
            BOOL(1)
        }

        fn all_top_hwnds() -> HashSet<isize> {
            let mut set = HashSet::new();
            let ptr = (&mut set as *mut HashSet<isize>) as isize;
            // SAFETY: `collect_hwnds` receives a live pointer to `set` for the duration of `EnumWindows`.
            let _ = unsafe { EnumWindows(Some(collect_hwnds), LPARAM(ptr)) };
            set
        }

        fn key_input(vk: VIRTUAL_KEY, key_up: bool) -> INPUT {
            let flags = if key_up {
                KEYEVENTF_KEYUP
            } else {
                KEYBD_EVENT_FLAGS(0)
            };
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: vk,
                        wScan: 0,
                        dwFlags: flags,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            }
        }

        fn send_key(vk: VIRTUAL_KEY, key_up: bool) -> bool {
            let input = [key_input(vk, key_up)];
            // SAFETY: `input` is a valid 1-element `INPUT` slice with exact element size.
            let sent = unsafe { SendInput(&input, size_of::<INPUT>() as i32) };
            if sent != 1 {
                // SAFETY: Reading the calling thread's last Win32 error after `SendInput`.
                let err = unsafe { GetLastError() };
                println!(
                    "[SendInput] vk=0x{:02X} up={key_up} sent={sent} err={err:?}",
                    vk.0
                );
                return false;
            }
            true
        }

        fn send_chord(keys: &[VIRTUAL_KEY]) -> bool {
            let mut ok = true;
            for (i, &k) in keys.iter().enumerate() {
                ok &= send_key(k, false);
                if i + 1 < keys.len() {
                    thread::sleep(Duration::from_millis(25));
                }
            }
            thread::sleep(Duration::from_millis(50));
            for (i, &k) in keys.iter().rev().enumerate() {
                ok &= send_key(k, true);
                if i + 1 < keys.len() {
                    thread::sleep(Duration::from_millis(25));
                }
            }
            ok
        }

        struct NotepadGuard {
            hwnd: Option<HWND>,
            child: Option<Child>,
        }

        impl Drop for NotepadGuard {
            fn drop(&mut self) {
                if let Some(hwnd) = self.hwnd.take() {
                    // SAFETY: Only closes the Notepad window that this test created.
                    let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
                    let deadline = Instant::now() + Duration::from_millis(2500);
                    while Instant::now() < deadline {
                        // SAFETY: Polling whether our Notepad window has closed.
                        if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
                            break;
                        }
                        thread::sleep(Duration::from_millis(50));
                    }
                    // SAFETY: Only force-kill `child` if our Notepad window is still alive and owned by `child`.
                    if unsafe { IsWindow(Some(hwnd)) }.as_bool()
                        && let Some(child) = self.child.as_mut()
                    {
                        let mut pid = 0u32;
                        // SAFETY: Reading the owning PID of our Notepad window.
                        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
                        if pid == child.id() {
                            let _ = child.kill();
                        }
                    }
                }
                if let Some(mut child) = self.child.take() {
                    let _ = child.try_wait();
                }
            }
        }

        struct OverlayGuard {
            active: bool,
            opened: HashSet<isize>,
        }

        impl OverlayGuard {
            fn dismiss(&mut self) {
                if !self.active {
                    return;
                }
                self.active = false;
                send_chord(&[VK_ESCAPE]);
                if self.opened.is_empty() {
                    thread::sleep(Duration::from_millis(250));
                    return;
                }
                let deadline = Instant::now() + Duration::from_millis(2500);
                let mut retried = false;
                while Instant::now() < deadline {
                    let shown: HashSet<isize> = visible_top_windows()
                        .into_iter()
                        .filter(|(_, w)| is_shown(w))
                        .map(|(h, _)| h.0 as isize)
                        .collect();
                    if !self.opened.iter().any(|k| shown.contains(k)) {
                        return;
                    }
                    if !retried
                        && deadline.saturating_duration_since(Instant::now())
                            < Duration::from_millis(1200)
                    {
                        send_chord(&[VK_ESCAPE]);
                        retried = true;
                    }
                    thread::sleep(Duration::from_millis(100));
                }
            }
        }

        impl Drop for OverlayGuard {
            fn drop(&mut self) {
                self.dismiss();
            }
        }

        let started = Instant::now();
        let mut failures: Vec<String> = Vec::new();

        // 1. Start our own maximised Notepad, check Notepad hides and CEF-OSC-WIDGET does not.
        let before_hwnds = all_top_hwnds();
        let child = match Command::new("notepad.exe").spawn() {
            Ok(c) => Some(c),
            Err(err) => {
                failures.push(format!("failed to start notepad.exe: {err}"));
                None
            }
        };
        let mut notepad = NotepadGuard { hwnd: None, child };

        if notepad.child.is_some() {
            let find_deadline = Instant::now() + Duration::from_secs(4);
            while Instant::now() < find_deadline {
                if let Some((hwnd, _)) = visible_top_windows().into_iter().find(|(h, w)| {
                    !before_hwnds.contains(&(h.0 as isize))
                        && w.class.eq_ignore_ascii_case("Notepad")
                }) {
                    notepad.hwnd = Some(hwnd);
                    break;
                }
                thread::sleep(Duration::from_millis(50));
            }

            if let Some(hwnd) = notepad.hwnd {
                // SAFETY: Maximising only the Notepad window this test created.
                let _ = unsafe { ShowWindow(hwnd, SW_SHOWMAXIMIZED) };
                let max_deadline = Instant::now() + Duration::from_millis(1500);
                while Instant::now() < max_deadline {
                    let w = inspect_window(hwnd, std::process::id());
                    if w.maximized && w.rect.right > w.rect.left && w.rect.bottom > w.rect.top {
                        break;
                    }
                    thread::sleep(Duration::from_millis(50));
                }

                let current = visible_top_windows();
                for (_, w) in &current {
                    println!(
                        "[desktop] hides={:<5} class={:?} rect={:?} opacity={:?} min={} cloaked={} max={} cap={} click_through={}",
                        hides_wallpaper(w),
                        w.class,
                        w.rect,
                        w.opacity,
                        w.minimized,
                        w.cloaked,
                        w.maximized,
                        w.captioned,
                        w.click_through,
                    );
                }

                let notepad_win = current
                    .iter()
                    .find(|(h, _)| *h == hwnd)
                    .map(|(_, w)| w.clone())
                    .unwrap_or_else(|| inspect_window(hwnd, std::process::id()));
                if !hides_wallpaper(&notepad_win) {
                    failures.push(format!(
                        "Notepad did not hide the wallpaper: {notepad_win:?}"
                    ));
                }
            } else {
                failures.push("new Notepad window did not appear within 4s".into());
            }
        }

        let cef_windows: Vec<TopWindow> = top_windows()
            .into_iter()
            .filter(|w| w.class == "CEF-OSC-WIDGET")
            .collect();
        println!("[desktop] CEF-OSC-WIDGET count={}", cef_windows.len());
        for w in cef_windows {
            if hides_wallpaper(&w) {
                failures.push(format!("CEF-OSC-WIDGET hid the wallpaper: {w:?}"));
            }
        }
        // Close our Notepad before running overlay checks.
        drop(notepad);
        thread::sleep(Duration::from_millis(250));

        // 2. Open Start, Task View, and Win+Shift+S for ~2s each and check no new window hides.
        let overlays: &[(&str, &[VIRTUAL_KEY])] = &[
            ("Start", &[VK_LWIN]),
            ("Task View", &[VK_LWIN, VK_TAB]),
            ("Win+Shift+S", &[VK_LWIN, VK_LSHIFT, VK_S]),
        ];

        for &(name, keys) in overlays {
            let before = visible_top_windows();
            let before_shown: HashSet<isize> = before
                .iter()
                .filter(|(_, w)| is_shown(w))
                .map(|(h, _)| h.0 as isize)
                .collect();
            let before_hiding: HashSet<isize> = before
                .iter()
                .filter(|(_, w)| hides_wallpaper(w))
                .map(|(h, _)| h.0 as isize)
                .collect();

            let mut guard = OverlayGuard {
                active: true,
                opened: HashSet::new(),
            };
            let mut logged_classes: BTreeSet<String> = BTreeSet::new();
            let mut offending_classes: BTreeSet<String> = BTreeSet::new();

            if !send_chord(keys) {
                failures.push(format!("{name}: SendInput failed"));
            }

            let observe_start = Instant::now();
            let observe_end = observe_start + Duration::from_secs(2);
            let mut logged_fg = false;
            while Instant::now() < observe_end {
                if !logged_fg && observe_start.elapsed() >= Duration::from_millis(600) {
                    let fg = foreground().map(|w| (w.class, w.rect, w.opacity));
                    println!("[{name}] foreground={fg:?}");
                    logged_fg = true;
                }
                for (hwnd, w) in visible_top_windows() {
                    let key = hwnd.0 as isize;
                    let hiding = hides_wallpaper(&w);
                    if is_shown(&w) && !before_shown.contains(&key) {
                        guard.opened.insert(key);
                        if logged_classes.insert(w.class.clone()) {
                            println!(
                                "[{name}] appeared: hides={hiding} class={:?} rect={:?} opacity={:?}",
                                w.class, w.rect, w.opacity
                            );
                        }
                    }
                    if hiding
                        && !before_hiding.contains(&key)
                        && offending_classes.insert(w.class.clone())
                    {
                        println!(
                            "[{name}] HIDES WALLPAPER: class={} rect={:?} opacity={:?} max={} cap={} click_through={}",
                            w.class, w.rect, w.opacity, w.maximized, w.captioned, w.click_through,
                        );
                    }
                }
                thread::sleep(Duration::from_millis(150));
            }

            guard.dismiss();
            thread::sleep(Duration::from_millis(250));

            for class in offending_classes {
                failures.push(format!("{name} opened window hiding wallpaper: {class}"));
            }
        }

        println!(
            "real_windows_with_keys_pressed finished in {:.2}s",
            started.elapsed().as_secs_f64()
        );
        assert!(
            failures.is_empty(),
            "real_windows_with_keys_pressed failures:\n{}",
            failures.join("\n")
        );
    }
}
