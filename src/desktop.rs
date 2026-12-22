#![allow(unsafe_code)]

use crate::coverage::Rect;
use std::mem::size_of;
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    DISPLAY_DEVICEW, EnumDisplayDevicesW, EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR,
    MONITORINFO, MONITORINFOEXW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EDD_GET_DEVICE_INTERFACE_NAME, EnumWindows, FindWindowExW, FindWindowW, MONITORINFOF_PRIMARY,
    SMTO_NORMAL, SendMessageTimeoutW,
};
use windows::core::{BOOL, PCWSTR, w};

#[derive(Clone, Debug)]
pub struct Monitor {
    pub id: String,
    pub rect: Rect,
    pub work: Rect,
    pub primary: bool,
    pub handle: HMONITOR,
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

unsafe extern "system" fn enum_monitor_proc(
    handle: HMONITOR,
    _hdc: HDC,
    _rect: *mut RECT,
    data: LPARAM,
) -> BOOL {
    // SAFETY: `data` is a valid pointer to `Vec<Monitor>` passed by `monitors()`.
    let out = unsafe { &mut *(data.0 as *mut Vec<Monitor>) };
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
        out.push(Monitor {
            id: device_id(&info.szDevice),
            rect: Rect::new(r.left, r.top, r.right, r.bottom),
            work: Rect::new(w.left, w.top, w.right, w.bottom),
            primary,
            handle,
        });
    }
    BOOL(1)
}

pub fn monitors() -> Vec<Monitor> {
    let mut list = Vec::new();
    let ptr = (&mut list as *mut Vec<Monitor>) as isize;
    // SAFETY: `enum_monitor_proc` receives a live pointer to `list` for the synchronous duration of `EnumDisplayMonitors`.
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(enum_monitor_proc), LPARAM(ptr)) };
    order(&mut list);
    list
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
    let _ = unsafe {
        SendMessageTimeoutW(
            progman,
            0x052C,
            WPARAM(0xD),
            LPARAM(1),
            SMTO_NORMAL,
            1000,
            Some(&mut ignored),
        )
    };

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
}
