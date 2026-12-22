#![allow(unsafe_code)]

use crate::coverage::{self, Rect};
use crate::desktop::{self, Monitor};
use crate::player::{Player, Signal, WM_PLAYER, WM_WALLPAPER_DESTROYED};
use crate::settings::Settings;
use crate::state::{Action, Machine, Reasons, Status};
use crate::text::{self, Lang};
use std::cell::RefCell;
use std::ffi::c_void;
use std::mem::size_of;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::time::Instant;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::LibraryLoader::{
    GetModuleHandleW, GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::Win32::System::Power::{
    HPOWERNOTIFY, POWERBROADCAST_SETTING, RegisterPowerSettingNotification,
    UnregisterPowerSettingNotification,
};
use windows::Win32::System::RemoteDesktop::{
    NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification, WTSUnRegisterSessionNotification,
};
use windows::Win32::System::SystemServices::GUID_SESSION_DISPLAY_STATUS;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{HRESULT, PCSTR, PCWSTR, Result, w};

#[allow(dead_code)] // Used by ui in Task 8.
pub const WINDOW_CLASS: &str = "NaptopBackground";
const SETTINGS_CLASS: PCWSTR = w!("NaptopSettings");

const WM_RELOAD: u32 = WM_APP + 2;
const WM_SET_PAUSED: u32 = WM_APP + 3;
const WM_STATUS: u32 = WM_APP + 4;
const WM_TRAY: u32 = WM_APP + 6;
const WM_DISPLAY_OFF: u32 = WM_APP + 7;
const WM_SESSION: u32 = WM_APP + 8;
const WM_SHELL_RESTARTED: u32 = WM_APP + 9;

const TIMER_EVAL: usize = 1;
const TIMER_NEXT_CHECK: usize = 2;
const TIMER_REATTACH: usize = 3;
const TIMER_DISPLAY: usize = 4;
const TIMER_WALLPAPER_CHECK: usize = 5;
const TIMER_TRAY: usize = 6;

const EVAL_DEBOUNCE_MS: u32 = 250;
const REATTACH_INTERVAL_MS: u32 = 500;
const REATTACH_MAX_ATTEMPTS: u32 = 20;
const DISPLAY_SETTLE_MS: u32 = 1000;
const WALLPAPER_CHECK_MS: u32 = 250;
const TRAY_RETRY_MS: u32 = 2000;

const TRAY_UID: u32 = 1;
const IDM_OPEN: usize = 1;
const IDM_TOGGLE_PAUSE: usize = 2;
const IDM_EXIT: usize = 3;

const ICON_RESOURCE_ID: usize = 1;

// Shared with out-of-context WinEvent callback, which receives no user-data pointer.
static BG_HWND: AtomicUsize = AtomicUsize::new(0);
static EVAL_SCHEDULED: AtomicBool = AtomicBool::new(false);
// Registered message Explorer sends when its taskbar is new. Read before App is borrowed.
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

pub struct Remote(HWND);

impl Remote {
    pub fn find() -> Option<Remote> {
        // SAFETY: Looking up our own background window by its static class name.
        let hwnd = unsafe { FindWindowW(w!("NaptopBackground"), None) }.ok()?;
        (!hwnd.is_invalid()).then_some(Remote(hwnd))
    }

    pub fn reload(&self) {
        // SAFETY: Posting WM_RELOAD never blocks the caller.
        let _ = unsafe { PostMessageW(Some(self.0), WM_RELOAD, WPARAM(0), LPARAM(0)) };
    }

    pub fn set_paused(&self, paused: bool) {
        // SAFETY: Posting WM_SET_PAUSED carries only 0 or 1 and never blocks.
        let _ = unsafe {
            PostMessageW(
                Some(self.0),
                WM_SET_PAUSED,
                WPARAM(usize::from(paused)),
                LPARAM(0),
            )
        };
    }

    pub fn status(&self, monitor: usize) -> Option<(Status, bool)> {
        let mut raw = 0usize;
        // SAFETY: Querying monitor status with a strict 200 ms timeout; result is decoded safely.
        let ok = unsafe {
            SendMessageTimeoutW(
                self.0,
                WM_STATUS,
                WPARAM(monitor),
                LPARAM(0),
                SMTO_ABORTIFHUNG | SMTO_BLOCK,
                200,
                Some(&mut raw),
            )
        };
        if ok.0 == 0 {
            return None;
        }
        Status::decode(raw as isize)
    }
}

fn is_missing_hresult(code: i32) -> bool {
    let hr = HRESULT(code);
    hr == ERROR_FILE_NOT_FOUND.to_hresult()
        || hr == ERROR_PATH_NOT_FOUND.to_hresult()
        || hr == ERROR_INVALID_DRIVE.to_hresult()
        || hr == ERROR_NOT_READY.to_hresult()
        || hr == ERROR_BAD_NETPATH.to_hresult()
        || hr == ERROR_DEV_NOT_EXIST.to_hresult()
        || hr == ERROR_BAD_NET_NAME.to_hresult()
        || hr == STG_E_FILENOTFOUND
        || hr == STG_E_PATHNOTFOUND
}

fn enable_dark_menus() {
    // Undocumented uxtheme ordinals (135 = SetPreferredAppMode, 136 = FlushMenuThemes)
    // let Win32 popup menus follow Windows dark mode; silently stay light if unavailable.
    // SAFETY: Loading uxtheme.dll from System32 and calling optional ordinals if resolved.
    unsafe {
        let Ok(hmod) = LoadLibraryExW(w!("uxtheme.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) else {
            return;
        };
        if let Some(proc) = GetProcAddress(hmod, PCSTR(135 as *const u8)) {
            let set_mode: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(proc);
            let _ = set_mode(1); // AllowDark
        }
        if let Some(proc) = GetProcAddress(hmod, PCSTR(136 as *const u8)) {
            let flush: unsafe extern "system" fn() = std::mem::transmute(proc);
            flush();
        }
        let _ = FreeLibrary(hmod);
    }
}

fn schedule_eval() {
    if EVAL_SCHEDULED.swap(true, Ordering::AcqRel) {
        return;
    }
    let raw = BG_HWND.load(Ordering::Acquire);
    if raw == 0 {
        EVAL_SCHEDULED.store(false, Ordering::Release);
        return;
    }
    // SAFETY: Setting the 250 ms coalesce timer on our background window from its own UI thread.
    let set = unsafe {
        SetTimer(
            Some(HWND(raw as *mut c_void)),
            TIMER_EVAL,
            EVAL_DEBOUNCE_MS,
            None,
        )
    };
    if set == 0 {
        EVAL_SCHEDULED.store(false, Ordering::Release);
    }
}

unsafe extern "system" fn win_event_proc(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    _id_event_thread: u32,
    _event_time: u32,
) {
    if id_object != OBJID_WINDOW.0 || id_child != CHILDID_SELF as i32 {
        return;
    }
    if hwnd.is_invalid() {
        if event == EVENT_SYSTEM_FOREGROUND {
            schedule_eval();
        }
        return;
    }
    // SAFETY: Filtering to root top-level windows. On out-of-context DESTROY the window may
    // already be gone (returning null), whereas child controls resolve to a distinct root HWND.
    let root = unsafe { GetAncestor(hwnd, GA_ROOT) };
    if root == hwnd || (event == EVENT_OBJECT_DESTROY && root.is_invalid()) {
        schedule_eval();
    }
}

struct ComGuard;
impl Drop for ComGuard {
    fn drop(&mut self) {
        // SAFETY: Balances successful CoInitializeEx on this thread.
        unsafe { CoUninitialize() };
    }
}

struct WinEventHooks {
    global: Vec<HWINEVENTHOOK>,
    fg_location: Option<(u32, HWINEVENTHOOK)>,
}

impl WinEventHooks {
    fn install() -> Self {
        let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
        let ranges = [
            (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
            (EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZEEND),
            (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
            (EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE),
            (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
        ];
        let mut global = Vec::with_capacity(ranges.len());
        for (min, max) in ranges {
            // SAFETY: Out-of-context WinEvent hook skipping our own process.
            let hook =
                unsafe { SetWinEventHook(min, max, None, Some(win_event_proc), 0, 0, flags) };
            if !hook.is_invalid() {
                global.push(hook);
            }
        }
        Self {
            global,
            fg_location: None,
        }
    }

    fn sync_foreground(&mut self, current_pid: u32) {
        // SAFETY: Querying the foreground window's owning thread and process ID.
        let want_tid = unsafe {
            let fg = GetForegroundWindow();
            if fg.is_invalid() {
                None
            } else {
                let mut pid = 0u32;
                let tid = GetWindowThreadProcessId(fg, Some(&mut pid));
                (tid != 0 && pid != current_pid).then_some(tid)
            }
        };
        if self.fg_location.map(|(tid, _)| tid) == want_tid {
            return;
        }
        if let Some((_, old)) = self.fg_location.take() {
            // SAFETY: Unhooking our previous foreground location hook.
            let _ = unsafe { UnhookWinEvent(old) };
        }
        if let Some(tid) = want_tid {
            // SAFETY: Scoping EVENT_OBJECT_LOCATIONCHANGE to the foreground window's thread avoids
            // mouse/tooltip churn from background processes.
            let hook = unsafe {
                SetWinEventHook(
                    EVENT_OBJECT_LOCATIONCHANGE,
                    EVENT_OBJECT_LOCATIONCHANGE,
                    None,
                    Some(win_event_proc),
                    0,
                    tid,
                    WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                )
            };
            if !hook.is_invalid() {
                self.fg_location = Some((tid, hook));
            }
        }
    }
}

impl Drop for WinEventHooks {
    fn drop(&mut self) {
        if let Some((_, h)) = self.fg_location.take() {
            // SAFETY: Unhooking our foreground location hook on exit.
            let _ = unsafe { UnhookWinEvent(h) };
        }
        for h in self.global.drain(..) {
            // SAFETY: Unhooking our global WinEvent hooks on exit.
            let _ = unsafe { UnhookWinEvent(h) };
        }
    }
}

struct Slot {
    monitor: Monitor,
    video: Option<String>,
    machine: Machine,
    player: Option<Player>,
    saved_pos: f64,
}

struct App {
    hwnd: HWND,
    tray_icon: HICON,
    owns_tray_icon: bool,
    tray_added: bool,
    current_pid: u32,
    lang: Lang,
    layer: Option<HWND>,
    slots: Vec<Slot>,
    pending_positions: Vec<(String, f64)>,
    hooks: WinEventHooks,
    wts_registered: bool,
    power_notify: Option<HPOWERNOTIFY>,
    session_locked: bool,
    session_disconnected: bool,
    display_off: bool,
    user_paused: bool,
    unsupported: bool,
    reattach_pending: bool,
    reattach_attempts: u32,
    exiting: bool,
}

impl App {
    fn new(hwnd: HWND, hinstance: HINSTANCE) -> Self {
        let (tray_icon, owns_tray_icon) = load_tray_icon(hinstance);
        let lang = read_language();
        // SAFETY: Registering session lock/disconnect notifications for this session.
        let wts_registered =
            unsafe { WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) }.is_ok();

        Self {
            hwnd,
            tray_icon,
            owns_tray_icon,
            tray_added: false,
            current_pid: std::process::id(),
            lang,
            layer: None,
            slots: Vec::new(),
            pending_positions: Vec::new(),
            hooks: WinEventHooks::install(),
            wts_registered,
            power_notify: None,
            session_locked: false,
            session_disconnected: false,
            display_off: false,
            user_paused: false,
            unsupported: false,
            reattach_pending: false,
            reattach_attempts: 0,
            exiting: false,
        }
    }

    fn start(&mut self) {
        self.add_tray_icon();
        self.start_reattach(false);
    }

    fn tray_nid(&self) -> NOTIFYICONDATAW {
        let mut nid = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: TRAY_UID,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: WM_TRAY,
            hIcon: self.tray_icon,
            ..Default::default()
        };
        for (dst, src) in nid.szTip.iter_mut().zip("Naptop".encode_utf16()) {
            *dst = src;
        }
        nid
    }

    fn add_tray_icon(&mut self) {
        let nid = self.tray_nid();
        // SAFETY: Adding our tray icon, or refreshing it when the taskbar still has it. The shell is
        // often too busy for this at logon, so try again until it works.
        unsafe {
            self.tray_added = Shell_NotifyIconW(NIM_ADD, &nid).as_bool()
                || Shell_NotifyIconW(NIM_MODIFY, &nid).as_bool();
            if self.tray_added {
                let _ = KillTimer(Some(self.hwnd), TIMER_TRAY);
            } else {
                SetTimer(Some(self.hwnd), TIMER_TRAY, TRAY_RETRY_MS, None);
            }
        }
    }

    fn remove_tray_icon(&mut self) {
        if !self.tray_added {
            return;
        }
        let nid = self.tray_nid();
        // SAFETY: Removing our tray icon on exit.
        let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &nid) };
        self.tray_added = false;
    }

    fn save_positions(&mut self) {
        for slot in &self.slots {
            let pos = slot
                .player
                .as_ref()
                .map(Player::position)
                .filter(|p| p.is_finite() && *p >= 0.0)
                .unwrap_or(slot.saved_pos);
            if pos > 0.0 {
                if let Some(entry) = self
                    .pending_positions
                    .iter_mut()
                    .find(|(id, _)| id == &slot.monitor.id)
                {
                    entry.1 = pos;
                } else {
                    self.pending_positions.push((slot.monitor.id.clone(), pos));
                }
            }
        }
    }

    fn start_reattach(&mut self, preserve_positions: bool) {
        if self.exiting {
            return;
        }
        if preserve_positions {
            self.save_positions();
        } else {
            self.pending_positions.clear();
        }
        for slot in &mut self.slots {
            slot.player = None;
        }
        self.layer = None;
        self.unsupported = false;
        self.reattach_pending = true;
        self.reattach_attempts = 0;
        self.try_reattach();
    }

    fn try_reattach(&mut self) {
        if self.exiting || !self.reattach_pending {
            return;
        }
        if let Some(layer) = desktop::icon_layer() {
            // SAFETY: Stopping reattach retry timer after finding the icon layer.
            let _ = unsafe { KillTimer(Some(self.hwnd), TIMER_REATTACH) };
            self.reattach_pending = false;
            self.unsupported = false;
            self.layer = Some(layer);

            let mons = desktop::monitors();
            let settings = Settings::open(windows_registry::CURRENT_USER).ok();
            let saved = std::mem::take(&mut self.pending_positions);

            self.slots.clear();
            for m in mons {
                let video = settings.as_ref().and_then(|s| s.video(&m.id));
                let saved_pos = saved
                    .iter()
                    .find(|(id, _)| id == &m.id)
                    .map_or(0.0, |(_, p)| *p);
                let machine = if video.is_some() {
                    Machine::waiting()
                } else {
                    Machine::new()
                };
                self.slots.push(Slot {
                    monitor: m,
                    video,
                    machine,
                    player: None,
                    saved_pos,
                });
            }
            self.eval();
            return;
        }

        self.reattach_attempts += 1;
        if self.reattach_attempts >= REATTACH_MAX_ATTEMPTS {
            // SAFETY: Stopping reattach timer after exhausting retries.
            let _ = unsafe { KillTimer(Some(self.hwnd), TIMER_REATTACH) };
            self.reattach_pending = false;
            self.unsupported = true;
            if self.slots.is_empty() {
                for m in desktop::monitors() {
                    self.slots.push(Slot {
                        monitor: m,
                        video: None,
                        machine: Machine::new(),
                        player: None,
                        saved_pos: 0.0,
                    });
                }
            }
            return;
        }
        // SAFETY: Scheduling next 500 ms reattach retry.
        let _ = unsafe { SetTimer(Some(self.hwnd), TIMER_REATTACH, REATTACH_INTERVAL_MS, None) };
    }

    fn apply_action(&mut self, idx: usize, action: Action, now: Instant) {
        match action {
            Action::Nothing => {}
            Action::Open => {
                let Some(layer) = self.layer else { return };
                let Some(path) = self.slots[idx].video.clone() else {
                    return;
                };
                if self.slots[idx].player.is_none() {
                    match Player::new(layer, &self.slots[idx].monitor, self.hwnd) {
                        Ok(p) => self.slots[idx].player = Some(p),
                        Err(err) => {
                            let code = err.code().0;
                            let next =
                                self.slots[idx]
                                    .machine
                                    .failed(is_missing_hresult(code), code, now);
                            self.apply_action(idx, next, now);
                            return;
                        }
                    }
                }
                let at = self.slots[idx].saved_pos;
                if let Some(player) = self.slots[idx].player.as_mut()
                    && let Err(err) = player.open(&path, at)
                {
                    let code = err.code().0;
                    let next = self.slots[idx]
                        .machine
                        .failed(is_missing_hresult(code), code, now);
                    self.apply_action(idx, next, now);
                }
            }
            Action::Play => {
                if let Some(player) = self.slots[idx].player.as_mut() {
                    player.play();
                }
            }
            Action::Pause => {
                let slot = &mut self.slots[idx];
                if let Some(player) = slot.player.as_mut() {
                    slot.saved_pos = player.position();
                    player.pause();
                }
            }
            Action::Close => {
                let slot = &mut self.slots[idx];
                if let Some(player) = slot.player.as_mut() {
                    slot.saved_pos = player.position();
                    player.close();
                }
            }
            Action::Drop => self.slots[idx].player = None,
        }
    }

    fn eval(&mut self) {
        if self.exiting || self.unsupported || self.reattach_pending {
            return;
        }
        self.hooks.sync_foreground(self.current_pid);

        // One pass over top_windows() serves every monitor; fullscreen applies to all monitors.
        let windows = desktop::top_windows();
        let covers: Vec<Rect> = windows
            .iter()
            .filter(|w| desktop::hides_wallpaper(w))
            .map(|w| w.rect)
            .collect();
        let fg = desktop::foreground();
        let fullscreen = fg.as_ref().is_some_and(|w| {
            self.slots
                .iter()
                .any(|slot| desktop::is_fullscreen(w, slot.monitor.rect))
        });

        let now = Instant::now();
        let locked = self.session_locked || self.session_disconnected;
        for idx in 0..self.slots.len() {
            // The taskbar can move, hide or change its size without a display change.
            if let Some(work) = desktop::work_area(self.slots[idx].monitor.handle) {
                self.slots[idx].monitor.work = work;
            }
            let covered = coverage::is_covered(self.slots[idx].monitor.work, &covers);
            let reasons = Reasons {
                covered,
                fullscreen,
                locked,
                display_off: self.display_off,
                user_paused: self.user_paused,
            };
            // Opening while paused by the person is followed by the pause right away.
            loop {
                match self.slots[idx].machine.update(reasons, now) {
                    Action::Nothing => break,
                    action => self.apply_action(idx, action, now),
                }
            }
        }
        self.schedule_next_check(now);
    }

    fn schedule_next_check(&self, now: Instant) {
        let earliest = self
            .slots
            .iter()
            .filter_map(|s| s.machine.next_check())
            .min();
        match earliest {
            Some(deadline) => {
                let ms = deadline
                    .saturating_duration_since(now)
                    .as_millis()
                    .clamp(10, u32::MAX as u128) as u32;
                // SAFETY: Scheduling timer for the earliest state-machine transition (rest or retry).
                let _ = unsafe { SetTimer(Some(self.hwnd), TIMER_NEXT_CHECK, ms, None) };
            }
            None => {
                // SAFETY: Stopping next-check timer when idle so the background process wakes 0 times.
                let _ = unsafe { KillTimer(Some(self.hwnd), TIMER_NEXT_CHECK) };
            }
        }
    }

    fn reload(&mut self) {
        let Ok(settings) = Settings::open(windows_registry::CURRENT_USER) else {
            return;
        };
        let (region, ui_lang) = desktop::locale();
        self.lang = text::detect(settings.language().as_deref(), &region, ui_lang);

        if self.unsupported {
            self.start_reattach(true);
        }
        if self.reattach_pending {
            return;
        }
        let now = Instant::now();
        for idx in 0..self.slots.len() {
            let desired = settings.video(&self.slots[idx].monitor.id);
            let changed = desired != self.slots[idx].video;
            let retry = desired.is_some()
                && matches!(
                    self.slots[idx].machine.status(false),
                    Status::Missing | Status::Failed(_)
                );
            if changed || retry {
                self.slots[idx].video = desired;
                self.slots[idx].saved_pos = 0.0;
                let present = self.slots[idx].video.is_some();
                let action = self.slots[idx].machine.set_video(present);
                self.apply_action(idx, action, now);
            }
        }
        self.eval();
    }

    fn set_paused(&mut self, paused: bool) {
        if self.user_paused == paused {
            return;
        }
        self.user_paused = paused;
        self.eval();
    }

    fn query_status(&self, monitor: usize) -> isize {
        encode_monitor_status(
            self.slots.len(),
            self.unsupported,
            self.user_paused,
            monitor,
            |i| self.slots[i].machine.status(self.user_paused),
        )
    }

    fn verify_icon_layer(&mut self) {
        if self.exiting || self.reattach_pending || self.unsupported {
            return;
        }
        let current_layer = desktop::icon_layer();
        let all_alive = self.slots.iter().all(|s| {
            s.player.as_ref().is_none_or(|p| {
                // SAFETY: Checking whether our wallpaper child window is still alive.
                unsafe { IsWindow(Some(p.hwnd())) }.as_bool()
            })
        });
        if current_layer != self.layer || !all_alive {
            self.start_reattach(true);
        }
    }

    fn on_player_message(&mut self, token: usize, lparam: isize) {
        for idx in 0..self.slots.len() {
            let sig = self.slots[idx]
                .player
                .as_mut()
                .and_then(|p| p.on_message(token, lparam));
            if let Some(sig) = sig {
                if let Signal::Failed(code) = sig {
                    if let Some(p) = &self.slots[idx].player {
                        self.slots[idx].saved_pos = p.position();
                    }
                    let now = Instant::now();
                    let action =
                        self.slots[idx]
                            .machine
                            .failed(is_missing_hresult(code), code, now);
                    self.apply_action(idx, action, now);
                    self.schedule_next_check(now);
                }
                break;
            }
        }
    }

    fn on_wallpaper_destroyed(&mut self, destroyed_raw: usize) {
        if self.exiting || self.reattach_pending {
            return;
        }
        let matches = self.slots.iter().any(|s| {
            s.player
                .as_ref()
                .is_some_and(|p| p.hwnd().0 as usize == destroyed_raw)
        });
        if matches {
            self.start_reattach(true);
        }
    }

    fn on_wts_session(&mut self, event: u32) {
        let changed = match event {
            WTS_SESSION_LOCK => {
                let prev = self.session_locked;
                self.session_locked = true;
                !prev
            }
            WTS_SESSION_UNLOCK => {
                let prev = self.session_locked;
                self.session_locked = false;
                prev
            }
            WTS_CONSOLE_DISCONNECT | WTS_REMOTE_DISCONNECT => {
                let prev = self.session_disconnected;
                self.session_disconnected = true;
                !prev
            }
            WTS_CONSOLE_CONNECT | WTS_REMOTE_CONNECT => {
                let prev = self.session_disconnected;
                self.session_disconnected = false;
                prev
            }
            _ => false,
        };
        if changed {
            self.eval();
        }
    }

    fn set_display_off(&mut self, off: bool) {
        if self.display_off != off {
            self.display_off = off;
            self.eval();
        }
    }

    fn begin_exit(&mut self) {
        if self.exiting {
            return;
        }
        self.exiting = true;
        // SAFETY: Canceling any active timers before tearing down windows.
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_EVAL);
            let _ = KillTimer(Some(self.hwnd), TIMER_NEXT_CHECK);
            let _ = KillTimer(Some(self.hwnd), TIMER_REATTACH);
            let _ = KillTimer(Some(self.hwnd), TIMER_DISPLAY);
            let _ = KillTimer(Some(self.hwnd), TIMER_WALLPAPER_CHECK);
            let _ = KillTimer(Some(self.hwnd), TIMER_TRAY);
        }
        self.slots.clear();
        self.remove_tray_icon();
        // SAFETY: Asking an open settings window to close asynchronously without blocking.
        if let Ok(settings) = unsafe { FindWindowW(SETTINGS_CLASS, None) }
            && !settings.is_invalid()
        {
            let _ = unsafe { PostMessageW(Some(settings), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
        // SAFETY: Exiting the background message loop cleanly.
        unsafe { PostQuitMessage(0) };
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.slots.clear();
        self.remove_tray_icon();
        if self.wts_registered {
            // SAFETY: Unregistering session notifications for our window.
            let _ = unsafe { WTSUnRegisterSessionNotification(self.hwnd) };
            self.wts_registered = false;
        }
        if let Some(handle) = self.power_notify.take() {
            // SAFETY: Unregistering power setting notifications.
            let _ = unsafe { UnregisterPowerSettingNotification(handle) };
        }
        if self.owns_tray_icon && !self.tray_icon.is_invalid() {
            // SAFETY: Destroying the HICON created via LoadImageW.
            let _ = unsafe { DestroyIcon(self.tray_icon) };
        }
    }
}

pub fn read_language() -> Lang {
    let saved = Settings::open(windows_registry::CURRENT_USER)
        .ok()
        .and_then(|s| s.language());
    let (region, ui_lang) = desktop::locale();
    text::detect(saved.as_deref(), &region, ui_lang)
}

fn load_tray_icon(hinstance: HINSTANCE) -> (HICON, bool) {
    // SAFETY: Loading the small tray icon from our executable's icon resource #1, falling back to default app icon.
    unsafe {
        let cx = GetSystemMetrics(SM_CXSMICON).max(16);
        let cy = GetSystemMetrics(SM_CYSMICON).max(16);
        if let Ok(handle) = LoadImageW(
            Some(hinstance),
            PCWSTR(ICON_RESOURCE_ID as *const u16),
            IMAGE_ICON,
            cx,
            cy,
            LR_DEFAULTCOLOR,
        ) && !handle.is_invalid()
        {
            return (HICON(handle.0), true);
        }
        let fallback = LoadIconW(None, IDI_APPLICATION).unwrap_or_default();
        (fallback, false)
    }
}

fn launch_settings() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = Command::new(exe).spawn();
    }
}

fn to_wide_z(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn show_tray_menu(hwnd: HWND, lang: Lang, user_paused: bool) -> usize {
    let labels = text::tray(lang);
    let open_w = to_wide_z(labels.open);
    let pause_w = to_wide_z(if user_paused {
        labels.resume
    } else {
        labels.pause
    });
    let exit_w = to_wide_z(labels.exit);

    // SAFETY: Building a transient popup menu, displaying it with TPM_RETURNCMD, and destroying it.
    unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            return 0;
        };
        let _ = AppendMenuW(menu, MF_STRING, IDM_OPEN, PCWSTR(open_w.as_ptr()));
        let _ = AppendMenuW(menu, MF_STRING, IDM_TOGGLE_PAUSE, PCWSTR(pause_w.as_ptr()));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, IDM_EXIT, PCWSTR(exit_w.as_ptr()));

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenuEx(
            menu,
            (TPM_RIGHTBUTTON | TPM_NONOTIFY | TPM_RETURNCMD).0,
            pt.x,
            pt.y,
            hwnd,
            None,
        );
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        if cmd.0 > 0 { cmd.0 as usize } else { 0 }
    }
}

/// Whether a power message says that this session's display is off. None for any other message.
fn display_off_from(wp: WPARAM, lp: LPARAM) -> Option<bool> {
    if wp.0 as u32 != PBT_POWERSETTINGCHANGE || lp.0 == 0 {
        return None;
    }
    // SAFETY: On PBT_POWERSETTINGCHANGE, Windows passes a valid POWERBROADCAST_SETTING pointer.
    unsafe {
        let s = &*(lp.0 as *const POWERBROADCAST_SETTING);
        (s.PowerSetting == GUID_SESSION_DISPLAY_STATUS && s.DataLength >= size_of::<u32>() as u32)
            .then(|| std::ptr::read_unaligned(s.Data.as_ptr().cast::<u32>()) == 0)
    }
}

/// Windows sends these messages, so they also arrive in the middle of our own calls that wait for
/// Explorer, while App is borrowed. Losing one could freeze the wallpaper for good, so they only
/// set a timer or are posted to come back when App is free.
fn take_sent_message(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    let post = |msg, value| {
        // SAFETY: Posting a plain number to our own window.
        let _ = unsafe { PostMessageW(Some(hwnd), msg, WPARAM(value), LPARAM(0)) };
    };
    let timer = |id, ms| {
        // SAFETY: (Re)starting a one-shot timer on our own window.
        unsafe { SetTimer(Some(hwnd), id, ms, None) };
    };
    match msg {
        WM_POWERBROADCAST => {
            if let Some(off) = display_off_from(wp, lp) {
                post(WM_DISPLAY_OFF, usize::from(off));
            }
            return Some(LRESULT(1));
        }
        WM_WTSSESSION_CHANGE => post(WM_SESSION, wp.0),
        // Rapid display changes end up in one.
        WM_DISPLAYCHANGE => timer(TIMER_DISPLAY, DISPLAY_SETTLE_MS),
        WM_SETTINGCHANGE if wp.0 as u32 == SPI_SETDESKWALLPAPER.0 => {
            timer(TIMER_WALLPAPER_CHECK, WALLPAPER_CHECK_MS);
        }
        WM_SETTINGCHANGE => {}
        _ if msg != 0 && msg == TASKBAR_CREATED.load(Ordering::Relaxed) => {
            post(WM_SHELL_RESTARTED, 0);
        }
        _ => return None,
    }
    Some(LRESULT(0))
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(answer) = take_sent_message(hwnd, msg, wp, lp) {
        return answer;
    }
    // SAFETY: Reading the pointer to the RefCell<App> owned by `run()` while the window lives.
    let raw = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) };
    if raw == 0 {
        // SAFETY: Forwarding messages sent before GWLP_USERDATA is attached or after detach.
        return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
    }
    // SAFETY: Pointer remains valid until after DestroyWindow in `run()`.
    let cell = unsafe { &*(raw as *const RefCell<App>) };

    // Handle the modal tray menu outside any RefCell borrow so timers/IPC stay live while it is open.
    if msg == WM_TRAY {
        match lp.0 as u32 {
            WM_LBUTTONUP => {
                launch_settings();
                return LRESULT(0);
            }
            WM_RBUTTONUP | WM_CONTEXTMENU => {
                let snapshot = cell
                    .try_borrow()
                    .ok()
                    .map(|app| (app.lang, app.user_paused));
                if let Some((lang, paused)) = snapshot {
                    let cmd = show_tray_menu(hwnd, lang, paused);
                    match cmd {
                        IDM_OPEN => launch_settings(),
                        IDM_TOGGLE_PAUSE => {
                            if let Ok(mut app) = cell.try_borrow_mut() {
                                let next = !app.user_paused;
                                app.set_paused(next);
                            }
                        }
                        IDM_EXIT => {
                            if let Ok(mut app) = cell.try_borrow_mut() {
                                app.begin_exit();
                            }
                        }
                        _ => {}
                    }
                }
                return LRESULT(0);
            }
            _ => return LRESULT(0),
        }
    }

    if msg == WM_QUERYENDSESSION {
        return LRESULT(1);
    }

    let Ok(mut app) = cell.try_borrow_mut() else {
        // SAFETY: Re-entrant call while already inside App; defer to default proc safely.
        return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
    };

    match msg {
        WM_SHELL_RESTARTED => {
            app.add_tray_icon();
            app.start_reattach(true);
            LRESULT(0)
        }
        WM_DISPLAY_OFF => {
            app.set_display_off(wp.0 != 0);
            LRESULT(0)
        }
        WM_SESSION => {
            app.on_wts_session(wp.0 as u32);
            LRESULT(0)
        }
        WM_PLAYER => {
            app.on_player_message(wp.0, lp.0);
            LRESULT(0)
        }
        WM_WALLPAPER_DESTROYED => {
            app.on_wallpaper_destroyed(wp.0);
            LRESULT(0)
        }
        WM_RELOAD => {
            app.reload();
            LRESULT(0)
        }
        WM_SET_PAUSED => {
            app.set_paused(wp.0 != 0);
            LRESULT(0)
        }
        WM_STATUS => LRESULT(app.query_status(wp.0)),
        WM_TIMER => {
            match wp.0 {
                TIMER_EVAL => {
                    // SAFETY: Stopping one-shot eval debounce timer and clearing flag before eval.
                    let _ = unsafe { KillTimer(Some(hwnd), TIMER_EVAL) };
                    EVAL_SCHEDULED.store(false, Ordering::Release);
                    app.eval();
                }
                TIMER_NEXT_CHECK => {
                    // SAFETY: Stopping one-shot state-machine timer before running eval.
                    let _ = unsafe { KillTimer(Some(hwnd), TIMER_NEXT_CHECK) };
                    app.eval();
                }
                TIMER_REATTACH => {
                    app.try_reattach();
                }
                TIMER_TRAY => app.add_tray_icon(),
                TIMER_DISPLAY => {
                    // SAFETY: Stopping display-change settle timer before reattaching monitors.
                    let _ = unsafe { KillTimer(Some(hwnd), TIMER_DISPLAY) };
                    app.start_reattach(true);
                }
                TIMER_WALLPAPER_CHECK => {
                    // SAFETY: Stopping wallpaper-change verification timer before checking icon_layer.
                    let _ = unsafe { KillTimer(Some(hwnd), TIMER_WALLPAPER_CHECK) };
                    app.verify_icon_layer();
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            app.begin_exit();
            LRESULT(0)
        }
        WM_ENDSESSION => {
            if wp.0 != 0 {
                app.begin_exit();
            }
            LRESULT(0)
        }
        _ => {
            drop(app);
            // SAFETY: Forwarding unhandled messages to the default window procedure.
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
        }
    }
}

struct BgWindow(HWND);
impl Drop for BgWindow {
    fn drop(&mut self) {
        BG_HWND.store(0, Ordering::Release);
        EVAL_SCHEDULED.store(false, Ordering::Release);
        // SAFETY: Clearing GWLP_USERDATA before destroying our background window.
        unsafe {
            SetWindowLongPtrW(self.0, GWLP_USERDATA, 0);
            let _ = DestroyWindow(self.0);
        }
    }
}

pub fn run() -> Result<()> {
    // SAFETY: Initializing STA COM for tray/shell integration on the background UI thread.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
    let _com = ComGuard;

    enable_dark_menus();

    // SAFETY: Registering the message Explorer sends when it has a new taskbar.
    let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    TASKBAR_CREATED.store(taskbar_created, Ordering::Relaxed);

    // SAFETY: Retrieving module handle and registering our hidden top-level background window class.
    let hinstance: HINSTANCE = unsafe { GetModuleHandleW(None)? }.into();
    let wc = WNDCLASSW {
        lpfnWndProc: Some(wnd_proc),
        hInstance: hinstance,
        lpszClassName: w!("NaptopBackground"),
        ..Default::default()
    };
    // SAFETY: Static class name and valid module handle.
    if unsafe { RegisterClassW(&wc) } == 0 {
        let err = windows_core::Error::from_thread();
        if err.code() != ERROR_CLASS_ALREADY_EXISTS.to_hresult() {
            return Err(err);
        }
    }

    // Hidden top-level window (not HWND_MESSAGE) so we receive TaskbarCreated, WM_DISPLAYCHANGE,
    // WM_POWERBROADCAST, WM_WTSSESSION_CHANGE, and WM_ENDSESSION.
    // SAFETY: Creating our hidden top-level background window.
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("NaptopBackground"),
            w!("Naptop"),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(hinstance),
            None,
        )?
    };
    let bg_window = BgWindow(hwnd);
    BG_HWND.store(hwnd.0 as usize, Ordering::Release);

    let app = RefCell::new(App::new(hwnd, hinstance));
    let app_ptr = (&app as *const RefCell<App>) as isize;
    // SAFETY: Storing pointer to `app`, which outlives `bg_window` (dropped after `bg_window`).
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, app_ptr);
    }
    // Register display power notifications outside any RefCell borrow so an immediate
    // WM_POWERBROADCAST can update `display_off` without re-entrancy conflict.
    // SAFETY: Registering display power on/off notifications for our live top-level window.
    let power_notify = unsafe {
        RegisterPowerSettingNotification(
            HANDLE(hwnd.0),
            &GUID_SESSION_DISPLAY_STATUS,
            DEVICE_NOTIFY_WINDOW_HANDLE,
        )
        .ok()
    };
    {
        let mut guard = app.borrow_mut();
        guard.power_notify = power_notify;
        guard.start();
    }

    let mut msg = MSG::default();
    // SAFETY: Standard Win32 message loop; exits when PostQuitMessage(0) is called.
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    // Destroy window before `app` drops so wnd_proc can never observe a dangling pointer.
    drop(bg_window);
    drop(app);
    Ok(())
}

fn encode_monitor_status(
    count: usize,
    unsupported: bool,
    user_paused: bool,
    monitor: usize,
    status_at: impl FnOnce(usize) -> Status,
) -> isize {
    if monitor >= count {
        return 0;
    }
    let status = if unsupported {
        Status::Unsupported
    } else {
        status_at(monitor)
    };
    status.encode(user_paused)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_hresults_are_recognized() {
        for hr in [
            ERROR_FILE_NOT_FOUND.to_hresult(),
            ERROR_PATH_NOT_FOUND.to_hresult(),
            ERROR_INVALID_DRIVE.to_hresult(),
            ERROR_NOT_READY.to_hresult(),
            ERROR_BAD_NETPATH.to_hresult(),
            ERROR_DEV_NOT_EXIST.to_hresult(),
            ERROR_BAD_NET_NAME.to_hresult(),
            STG_E_FILENOTFOUND,
            STG_E_PATHNOTFOUND,
        ] {
            assert!(is_missing_hresult(hr.0), "expected missing for {hr:?}");
        }
        assert!(!is_missing_hresult(E_FAIL.0));
        assert!(!is_missing_hresult(E_ACCESSDENIED.0));
        assert!(!is_missing_hresult(0x887A_0005_u32 as i32)); // DXGI_ERROR_DEVICE_REMOVED
    }

    #[test]
    fn untrusted_monitor_index_returns_zero() {
        let statuses = [Status::Playing, Status::Resting];
        assert_eq!(
            Status::decode(encode_monitor_status(2, false, false, 0, |i| statuses[i])),
            Some((Status::Playing, false))
        );
        assert_eq!(
            Status::decode(encode_monitor_status(2, false, true, 1, |i| statuses[i])),
            Some((Status::Resting, true))
        );
        assert_eq!(
            Status::decode(encode_monitor_status(2, true, false, 0, |i| statuses[i])),
            Some((Status::Unsupported, false))
        );
        assert_eq!(
            encode_monitor_status(2, false, false, 2, |i| statuses[i]),
            0
        );
        assert_eq!(
            encode_monitor_status(2, true, false, usize::MAX, |i| statuses[i]),
            0
        );
        assert_eq!(encode_monitor_status(0, true, false, 0, |_| Status::Off), 0);
    }
}
