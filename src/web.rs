//! Web wallpapers in WebView2, drawn into a visual of the wallpaper window.
//! Everything runs on the thread that owns the windows, and nothing here waits.
#![allow(unsafe_code)]

use crate::cards::Card;
use crate::limits::{self, Use};
use crate::look::Adjust;
use crate::scene::files::{Files, clean, from_folders};
use crate::song::{Playback, Song};
use crate::sound::Levels;
use crate::source::{Control, Item, Source};
use serde_json::{Map, Value, json};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ffi::c_void;
use std::fmt::Write as _;
use std::fs::File;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::{Duration, Instant};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_BOUNDS_MODE_USE_RAW_PIXELS, COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
    COREWEBVIEW2_COLOR, COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_DENY_CORS,
    COREWEBVIEW2_MOUSE_EVENT_KIND_LEFT_BUTTON_DOWN, COREWEBVIEW2_MOUSE_EVENT_KIND_LEFT_BUTTON_UP,
    COREWEBVIEW2_MOUSE_EVENT_KIND_MOVE, COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS_LEFT_BUTTON,
    COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS_NONE, COREWEBVIEW2_PERMISSION_STATE_DENY,
    COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
    CreateCoreWebView2EnvironmentWithOptions, GetAvailableCoreWebView2BrowserVersionString,
    ICoreWebView2, ICoreWebView2_3, ICoreWebView2_4, ICoreWebView2_8,
    ICoreWebView2CompositionController, ICoreWebView2Controller, ICoreWebView2Controller2,
    ICoreWebView2Controller3, ICoreWebView2Environment, ICoreWebView2Environment3,
    ICoreWebView2Environment5, ICoreWebView2EnvironmentOptions, ICoreWebView2Settings3,
    ICoreWebView2Settings4, ICoreWebView2Settings5, ICoreWebView2Settings6, ICoreWebView2Settings8,
};
use webview2_com::{
    AddScriptToExecuteOnDocumentCreatedCompletedHandler, BrowserProcessExitedEventHandler,
    CapturePreviewCompletedHandler, CoreWebView2EnvironmentOptions,
    CreateCoreWebView2CompositionControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler, DownloadStartingEventHandler,
    NavigationCompletedEventHandler, NavigationStartingEventHandler,
    NewWindowRequestedEventHandler, PermissionRequestedEventHandler, ProcessFailedEventHandler,
    TrySuspendCompletedHandler, WebMessageReceivedEventHandler, WebResourceRequestedEventHandler,
    take_pwstr,
};
use windows::Win32::Foundation::{HWND, LUID};
use windows::Win32::Graphics::DirectComposition::{
    DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR, IDCompositionVisual,
};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};
use windows_062::Win32::Foundation::{
    E_FAIL, ERROR_INVALID_STATE, ERROR_TIMEOUT, HGLOBAL, POINT, RECT,
};
use windows_062::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
use windows_062::Win32::System::Com::{IStream, STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET};
use windows_062::core::{HRESULT, HSTRING, Interface as _, PCWSTR, PWSTR, w};
use windows_core::{IUnknown, Interface as _};

const MAX_RANGE_CHUNK: u64 = 4 * 1024 * 1024;
const MAX_FULL_FILE: u64 = 64 * 1024 * 1024;
const MAX_FOLDER_FILES: usize = 1000;
const MAX_TROUBLES: usize = 5;
const EXIT_WAIT_MS: u32 = 2_000;
const POST_EXIT_DELAY_MS: u32 = 10;
const RETRY_INTERVAL_MS: u32 = 100;
const RETRY_LIMIT: Duration = Duration::from_secs(3);
const SHOWN_FALLBACK_MS: u32 = 5_000;
const LOAD_TIMEOUT_MS: u32 = 15_000;
const PICTURE_TIMEOUT_MS: u32 = 1_500;
/// A page draws at least every so many-th picture, whatever its limit says.
const MOST_TURNS: u32 = 30;
const WALLPAPER_ORIGIN: &str = "https://wallpaper.naptop/";
const FILES_ORIGIN: &str = "https://files.naptop/";
const HOST_JS: &str = include_str!("web/host.js");

pub struct Order {
    pub source: Source,
    pub adjust: Adjust,
    /// Pictures per second.
    pub fps: u32,
    /// Of the display, in pixels.
    pub size: (u32, u32),
    /// Part of `size` the page is drawn at: 100, 75 or 50.
    pub percent: u32,
    /// A video plays behind the page, so its background must let it through.
    pub over_video: bool,
    /// The graphics card that draws it, or None for the one that the browser takes.
    pub card: Option<Card>,
    /// The most megabytes that it may take, or 0 for any number.
    pub memory: u32,
    /// The most of the graphics card's time in per cent, or 0 for all of it.
    pub share: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    Shown,
    Failed(i32),
    Wants {
        sound: bool,
        song: bool,
    },
    /// An error in the code of the page, for people who edit it.
    Trouble(String),
    /// It draws again after `Page::play`.
    Awake,
}

/// The browsers of all web wallpapers, by their arguments. The rate, the graphics card and whether
/// there is a network are fixed when a browser starts.
pub struct Web {
    data: PathBuf,
    browsers: RefCell<Browsers>,
}

type Browsers = HashMap<String, Rc<RefCell<Browser>>>;

/// One page. Dropping it closes it.
pub struct Page {
    inner: Rc<RefCell<PageInner>>,
}

/// Whether WebView2 is on this PC.
pub fn available() -> bool {
    let mut version = PWSTR::null();
    // SAFETY: Querying the installed WebView2 runtime version string into a local PWSTR.
    let ok = unsafe { GetAvailableCoreWebView2BrowserVersionString(PCWSTR::null(), &mut version) };
    if ok.is_err() || version.is_null() {
        return false;
    }
    !take_pwstr(version).is_empty()
}

impl Web {
    /// `data` is the folder for the browser's own files.
    pub fn new(data: PathBuf) -> Web {
        Web {
            data,
            browsers: RefCell::default(),
        }
    }

    /// `visual` is an IDCompositionVisual of the caller. `tell` may be called at any time, also from
    /// inside other calls, so it must only post.
    pub fn open(
        &self,
        order: Order,
        window: HWND,
        visual: &IUnknown,
        tell: Box<dyn Fn(News)>,
    ) -> Page {
        let (online, fps) = (order.adjust.net, order.fps.max(1));
        let args = browser_args(fps, online, order.card.as_ref().map(|c| c.luid));
        let browser = Rc::clone(
            self.browsers
                .borrow_mut()
                .entry(args.clone())
                .or_insert_with(|| {
                    let folder = self.data.join(if online { "online" } else { "offline" });
                    let folder = folder.join(match &order.card {
                        Some(card) => format!("{fps}-{}", card.id),
                        None => fps.to_string(),
                    });
                    Rc::new(RefCell::new(Browser::new(folder, args)))
                }),
        );
        let lively_meta = read_lively_meta(&order.source.dir);
        let props = build_props(&order.source, &order.adjust, &lively_meta);
        let inner = Rc::new(RefCell::new(PageInner {
            browser: Rc::clone(&browser),
            order,
            window,
            visual: visual.clone(),
            tell: Rc::from(tell),
            lively_meta,
            props,
            controller: None,
            comp: None,
            webview: None,
            opening: false,
            shown: false,
            paused: false,
            dead: false,
            dropped: false,
            wants: (false, false),
            troubles: 0,
            last_mouse: None,
            last_song: None,
            canceled_navs: HashSet::new(),
            page_gen: 0,
            load_timer: None,
            shown_timer: None,
        }));
        browser.borrow_mut().pages.push(Rc::downgrade(&inner));
        reconcile_browser(&browser);
        Page { inner }
    }
}

impl Page {
    /// The person changed something in the author's own items, or how much of the graphics card the
    /// page may take.
    pub fn set(&self, adjust: &Adjust, share: u32) {
        let (msg, browser) = {
            let mut p = self.inner.borrow_mut();
            if p.dropped || p.dead {
                return;
            }
            p.order.share = share;
            p.order.adjust = adjust.clone();
            let next = build_props(&p.order.source, &p.order.adjust, &p.lively_meta);
            let diff = diff_props(&p.props, &next);
            p.props = next;
            let msg = diff.and_then(|json| p.webview.clone().map(|w| (w, json)));
            (msg, Rc::clone(&p.browser))
        };
        if let Some((webview, json)) = msg {
            post_json(&webview, &json);
        }
        keep_in_limits(&browser);
    }

    pub fn play(&self) {
        let (controller, webview, browser) = {
            let mut p = self.inner.borrow_mut();
            if p.dropped || p.dead || !p.paused {
                return;
            }
            p.paused = false;
            (
                p.controller.clone(),
                p.webview.clone(),
                Rc::clone(&p.browser),
            )
        };
        if let Some(wv) = &webview
            && let Ok(v3) = wv.cast::<ICoreWebView2_3>()
        {
            // SAFETY: Resuming a previously suspended WebView2 on its owning STA thread.
            let _ = unsafe { v3.Resume() };
        }
        if let Some(c) = &controller {
            // SAFETY: Making the WebView2 controller visible again on its owning STA thread.
            let _ = unsafe { c.SetIsVisible(true) };
        }
        if let Some(wv) = &webview {
            post_json(wv, r#"{"t":"pause","v":false}"#);
        }
        keep_in_limits(&browser);
    }

    pub fn pause(&self) {
        let targets = {
            let mut p = self.inner.borrow_mut();
            if p.dropped || p.dead || p.paused {
                return;
            }
            p.paused = true;
            (p.controller.clone(), p.webview.clone(), p.page_gen)
        };
        if let (Some(controller), Some(webview), page_gen) = targets {
            suspend_page(&self.inner, page_gen, &controller, &webview);
        }
    }

    pub fn sound(&self, levels: &Levels) {
        let webview = {
            let p = self.inner.borrow();
            if p.dropped || p.dead || p.paused || !p.wants.0 {
                return;
            }
            p.webview.clone()
        };
        if let Some(wv) = webview {
            post_json(&wv, &sound_json(levels));
        }
    }

    pub fn song(&self, song: &Song) {
        let target = {
            let mut p = self.inner.borrow_mut();
            if p.dropped || p.dead {
                return;
            }
            p.last_song = Some(song.clone());
            if !p.wants.1 || p.paused {
                return;
            }
            p.webview.clone()
        };
        if let Some(wv) = target {
            post_json(&wv, &song_json(song));
        }
    }

    /// In pixels of the display.
    pub fn mouse(&self, x: i32, y: i32, down: bool) {
        let send = {
            let mut p = self.inner.borrow_mut();
            if p.dropped || p.dead || p.paused {
                return;
            }
            let prev = p.last_mouse;
            if prev == Some((x, y, down)) {
                return;
            }
            let Some(comp) = p.comp.clone() else {
                return;
            };
            p.last_mouse = Some((x, y, down));
            let scale = percent_scale(p.order.percent);
            let pt = POINT {
                x: (f64::from(x) * scale).round() as i32,
                y: (f64::from(y) * scale).round() as i32,
            };
            (comp, prev, pt, (x, y, down))
        };
        let (comp, prev, pt, (x, y, down)) = send;
        let moved = prev.is_none_or(|(px, py, _)| px != x || py != y);
        let prev_down = prev.is_some_and(|(_, _, d)| d);
        let move_keys = if prev_down {
            COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS_LEFT_BUTTON
        } else {
            COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS_NONE
        };
        // SAFETY: Sending mouse events to a live WebView2 composition controller on its STA thread.
        unsafe {
            if moved {
                let _ = comp.SendMouseInput(COREWEBVIEW2_MOUSE_EVENT_KIND_MOVE, move_keys, 0, pt);
            }
            if down && !prev_down {
                let _ = comp.SendMouseInput(
                    COREWEBVIEW2_MOUSE_EVENT_KIND_LEFT_BUTTON_DOWN,
                    COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS_LEFT_BUTTON,
                    0,
                    pt,
                );
            } else if !down && prev_down {
                let _ = comp.SendMouseInput(
                    COREWEBVIEW2_MOUSE_EVENT_KIND_LEFT_BUTTON_UP,
                    COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS_NONE,
                    0,
                    pt,
                );
            }
        }
    }

    /// What is on the screen, as a PNG file. None when the page is paused or does not answer.
    pub fn picture(&self, done: Box<dyn FnOnce(Option<Vec<u8>>)>) {
        let webview = {
            let p = self.inner.borrow();
            if p.dropped || p.dead || p.paused {
                None
            } else {
                p.webview.clone()
            }
        };
        let Some(wv) = webview else {
            done(None);
            return;
        };
        // SAFETY: Creating an empty COM memory stream freed automatically on release.
        let Ok(stream) = (unsafe { CreateStreamOnHGlobal(HGLOBAL::default(), true) }) else {
            done(None);
            return;
        };
        let done = Rc::new(RefCell::new(Some(done)));
        let done_late = Rc::clone(&done);
        let late = Timer::once(PICTURE_TIMEOUT_MS, move || {
            if let Some(cb) = done_late.borrow_mut().take() {
                cb(None);
            }
        });
        let done_cb = Rc::clone(&done);
        let stream_for_cb = stream.clone();
        let handler = CapturePreviewCompletedHandler::create(Box::new(move |res| {
            let bytes = if res.is_ok() {
                bytes_from_stream(&stream_for_cb)
            } else {
                None
            };
            drop(late);
            // Taken out first: the callback may close this page.
            let cb = done_cb.borrow_mut().take();
            if let Some(cb) = cb {
                cb(bytes);
            }
            Ok(())
        }));
        // SAFETY: Requesting an asynchronous PNG preview capture into our owned memory stream.
        if unsafe {
            wv.CapturePreview(
                COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
                &stream,
                &handler,
            )
        }
        .is_err()
            && let Some(cb) = done.borrow_mut().take()
        {
            cb(None);
        }
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        let (browser, handles) = {
            let mut p = self.inner.borrow_mut();
            p.dropped = true;
            p.page_gen = p.page_gen.wrapping_add(1);
            p.load_timer = None;
            p.shown_timer = None;
            p.canceled_navs.clear();
            let handles = take_handles(&mut p);
            (Rc::clone(&p.browser), handles)
        };
        close_handles(handles);
        reconcile_browser(&browser);
    }
}

struct PageHandles {
    paused: bool,
    webview: Option<ICoreWebView2>,
    comp: Option<ICoreWebView2CompositionController>,
    controller: Option<ICoreWebView2Controller>,
}

fn take_handles(p: &mut PageInner) -> PageHandles {
    PageHandles {
        paused: p.paused,
        webview: p.webview.take(),
        comp: p.comp.take(),
        controller: p.controller.take(),
    }
}

fn close_handles(handles: PageHandles) {
    if handles.paused
        && let Some(wv) = &handles.webview
        && let Ok(v3) = wv.cast::<ICoreWebView2_3>()
    {
        // SAFETY: Unfreezing a suspended/suspending WebView2 so its process exits promptly.
        let _ = unsafe { v3.Resume() };
    }
    if let Some(c) = handles.controller {
        // SAFETY: Closing our owned WebView2 controller on the STA thread with no borrows held.
        let _ = unsafe { c.Close() };
    }
    drop(handles.webview);
    drop(handles.comp);
}

enum BrowserState {
    Idle,
    /// Its last page was closed. It has to end before another one can start in the same folder,
    /// which happens at once when `again`.
    Ending {
        env: ICoreWebView2Environment,
        exit_token: Option<i64>,
        again: bool,
        _fallback_timer: Option<Timer>,
    },
    Starting {
        deadline: Instant,
        retry_timer: Option<Timer>,
    },
    Ready {
        env: ICoreWebView2Environment,
        exit_token: Option<i64>,
    },
}

struct Browser {
    folder: PathBuf,
    args: String,
    /// The process that is watched while its pages have a limit, and what it takes.
    taken: Option<(u32, Arc<Use>)>,
    look_timer: Option<Timer>,
    /// How many of its pages do not sleep.
    awake: usize,
    /// The first look that counts. Its pages drew in another way during the ones before.
    fresh: u32,
    /// Its pages take so many turns of drawing for one picture, to stay within their share.
    turns: u32,
    epoch: u64,
    state: BrowserState,
    pages: Vec<Weak<RefCell<PageInner>>>,
}

impl Drop for Browser {
    fn drop(&mut self) {
        let pair = match &self.state {
            BrowserState::Ending {
                env,
                exit_token: Some(tok),
                ..
            }
            | BrowserState::Ready {
                env,
                exit_token: Some(tok),
            } => Some((env, *tok)),
            _ => None,
        };
        if let Some((env, tok)) = pair
            && let Ok(env5) = env.cast::<ICoreWebView2Environment5>()
        {
            // SAFETY: Removing our BrowserProcessExited subscription before dropping `env`.
            let _ = unsafe { env5.remove_BrowserProcessExited(tok) };
        }
    }
}

impl Browser {
    fn new(folder: PathBuf, args: String) -> Browser {
        Browser {
            folder,
            args,
            taken: None,
            look_timer: None,
            awake: 0,
            fresh: 0,
            turns: 1,
            epoch: 0,
            state: BrowserState::Idle,
            pages: Vec::new(),
        }
    }

    /// Its pages take another amount from now on, so the look that has begun does not count.
    fn look_again(&mut self) {
        self.fresh = self.taken.as_ref().map_or(0, |(_, t)| t.looks()) + 2;
    }
}

struct PageInner {
    browser: Rc<RefCell<Browser>>,
    order: Order,
    window: HWND,
    visual: IUnknown,
    tell: Rc<dyn Fn(News)>,
    lively_meta: BTreeMap<String, LivelyProp>,
    props: PropsState,
    controller: Option<ICoreWebView2Controller>,
    comp: Option<ICoreWebView2CompositionController>,
    webview: Option<ICoreWebView2>,
    opening: bool,
    shown: bool,
    paused: bool,
    dead: bool,
    dropped: bool,
    wants: (bool, bool),
    troubles: usize,
    last_mouse: Option<(i32, i32, bool)>,
    last_song: Option<Song>,
    canceled_navs: HashSet<u64>,
    page_gen: u64,
    load_timer: Option<Timer>,
    shown_timer: Option<Timer>,
}

// --- Thread-local one-shot Win32 timer (no WndProc involvement) ---

struct Timer {
    id: usize,
    token: u64,
}

type TimerEntry = (u64, Box<dyn FnOnce()>);

thread_local! {
    static NEXT_TIMER: Cell<u64> = const { Cell::new(1) };
    static TIMERS: RefCell<HashMap<usize, TimerEntry>> = RefCell::new(HashMap::new());
}

unsafe extern "system" fn timer_proc(_hwnd: HWND, _msg: u32, id: usize, _time: u32) {
    // SAFETY: Stopping the one-shot thread timer before executing its callback.
    let _ = unsafe { KillTimer(None, id) };
    let cb = TIMERS.with(|t| t.borrow_mut().remove(&id).map(|(_, cb)| cb));
    if let Some(cb) = cb {
        cb();
    }
}

impl Timer {
    fn once(ms: u32, f: impl FnOnce() + 'static) -> Option<Timer> {
        // SAFETY: Registering a thread-local timer whose callback runs inside DispatchMessageW.
        let id = unsafe { SetTimer(None, 0, ms.max(1), Some(timer_proc)) };
        if id == 0 {
            return None;
        }
        let token = NEXT_TIMER.with(|n| {
            let v = n.get();
            n.set(v.wrapping_add(1).max(1));
            v
        });
        TIMERS.with(|t| {
            t.borrow_mut().insert(id, (token, Box::new(f)));
        });
        Some(Timer { id, token })
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        let mine = TIMERS.with(|t| {
            let mut map = t.borrow_mut();
            if map.get(&self.id).is_some_and(|(tok, _)| *tok == self.token) {
                map.remove(&self.id);
                true
            } else {
                false
            }
        });
        if mine {
            // SAFETY: Cancelling a live thread-local timer created by `Timer::once`.
            let _ = unsafe { KillTimer(None, self.id) };
        }
    }
}

// --- Browser lifecycle & restarts ---

fn living_pages(browser: &mut Browser) -> Vec<Rc<RefCell<PageInner>>> {
    let mut alive = Vec::new();
    browser.pages.retain(|w| {
        if let Some(rc) = w.upgrade() {
            let keep = {
                let p = rc.borrow();
                !p.dropped && !p.dead
            };
            if keep {
                alive.push(rc);
                return true;
            }
        }
        false
    });
    alive
}

/// Starts, uses or ends the browser as its pages need it.
fn reconcile_browser(browser: &Rc<RefCell<Browser>>) {
    let (mut unused, mut start, mut open) = (None, None, None);
    {
        let mut b = browser.borrow_mut();
        let pages = living_pages(&mut b);
        if pages.is_empty() {
            match std::mem::replace(&mut b.state, BrowserState::Idle) {
                BrowserState::Ready {
                    env,
                    exit_token: Some(token),
                } => {
                    let (epoch, late) = (b.epoch, Rc::downgrade(browser));
                    b.state = BrowserState::Ending {
                        env,
                        exit_token: Some(token),
                        again: false,
                        _fallback_timer: Timer::once(EXIT_WAIT_MS, move || {
                            if let Some(browser) = late.upgrade() {
                                on_browser_exited(&browser, epoch, false);
                            }
                        }),
                    };
                }
                BrowserState::Ready { env, .. } => unused = Some(env),
                BrowserState::Starting { .. } => b.epoch = b.epoch.wrapping_add(1),
                BrowserState::Idle => {}
                mut ending => {
                    if let BrowserState::Ending { again, .. } = &mut ending {
                        *again = false;
                    }
                    b.state = ending;
                }
            }
        } else {
            match &mut b.state {
                BrowserState::Idle => start = Some(starting(&mut b, None)),
                BrowserState::Ending { again, .. } => *again = true,
                BrowserState::Starting { .. } => {}
                BrowserState::Ready { env, .. } => open = Some((env.clone(), waiting(pages))),
            }
        }
    }
    drop(unused);
    if let Some(epoch) = start {
        try_create_env(browser, epoch);
    }
    if let Some((env, pages)) = open {
        for page in pages {
            open_page_with_env(&page, &env);
        }
    }
}

/// The browser starts now. The number tells this start from earlier ones.
fn starting(b: &mut Browser, retry_timer: Option<Timer>) -> u64 {
    b.epoch = b.epoch.wrapping_add(1);
    b.state = BrowserState::Starting {
        deadline: Instant::now() + RETRY_LIMIT,
        retry_timer,
    };
    b.epoch
}

fn waiting(mut pages: Vec<Rc<RefCell<PageInner>>>) -> Vec<Rc<RefCell<PageInner>>> {
    pages.retain(|p| {
        let p = p.borrow();
        !p.opening && p.controller.is_none()
    });
    pages
}

fn detach_exit_handler(env: &ICoreWebView2Environment, exit_token: Option<i64>) {
    if let Some(tok) = exit_token
        && let Ok(env5) = env.cast::<ICoreWebView2Environment5>()
    {
        // SAFETY: Removing our BrowserProcessExited subscription before dropping `env`.
        let _ = unsafe { env5.remove_BrowserProcessExited(tok) };
    }
}

fn on_browser_exited(browser: &Rc<RefCell<Browser>>, env_epoch: u64, from_event: bool) {
    let (env, exit_token) = {
        let mut b = browser.borrow_mut();
        if b.epoch != env_epoch {
            return;
        }
        match std::mem::replace(&mut b.state, BrowserState::Idle) {
            BrowserState::Ending {
                env,
                exit_token,
                again,
                ..
            } => {
                let next = b.epoch.wrapping_add(1);
                if again {
                    let browser = Rc::clone(browser);
                    let delay = if from_event { POST_EXIT_DELAY_MS } else { 1 };
                    let timer = Timer::once(delay, move || try_create_env(&browser, next));
                    starting(&mut b, timer);
                } else {
                    b.epoch = next;
                }
                (env, exit_token)
            }
            BrowserState::Ready { env, exit_token } => {
                b.epoch = b.epoch.wrapping_add(1);
                (env, exit_token)
            }
            other => {
                b.state = other;
                return;
            }
        }
    };
    detach_exit_handler(&env, exit_token);
}

fn try_create_env(browser: &Rc<RefCell<Browser>>, epoch: u64) {
    let (folder, args) = {
        let b = browser.borrow();
        if b.epoch != epoch {
            return;
        }
        (b.folder.clone(), b.args.clone())
    };

    let options = CoreWebView2EnvironmentOptions::default();
    // SAFETY: Configuring fresh `CoreWebView2EnvironmentOptions` before handing it to WebView2.
    unsafe {
        options.set_additional_browser_arguments(args);
        options.set_are_browser_extensions_enabled(false);
        options.set_is_custom_crash_reporting_enabled(true);
    }
    let options: ICoreWebView2EnvironmentOptions = options.into();
    let data = HSTRING::from(folder.as_os_str());
    let browser_cb = Rc::clone(browser);

    let handler =
        CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |res, env| {
            on_env_created(&browser_cb, epoch, res, env);
            Ok(())
        }));

    // SAFETY: Starting asynchronous WebView2 environment creation with valid strings and COM objects.
    let call_res = unsafe {
        CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &data, &options, &handler)
    };
    if let Err(err) = call_res {
        on_env_created(browser, epoch, Err(err), None);
    }
}

fn on_env_created(
    browser: &Rc<RefCell<Browser>>,
    epoch: u64,
    res: windows_062::core::Result<()>,
    env: Option<ICoreWebView2Environment>,
) {
    if let (Ok(()), Some(env)) = (res.as_ref(), env) {
        let mut exit_token = None;
        if let Ok(env5) = env.cast::<ICoreWebView2Environment5>() {
            let browser_cb = Rc::downgrade(browser);
            let mut tok = 0i64;
            // SAFETY: Subscribing to BrowserProcessExited while the new environment is live.
            let added = unsafe {
                env5.add_BrowserProcessExited(
                    &BrowserProcessExitedEventHandler::create(Box::new(move |_, _| {
                        if let Some(browser) = browser_cb.upgrade() {
                            on_browser_exited(&browser, epoch, true);
                        }
                        Ok(())
                    })),
                    &mut tok,
                )
            };
            if added.is_ok() {
                exit_token = Some(tok);
            }
        }
        let pending = {
            let mut b = browser.borrow_mut();
            if b.epoch != epoch {
                drop(b);
                detach_exit_handler(&env, exit_token);
                return;
            }
            let pages = living_pages(&mut b);
            if pages.is_empty() {
                b.state = BrowserState::Idle;
                drop(b);
                detach_exit_handler(&env, exit_token);
                return;
            }
            b.state = BrowserState::Ready {
                env: env.clone(),
                exit_token,
            };
            waiting(pages)
        };
        for page in pending {
            open_page_with_env(&page, &env);
        }
        return;
    }

    let hr = res.err().map_or(E_FAIL, |e| e.code());
    let invalid_state = hr == HRESULT::from_win32(ERROR_INVALID_STATE.0);
    if invalid_state {
        let should_retry = {
            let mut b = browser.borrow_mut();
            if b.epoch != epoch {
                return;
            }
            if let BrowserState::Starting {
                deadline,
                retry_timer,
            } = &mut b.state
                && Instant::now() < *deadline
            {
                *retry_timer = None;
                let browser_retry = Rc::clone(browser);
                *retry_timer = Timer::once(RETRY_INTERVAL_MS, move || {
                    try_create_env(&browser_retry, epoch);
                });
                retry_timer.is_some()
            } else {
                false
            }
        };
        if should_retry {
            return;
        }
    }

    // Permanent failure or retry timeout: fail all active pages waiting on this browser.
    let to_notify: Vec<Rc<dyn Fn(News)>> = {
        let mut b = browser.borrow_mut();
        if b.epoch != epoch {
            return;
        }
        b.state = BrowserState::Idle;
        let pages = living_pages(&mut b);
        let mut tells = Vec::new();
        for page in pages {
            let mut p = page.borrow_mut();
            if p.controller.is_none() {
                p.dead = true;
                p.opening = false;
                tells.push(Rc::clone(&p.tell));
            }
        }
        tells
    };
    for tell in to_notify {
        tell(News::Failed(hr.0));
    }
}

// --- Page creation & event wiring ---

fn open_page_with_env(page: &Rc<RefCell<PageInner>>, env: &ICoreWebView2Environment) {
    let (hwnd, page_gen) = {
        let mut p = page.borrow_mut();
        if p.dropped || p.dead || p.opening || p.controller.is_some() {
            return;
        }
        p.opening = true;
        p.page_gen = p.page_gen.wrapping_add(1);
        (windows_062::Win32::Foundation::HWND(p.window.0), p.page_gen)
    };

    let Ok(env3) = env.cast::<ICoreWebView2Environment3>() else {
        fail_page(page, page_gen, E_FAIL.0);
        return;
    };

    let page_cb = Rc::clone(page);
    let handler = CreateCoreWebView2CompositionControllerCompletedHandler::create(Box::new(
        move |res, cc| {
            on_controller_created(&page_cb, page_gen, res, cc);
            Ok(())
        },
    ));

    // SAFETY: Creating a WebView2 composition controller asynchronously on the owning STA thread.
    if let Err(err) = unsafe { env3.CreateCoreWebView2CompositionController(hwnd, &handler) } {
        fail_page(page, page_gen, err.code().0);
    }
}

fn on_controller_created(
    page: &Rc<RefCell<PageInner>>,
    page_gen: u64,
    res: windows_062::core::Result<()>,
    cc: Option<ICoreWebView2CompositionController>,
) {
    let (cc, controller) = match (res, cc) {
        (Ok(()), Some(cc)) => match cc.cast::<ICoreWebView2Controller>() {
            Ok(c) => (cc, c),
            Err(e) => {
                fail_page(page, page_gen, e.code().0);
                return;
            }
        },
        (Err(e), _) => {
            fail_page(page, page_gen, e.code().0);
            return;
        }
        (Ok(()), None) => {
            fail_page(page, page_gen, E_FAIL.0);
            return;
        }
    };

    let setup = {
        let p = page.borrow();
        if p.dropped || p.dead || p.page_gen != page_gen {
            None
        } else {
            Some((
                p.visual.clone(),
                p.order.size,
                p.order.percent,
                p.order.over_video,
                p.order.source.dir.clone(),
                p.order.source.file.clone(),
                p.order.fps.max(1),
                p.order.adjust.net,
                p.props.clone(),
                p.paused,
            ))
        }
    };

    let Some((visual, size, percent, over_video, dir, file, fps, online, props, paused)) = setup
    else {
        // SAFETY: The page was dropped or restarted while controller creation was in flight.
        let _ = unsafe { controller.Close() };
        return;
    };

    if let Err(hr) =
        configure_controller(&cc, &controller, &visual, size, percent, over_video, paused)
    {
        // SAFETY: Closing a controller that failed configuration.
        let _ = unsafe { controller.Close() };
        fail_page(page, page_gen, hr.0);
        return;
    }

    // SAFETY: Retrieving the CoreWebView2 associated with our live controller.
    let webview = match unsafe { controller.CoreWebView2() } {
        Ok(w) => w,
        Err(e) => {
            // SAFETY: Closing controller after CoreWebView2 lookup failed.
            let _ = unsafe { controller.Close() };
            fail_page(page, page_gen, e.code().0);
            return;
        }
    };

    if let Err(hr) = configure_webview(page, page_gen, &webview, &dir) {
        // SAFETY: Closing controller after WebView2 configuration failed.
        let _ = unsafe { controller.Close() };
        fail_page(page, page_gen, hr.0);
        return;
    }

    {
        let mut p = page.borrow_mut();
        if p.dropped || p.dead || p.page_gen != page_gen {
            drop(p);
            // SAFETY: Page was dropped during configuration.
            let _ = unsafe { controller.Close() };
            return;
        }
        p.controller = Some(controller);
        p.comp = Some(cc);
        p.webview = Some(webview.clone());
        p.opening = false;
    }
    let browser = Rc::clone(&page.borrow().browser);
    keep_in_limits(&browser);
    let every = browser.borrow().turns;

    let script = HSTRING::from(init_script(fps, every, over_video, online, &props));
    let url = wallpaper_url(&file);
    let page_cb = Rc::downgrade(page);

    let handler =
        AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(move |res, _| {
            let Some(page_cb) = page_cb.upgrade() else {
                return Ok(());
            };
            if let Err(e) = res {
                fail_page(&page_cb, page_gen, e.code().0);
                return Ok(());
            }
            let targets = {
                let mut p = page_cb.borrow_mut();
                if p.dropped || p.dead || p.page_gen != page_gen {
                    None
                } else {
                    let page_timeout = Rc::clone(&page_cb);
                    p.load_timer = Timer::once(LOAD_TIMEOUT_MS, move || {
                        fail_page(
                            &page_timeout,
                            page_gen,
                            HRESULT::from_win32(ERROR_TIMEOUT.0).0,
                        );
                    });
                    Some((p.controller.clone(), p.webview.clone(), p.paused))
                }
            };
            let Some((controller, Some(wv), paused_now)) = targets else {
                return Ok(());
            };
            // SAFETY: Navigating our live WebView2 to the percent-encoded wallpaper URL.
            if let Err(e) = unsafe { wv.Navigate(&HSTRING::from(url.as_str())) } {
                fail_page(&page_cb, page_gen, e.code().0);
                return Ok(());
            }
            if paused_now && let Some(ctrl) = controller {
                suspend_page(&page_cb, page_gen, &ctrl, &wv);
            }
            Ok(())
        }));

    // SAFETY: Registering host.js to run before document scripts in every frame.
    if let Err(err) = unsafe { webview.AddScriptToExecuteOnDocumentCreated(&script, &handler) } {
        fail_page(page, page_gen, err.code().0);
    }
}

fn configure_controller(
    cc: &ICoreWebView2CompositionController,
    controller: &ICoreWebView2Controller,
    visual: &IUnknown,
    size: (u32, u32),
    percent: u32,
    over_video: bool,
    paused: bool,
) -> Result<(), HRESULT> {
    let target = to_unknown_062(visual).ok_or(E_FAIL)?;
    // SAFETY: Setting the caller's IDCompositionVisual as the WebView2 root visual target.
    unsafe { cc.SetRootVisualTarget(&target) }.map_err(|e| e.code())?;

    let scale = percent_scale(percent);
    if let Ok(dcomp_visual) = visual.cast::<IDCompositionVisual>() {
        let inv = (1.0 / scale) as f32;
        let matrix = windows_numerics::Matrix3x2 {
            m11: inv,
            m22: inv,
            ..Default::default()
        };
        // SAFETY: Configuring scale transform and linear interpolation on the caller's visual.
        unsafe {
            let _ = dcomp_visual.SetTransform2(&matrix);
            let _ = dcomp_visual
                .SetBitmapInterpolationMode(DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR);
        }
    }

    if let Ok(c2) = controller.cast::<ICoreWebView2Controller2>() {
        let color = COREWEBVIEW2_COLOR {
            A: if over_video { 0 } else { 255 },
            R: 0,
            G: 0,
            B: 0,
        };
        // SAFETY: Setting the default background color on our owned controller.
        unsafe { c2.SetDefaultBackgroundColor(color) }.map_err(|e| e.code())?;
    }

    if let Ok(c3) = controller.cast::<ICoreWebView2Controller3>() {
        // SAFETY: Locking bounds to raw pixels and explicit rasterization scale independent of monitor DPI.
        unsafe {
            c3.SetShouldDetectMonitorScaleChanges(false)
                .map_err(|e| e.code())?;
            c3.SetBoundsMode(COREWEBVIEW2_BOUNDS_MODE_USE_RAW_PIXELS)
                .map_err(|e| e.code())?;
            c3.SetRasterizationScale(scale).map_err(|e| e.code())?;
        }
    }

    let bw = (f64::from(size.0) * scale).round().max(1.0) as i32;
    let bh = (f64::from(size.1) * scale).round().max(1.0) as i32;
    // SAFETY: Setting raw-pixel bounds and initial visibility on our owned controller.
    unsafe {
        controller
            .SetBounds(RECT {
                left: 0,
                top: 0,
                right: bw,
                bottom: bh,
            })
            .map_err(|e| e.code())?;
        controller.SetIsVisible(!paused).map_err(|e| e.code())?;
    }
    Ok(())
}

fn configure_webview(
    page: &Rc<RefCell<PageInner>>,
    page_gen: u64,
    webview: &ICoreWebView2,
    dir: &Path,
) -> Result<(), HRESULT> {
    // SAFETY: Disabling interactive browser features on our owned WebView2 settings object.
    unsafe {
        let s = webview.Settings().map_err(|e| e.code())?;
        let _ = s.SetAreDefaultContextMenusEnabled(false);
        let _ = s.SetAreDevToolsEnabled(false);
        let _ = s.SetAreDefaultScriptDialogsEnabled(false);
        let _ = s.SetAreHostObjectsAllowed(false);
        let _ = s.SetIsStatusBarEnabled(false);
        let _ = s.SetIsZoomControlEnabled(false);
        let _ = s.SetIsBuiltInErrorPageEnabled(false);
        if let Ok(s3) = s.cast::<ICoreWebView2Settings3>() {
            let _ = s3.SetAreBrowserAcceleratorKeysEnabled(false);
        }
        if let Ok(s4) = s.cast::<ICoreWebView2Settings4>() {
            let _ = s4.SetIsPasswordAutosaveEnabled(false);
            let _ = s4.SetIsGeneralAutofillEnabled(false);
        }
        if let Ok(s5) = s.cast::<ICoreWebView2Settings5>() {
            let _ = s5.SetIsPinchZoomEnabled(false);
        }
        if let Ok(s6) = s.cast::<ICoreWebView2Settings6>() {
            let _ = s6.SetIsSwipeNavigationEnabled(false);
        }
        if let Ok(s8) = s.cast::<ICoreWebView2Settings8>() {
            let _ = s8.SetIsReputationCheckingRequired(false);
        }
    }

    if let Ok(v8) = webview.cast::<ICoreWebView2_8>() {
        // SAFETY: Muting WebView2 permanently; Naptop emits no sound.
        let _ = unsafe { v8.SetIsMuted(true) };
    }

    let v3: ICoreWebView2_3 = webview.cast().map_err(|e| e.code())?;
    // SAFETY: Mapping `https://wallpaper.naptop/` to the wallpaper folder with DENY_CORS.
    unsafe {
        v3.SetVirtualHostNameToFolderMapping(
            w!("wallpaper.naptop"),
            &HSTRING::from(dir.as_os_str()),
            COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_DENY_CORS,
        )
    }
    .map_err(|e| e.code())?;

    // SAFETY: Filtering `https://files.naptop/*` to serve only explicitly chosen files/folders.
    unsafe {
        webview.AddWebResourceRequestedFilter(
            w!("https://files.naptop/*"),
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
        )
    }
    .map_err(|e| e.code())?;

    let mut tok = 0i64;

    // Refuse new windows.
    // SAFETY: Registering event handler on our owned WebView2.
    unsafe {
        webview
            .add_NewWindowRequested(
                &NewWindowRequestedEventHandler::create(Box::new(|_, args| {
                    if let Some(a) = args {
                        let _ = a.SetHandled(true);
                    }
                    Ok(())
                })),
                &mut tok,
            )
            .map_err(|e| e.code())?;
    }

    // Refuse downloads.
    if let Ok(v4) = webview.cast::<ICoreWebView2_4>() {
        // SAFETY: Registering download-blocking handler on our owned WebView2.
        let _ = unsafe {
            v4.add_DownloadStarting(
                &DownloadStartingEventHandler::create(Box::new(|_, args| {
                    if let Some(a) = args {
                        let _ = a.SetCancel(true);
                        let _ = a.SetHandled(true);
                    }
                    Ok(())
                })),
                &mut tok,
            )
        };
    }

    // Refuse permissions.
    // SAFETY: Registering permission-denying handler on our owned WebView2.
    unsafe {
        webview
            .add_PermissionRequested(
                &PermissionRequestedEventHandler::create(Box::new(|_, args| {
                    if let Some(a) = args {
                        let _ = a.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY);
                    }
                    Ok(())
                })),
                &mut tok,
            )
            .map_err(|e| e.code())?;
    }

    // Restrict main-frame navigation to https://wallpaper.naptop/.
    let page_start = Rc::downgrade(page);
    // SAFETY: Registering navigation filter on our owned WebView2.
    unsafe {
        webview
            .add_NavigationStarting(
                &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                    if let Some(a) = args {
                        let mut p = PWSTR::null();
                        let allowed = a.Uri(&mut p).is_ok() && allowed_navigation(&take_pwstr(p));
                        if !allowed {
                            let _ = a.SetCancel(true);
                            let mut nav_id = 0u64;
                            if a.NavigationId(&mut nav_id).is_ok()
                                && let Some(page) = page_start.upgrade()
                            {
                                let mut st = page.borrow_mut();
                                if st.page_gen == page_gen {
                                    st.canceled_navs.insert(nav_id);
                                }
                            }
                        }
                    }
                    Ok(())
                })),
                &mut tok,
            )
            .map_err(|e| e.code())?;
    }

    // Navigation completed -> fail on initial error, or start 5 s Shown fallback timer.
    let page_nav = Rc::downgrade(page);
    // SAFETY: Registering navigation completion handler on our owned WebView2.
    unsafe {
        webview
            .add_NavigationCompleted(
                &NavigationCompletedEventHandler::create(Box::new(move |_, args| {
                    let Some(page) = page_nav.upgrade() else {
                        return Ok(());
                    };
                    let mut ok = windows_062::core::BOOL(0);
                    let mut status = Default::default();
                    let mut nav_id = 0u64;
                    if let Some(a) = args {
                        let _ = a.IsSuccess(&mut ok);
                        let _ = a.WebErrorStatus(&mut status);
                        let _ = a.NavigationId(&mut nav_id);
                    }
                    let skip = {
                        let mut p = page.borrow_mut();
                        if p.dropped || p.dead || p.page_gen != page_gen {
                            true
                        } else if p.canceled_navs.remove(&nav_id) {
                            // Ignore completion of a disallowed navigation that we canceled.
                            true
                        } else {
                            p.shown
                        }
                    };
                    if skip {
                        return Ok(());
                    }
                    if !ok.as_bool() {
                        let code = (0x8004_0000u32 as i32) | (status.0 & 0xFFFF);
                        fail_page(&page, page_gen, code);
                    } else {
                        let page_fb = Rc::clone(&page);
                        let timer = Timer::once(SHOWN_FALLBACK_MS, move || {
                            mark_shown(&page_fb, page_gen);
                        });
                        let mut p = page.borrow_mut();
                        if !p.dropped && !p.dead && p.page_gen == page_gen && !p.shown {
                            p.shown_timer = timer;
                        }
                    }
                    Ok(())
                })),
                &mut tok,
            )
            .map_err(|e| e.code())?;
    }

    // ProcessFailed -> page is dead; if browser process exited, also drop the environment.
    let page_pf = Rc::downgrade(page);
    // SAFETY: Registering process-failure handler on our owned WebView2.
    unsafe {
        webview
            .add_ProcessFailed(
                &ProcessFailedEventHandler::create(Box::new(move |_, args| {
                    let Some(page) = page_pf.upgrade() else {
                        return Ok(());
                    };
                    let mut kind = Default::default();
                    if let Some(a) = args {
                        let _ = a.ProcessFailedKind(&mut kind);
                    }
                    if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED {
                        let browser = Rc::clone(&page.borrow().browser);
                        let old_env = {
                            let mut b = browser.borrow_mut();
                            b.epoch = b.epoch.wrapping_add(1);
                            match std::mem::replace(&mut b.state, BrowserState::Idle) {
                                BrowserState::Ready { env, exit_token }
                                | BrowserState::Ending {
                                    env, exit_token, ..
                                } => Some((env, exit_token)),
                                _ => None,
                            }
                        };
                        if let Some((env, tok)) = old_env {
                            detach_exit_handler(&env, tok);
                            drop(env);
                        }
                    }
                    let code = (0x8004_1000u32 as i32) | (kind.0 & 0xFFFF);
                    fail_page(&page, page_gen, code);
                    Ok(())
                })),
                &mut tok,
            )
            .map_err(|e| e.code())?;
    }

    // WebMessageReceived -> Shown, Wants, Trouble from host.js.
    let page_msg = Rc::downgrade(page);
    // SAFETY: Registering web-message handler on our owned WebView2.
    unsafe {
        webview
            .add_WebMessageReceived(
                &WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
                    let Some(page) = page_msg.upgrade() else {
                        return Ok(());
                    };
                    let Some(a) = args else {
                        return Ok(());
                    };
                    let mut p = PWSTR::null();
                    if a.WebMessageAsJson(&mut p).is_err() {
                        return Ok(());
                    }
                    let text = take_pwstr(p);
                    on_web_message(&page, page_gen, &text);
                    Ok(())
                })),
                &mut tok,
            )
            .map_err(|e| e.code())?;
    }

    // WebResourceRequested -> serve https://files.naptop/* with Range support.
    // Never capture `env` here: holding a strong ICoreWebView2Environment inside a WebView2
    // event handler creates a COM cycle that keeps the old environment alive across restarts.
    let page_res = Rc::downgrade(page);
    // SAFETY: Registering custom resource handler for `https://files.naptop/*`.
    unsafe {
        webview
            .add_WebResourceRequested(
                &WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
                    let Some(page) = page_res.upgrade() else {
                        return Ok(());
                    };
                    let Some(a) = args else {
                        return Ok(());
                    };
                    handle_file_request(&page, &a);
                    Ok(())
                })),
                &mut tok,
            )
            .map_err(|e| e.code())?;
    }

    Ok(())
}

fn on_web_message(page: &Rc<RefCell<PageInner>>, page_gen: u64, text: &str) {
    let Ok(val) = serde_json::from_str::<Value>(text) else {
        return;
    };
    let Some(kind) = val.get("t").and_then(Value::as_str) else {
        return;
    };
    match kind {
        "shown" => mark_shown(page, page_gen),
        "awake" => {
            let tell = {
                let p = page.borrow();
                if p.dropped || p.dead || p.page_gen != page_gen || p.paused {
                    return;
                }
                Rc::clone(&p.tell)
            };
            tell(News::Awake);
        }
        "wants" => {
            let sound = val.get("sound").and_then(Value::as_bool).unwrap_or(false);
            let song = val.get("song").and_then(Value::as_bool).unwrap_or(false);
            let action = {
                let mut p = page.borrow_mut();
                if p.dropped || p.dead || p.page_gen != page_gen {
                    return;
                }
                if p.wants == (sound, song) {
                    return;
                }
                let newly_song = song && !p.wants.1;
                p.wants = (sound, song);
                let replay = if newly_song && !p.paused {
                    p.last_song
                        .clone()
                        .and_then(|s| p.webview.clone().map(|w| (w, s)))
                } else {
                    None
                };
                (Rc::clone(&p.tell), replay)
            };
            action.0(News::Wants { sound, song });
            if let Some((wv, song)) = action.1 {
                post_json(&wv, &song_json(&song));
            }
        }
        "trouble" => {
            let Some(msg) = val.get("m").and_then(Value::as_str) else {
                return;
            };
            let tell = {
                let mut p = page.borrow_mut();
                if p.dropped || p.dead || p.page_gen != page_gen || p.troubles >= MAX_TROUBLES {
                    return;
                }
                p.troubles += 1;
                Rc::clone(&p.tell)
            };
            let clean_msg: String = msg.chars().take(500).collect();
            tell(News::Trouble(clean_msg));
        }
        _ => {}
    }
}

fn mark_shown(page: &Rc<RefCell<PageInner>>, page_gen: u64) {
    let tell = {
        let mut p = page.borrow_mut();
        if p.dropped || p.dead || p.page_gen != page_gen || p.shown {
            return;
        }
        p.shown = true;
        p.load_timer = None;
        p.shown_timer = None;
        Rc::clone(&p.tell)
    };
    tell(News::Shown);
}

fn fail_page(page: &Rc<RefCell<PageInner>>, page_gen: u64, code: i32) {
    let cleanup = {
        let mut p = page.borrow_mut();
        if p.dropped || p.dead || p.page_gen != page_gen {
            return;
        }
        p.dead = true;
        p.opening = false;
        p.load_timer = None;
        p.shown_timer = None;
        p.canceled_navs.clear();
        let handles = take_handles(&mut p);
        (Rc::clone(&p.browser), handles, Rc::clone(&p.tell))
    };
    close_handles(cleanup.1);
    reconcile_browser(&cleanup.0);
    cleanup.2(News::Failed(code));
}

/// Looks at what the pages of a browser take as long as they have a limit and one of them is awake,
/// and acts on it.
/// shortcut: slows down only what a page draws by itself, not its CSS and videos. Give it a browser
/// with a lower rate when that is too much for somebody.
fn keep_in_limits(browser: &Rc<RefCell<Browser>>) {
    let pages = living_pages(&mut browser.borrow_mut());
    let open = pages.iter().filter_map(|p| {
        let p = p.borrow();
        let limits = (p.order.memory, p.order.share);
        Some((p.webview.clone()?, limits, !p.paused))
    });
    let open: Vec<_> = open.collect();
    // The settings are the same for all of them, but a page from before new ones can still be there
    // until the next one shows something.
    let (memory, share) = open.last().map_or((0, 0), |p| p.1);
    let mut id = 0;
    if let Some((webview, ..)) = open.first() {
        // SAFETY: A living page on its own thread, and the result is a local.
        let _ = unsafe { webview.BrowserProcessId(&mut id) };
    }
    let awake = open.iter().filter(|p| p.2).count();

    let mut b = browser.borrow_mut();
    if (memory, share) == (0, 0) || awake == 0 {
        (b.taken, b.look_timer) = (None, None);
    } else {
        if b.taken.as_ref().is_none_or(|(watched, _)| *watched != id) {
            b.taken = Some((id, limits::watch(id)));
            b.look_again();
        }
        if b.awake != awake {
            b.awake = awake;
            b.look_again();
        }
        let again = Rc::downgrade(browser);
        b.look_timer = Timer::once(limits::LOOK.as_millis() as u32 / 2, move || {
            if let Some(browser) = again.upgrade() {
                keep_in_limits(&browser);
            }
        });
    }
    let taken = b.taken.as_ref().map(|(_, t)| Arc::clone(t));
    let new = match &taken {
        _ if share == 0 && !open.is_empty() => 1,
        Some(t) if t.looks() >= b.fresh => turns(b.turns, t.card() / awake as f64, share),
        _ => b.turns,
    };
    let other = new != b.turns;
    if other {
        b.turns = new;
        b.look_again();
    }
    drop(b);

    if other {
        for (webview, ..) in &open {
            post_json(webview, &json!({ "t": "every", "v": new }).to_string());
        }
    }
    let used = taken.map_or(0, |t| t.memory()) / open.len().max(1) as u64;
    if memory > 0 && used > u64::from(memory) << 20 {
        for page in &pages {
            let page_gen = page.borrow().page_gen;
            fail_page(page, page_gen, limits::TOO_MUCH.0);
        }
    }
}

/// How many turns of drawing a page has to take for one picture, so that it uses no more than `share`
/// per cent of the graphics card. `used` is what it took with `now` turns.
fn turns(now: u32, used: f64, share: u32) -> u32 {
    let fits = |room: f64| (used * f64::from(now) / (f64::from(share) * room)).ceil() as u32;
    match fits(1.) {
        more if more > now => more.min(MOST_TURNS),
        // Only back when there is some room, or it would go back and forth.
        _ => fits(0.9).clamp(1, now),
    }
}

fn suspend_page(
    page: &Rc<RefCell<PageInner>>,
    page_gen: u64,
    controller: &ICoreWebView2Controller,
    webview: &ICoreWebView2,
) {
    post_json(webview, r#"{"t":"pause","v":true}"#);
    // SAFETY: Hiding the WebView2 controller before suspending it.
    let _ = unsafe { controller.SetIsVisible(false) };
    if let Ok(v3) = webview.cast::<ICoreWebView2_3>() {
        // Never capture strong WebView2 COM pointers inside async callbacks, so a browser
        // restart can release all COM references immediately.
        let page_cb = Rc::downgrade(page);
        let handler = TrySuspendCompletedHandler::create(Box::new(move |res, suspended| {
            if res.is_ok()
                && suspended
                && let Some(page) = page_cb.upgrade()
            {
                let resume = {
                    let p = page.borrow();
                    if !p.dropped && !p.dead && p.page_gen == page_gen && !p.paused {
                        Some((p.controller.clone(), p.webview.clone()))
                    } else {
                        None
                    }
                };
                if let Some((ctrl, wv)) = resume {
                    // `play()` arrived while `TrySuspend` was in flight; undo the suspension.
                    // SAFETY: Resuming and showing the page on the owning STA thread.
                    unsafe {
                        if let Some(wv) = wv
                            && let Ok(v3) = wv.cast::<ICoreWebView2_3>()
                        {
                            let _ = v3.Resume();
                        }
                        if let Some(ctrl) = ctrl {
                            let _ = ctrl.SetIsVisible(true);
                        }
                    }
                }
            }
            Ok(())
        }));
        // SAFETY: Requesting WebView2 suspension on its owning STA thread.
        let _ = unsafe { v3.TrySuspend(&handler) };
    }
}

fn post_json(webview: &ICoreWebView2, json: &str) {
    // SAFETY: Posting a UTF-16 JSON string to our live WebView2 on the STA thread.
    let _ = unsafe { webview.PostWebMessageAsJson(&HSTRING::from(json)) };
}

// --- Custom https://files.naptop/* responder ---

fn handle_file_request(
    page: &Rc<RefCell<PageInner>>,
    args: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2WebResourceRequestedEventArgs,
) {
    let env = {
        let browser = Rc::clone(&page.borrow().browser);
        let b = browser.borrow();
        match &b.state {
            BrowserState::Ready { env, .. } => Some(env.clone()),
            _ => None,
        }
    };
    let Some(env) = env else {
        return;
    };

    // SAFETY: Reading request method, URI, and optional Range header from WebView2 event args.
    let (method, uri, range_hdr) = unsafe {
        let Ok(req) = args.Request() else {
            return;
        };
        let mut mp = PWSTR::null();
        let method = if req.Method(&mut mp).is_ok() {
            take_pwstr(mp)
        } else {
            String::from("GET")
        };
        let mut p = PWSTR::null();
        if req.Uri(&mut p).is_err() {
            return;
        }
        let uri = take_pwstr(p);
        let range = req.Headers().ok().and_then(|hdrs| {
            let mut rp = PWSTR::null();
            hdrs.GetHeader(w!("Range"), &mut rp)
                .ok()
                .map(|()| take_pwstr(rp))
        });
        (method, uri, range)
    };

    if method.eq_ignore_ascii_case("OPTIONS") {
        if let Some(resp) = build_empty_response(
            &env,
            204,
            "No Content",
            "Access-Control-Allow-Methods: GET, HEAD, OPTIONS\r\nAccess-Control-Allow-Headers: Range",
        ) {
            // SAFETY: Answering CORS preflight for `https://files.naptop/*`.
            let _ = unsafe { args.SetResponse(&resp) };
        }
        return;
    }

    let resolved = {
        let p = page.borrow();
        if p.dropped || p.dead {
            None
        } else {
            resolve_file_request(&uri, &p.props.allowed)
        }
    };

    let head_only = method.eq_ignore_ascii_case("HEAD");
    let response = resolved
        .and_then(|path| build_file_response(&env, &path, range_hdr.as_deref(), head_only))
        .or_else(|| build_empty_response(&env, 404, "Not Found", ""));

    if let Some(resp) = response {
        // SAFETY: Attaching our constructed response to the intercepted WebResourceRequested event.
        let _ = unsafe { args.SetResponse(&resp) };
    }
}

fn build_empty_response(
    env: &ICoreWebView2Environment,
    status: i32,
    reason: &str,
    extra_headers: &str,
) -> Option<webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2WebResourceResponse> {
    let stream = stream_from_bytes(&[])?;
    let mut headers =
        String::from("Content-Length: 0\r\nAccess-Control-Allow-Origin: https://wallpaper.naptop");
    if !extra_headers.is_empty() {
        headers.push_str("\r\n");
        headers.push_str(extra_headers);
    }
    // SAFETY: Creating a WebResourceResponse with a valid empty stream and UTF-16 strings.
    unsafe {
        env.CreateWebResourceResponse(
            &stream,
            status,
            &HSTRING::from(reason),
            &HSTRING::from(headers),
        )
    }
    .ok()
}

fn build_file_response(
    env: &ICoreWebView2Environment,
    path: &Path,
    range_hdr: Option<&str>,
    head_only: bool,
) -> Option<webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2WebResourceResponse> {
    let mut file = File::open(path).ok()?;
    let total = file.metadata().ok()?.len();
    let mime = mime_for(path);

    if let Some(hdr) = range_hdr {
        let Ok((start, end)) = parse_range(hdr, total) else {
            return build_empty_response(
                env,
                416,
                "Range Not Satisfiable",
                &format!("Content-Range: bytes */{total}"),
            );
        };
        let want = (end - start + 1) as usize;
        let (buf, read) = if head_only {
            (Vec::new(), want)
        } else {
            file.seek(SeekFrom::Start(start)).ok()?;
            let mut buf = vec![0u8; want];
            let mut read = 0usize;
            while read < want {
                match file.read(&mut buf[read..]) {
                    Ok(0) => break,
                    Ok(n) => read += n,
                    Err(_) => return None,
                }
            }
            buf.truncate(read);
            (buf, read)
        };
        let actual_end = start + (read as u64).saturating_sub(1);
        let stream = stream_from_bytes(&buf)?;
        let headers = format!(
            "Content-Type: {mime}\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {start}-{actual_end}/{total}\r\nContent-Length: {read}\r\nAccess-Control-Allow-Origin: https://wallpaper.naptop\r\nAccess-Control-Allow-Headers: Range\r\nAccess-Control-Expose-Headers: Content-Range, Content-Length, Accept-Ranges"
        );
        // SAFETY: Creating a 206 Partial Content response backed by our memory stream.
        return unsafe {
            env.CreateWebResourceResponse(
                &stream,
                206,
                w!("Partial Content"),
                &HSTRING::from(headers),
            )
        }
        .ok();
    }

    if total > MAX_FULL_FILE {
        return build_empty_response(
            env,
            416,
            "Range Not Satisfiable",
            &format!("Content-Range: bytes */{total}"),
        );
    }
    let (buf, len) = if head_only {
        (Vec::new(), total)
    } else {
        let mut buf = Vec::with_capacity(total as usize);
        file.read_to_end(&mut buf).ok()?;
        let len = buf.len() as u64;
        (buf, len)
    };
    let stream = stream_from_bytes(&buf)?;
    let headers = format!(
        "Content-Type: {mime}\r\nAccept-Ranges: bytes\r\nContent-Length: {len}\r\nAccess-Control-Allow-Origin: https://wallpaper.naptop\r\nAccess-Control-Allow-Headers: Range\r\nAccess-Control-Expose-Headers: Content-Range, Content-Length, Accept-Ranges"
    );
    // SAFETY: Creating a 200 OK response backed by our memory stream.
    unsafe { env.CreateWebResourceResponse(&stream, 200, w!("OK"), &HSTRING::from(headers)) }.ok()
}

// --- COM helpers (windows 0.101 <-> windows 0.62) ---

fn to_unknown_062(u: &IUnknown) -> Option<windows_062::core::IUnknown> {
    let raw = u.as_raw();
    // SAFETY: `raw` is a live COM `IUnknown` borrowed from `u`; `from_raw_borrowed` does not take
    // ownership and `cloned()` increments the refcount via `AddRef`.
    unsafe { windows_062::core::IUnknown::from_raw_borrowed(&raw) }.cloned()
}

fn stream_from_bytes(bytes: &[u8]) -> Option<IStream> {
    // SAFETY: Creating an empty resizable COM memory stream owned by the returned `IStream`.
    let stream = unsafe { CreateStreamOnHGlobal(HGLOBAL::default(), true) }.ok()?;
    let mut off = 0usize;
    while off < bytes.len() {
        let chunk = (bytes.len() - off).min(u32::MAX as usize) as u32;
        let mut written = 0u32;
        // SAFETY: Writing a valid slice into our owned `IStream`.
        let hr = unsafe {
            stream.Write(
                bytes[off..].as_ptr().cast::<c_void>(),
                chunk,
                Some(&mut written),
            )
        };
        if hr.is_err() || written == 0 {
            return None;
        }
        off += written as usize;
    }
    // SAFETY: Rewinding our owned `IStream` to offset 0 before handing it to WebView2.
    unsafe { stream.Seek(0, STREAM_SEEK_SET, None) }.ok()?;
    Some(stream)
}

fn bytes_from_stream(stream: &IStream) -> Option<Vec<u8>> {
    let mut stat = STATSTG::default();
    // SAFETY: Querying stream size from our owned `IStream` without allocating a name.
    unsafe { stream.Stat(&mut stat, STATFLAG_NONAME) }.ok()?;
    let size = usize::try_from(stat.cbSize).ok()?;
    if size > MAX_FULL_FILE as usize {
        return None;
    }
    // SAFETY: Rewinding stream to 0 before reading its contents.
    unsafe { stream.Seek(0, STREAM_SEEK_SET, None) }.ok()?;
    let mut out = vec![0u8; size];
    let mut pos = 0usize;
    while pos < size {
        let want = (size - pos).min(u32::MAX as usize) as u32;
        let mut read = 0u32;
        // SAFETY: Reading into the remaining valid region of `out`.
        let hr = unsafe {
            stream.Read(
                out[pos..].as_mut_ptr().cast::<c_void>(),
                want,
                Some(&mut read),
            )
        };
        if hr.is_err() {
            return None;
        }
        if read == 0 {
            break;
        }
        pos += read as usize;
    }
    out.truncate(pos);
    Some(out)
}

// --- Pure helpers ---

fn percent_scale(percent: u32) -> f64 {
    f64::from(percent.clamp(25, 100)) / 100.0
}

fn percent_encode_segment(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn percent_decode(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hi = hex_val(bytes[i + 1])?;
            let lo = hex_val(bytes[i + 2])?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn wallpaper_url(file: &str) -> String {
    let norm = file.replace('\\', "/");
    let mut out = String::from(WALLPAPER_ORIGIN);
    let mut first = true;
    for part in norm.split('/').filter(|p| !p.is_empty()) {
        if !first {
            out.push('/');
        }
        first = false;
        out.push_str(&percent_encode_segment(part));
    }
    out
}

fn allowed_navigation(uri: &str) -> bool {
    uri.get(..WALLPAPER_ORIGIN.len())
        .is_some_and(|p| p.eq_ignore_ascii_case(WALLPAPER_ORIGIN))
}

fn browser_args(fps: u32, online: bool, card: Option<LUID>) -> String {
    let fps = fps.max(1);
    let mut args = format!("--disable-features=msSmartScreenProtection --fake-vsync-rate={fps}");
    if let Some(LUID { LowPart, HighPart }) = card {
        let _ = write!(args, " --use-adapter-luid={HighPart},{LowPart}");
    }
    if !online {
        args += " --host-resolver-rules=\"MAP * ~NOTFOUND\" --force-webrtc-ip-handling-policy=disable_non_proxied_udp";
    }
    args
}

fn parse_range(header: &str, total: u64) -> Result<(u64, u64), ()> {
    if total == 0 {
        return Err(());
    }
    let rest = header.trim();
    let spec = rest
        .get(..6)
        .filter(|p| p.eq_ignore_ascii_case("bytes="))
        .map(|_| &rest[6..])
        .ok_or(())?;
    let first = spec.split(',').next().ok_or(())?.trim();
    let (a, b) = first.split_once('-').ok_or(())?;
    let (a, b) = (a.trim(), b.trim());

    if a.is_empty() {
        let suffix: u64 = b.parse().map_err(|_| ())?;
        if suffix == 0 {
            return Err(());
        }
        let len = suffix.min(total).min(MAX_RANGE_CHUNK);
        Ok((total - len, total - 1))
    } else {
        let start: u64 = a.parse().map_err(|_| ())?;
        if start >= total {
            return Err(());
        }
        let requested_end = if b.is_empty() {
            total - 1
        } else {
            let e: u64 = b.parse().map_err(|_| ())?;
            if e < start {
                return Err(());
            }
            e.min(total - 1)
        };
        let end = requested_end.min(start.saturating_add(MAX_RANGE_CHUNK - 1));
        Ok((start, end))
    }
}

fn is_media_ext(ext: &str) -> bool {
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "png"
            | "jpg"
            | "jpeg"
            | "webp"
            | "gif"
            | "bmp"
            | "avif"
            | "svg"
            | "mp4"
            | "webm"
            | "mkv"
            | "mov"
            | "m4v"
            | "ogv"
    )
}

fn mime_for(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "ogv" => "video/ogg",
        "mov" => "video/quicktime",
        "mkv" => "video/x-matroska",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "json" => "application/json",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn cover_mime(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        "image/jpeg"
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else if bytes.starts_with(b"GIF8") {
        "image/gif"
    } else if bytes.starts_with(b"BM") {
        "image/bmp"
    } else {
        "image/jpeg"
    }
}

fn encode_base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = u32::from(*chunk.get(1).unwrap_or(&0));
        let b2 = u32::from(*chunk.get(2).unwrap_or(&0));
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

#[derive(Clone, Debug)]
struct LivelyProp {
    kind: String,
    folder: String,
    default: Value,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum AllowedFile {
    File {
        path: PathBuf,
        name: String,
    },
    Folder {
        dir: PathBuf,
        files: BTreeSet<String>,
    },
}

#[derive(Clone, Debug, Default)]
struct PropsState {
    we: Map<String, Value>,
    lively: Map<String, Value>,
    folders: BTreeMap<String, Vec<String>>,
    allowed: HashMap<String, AllowedFile>,
}

fn read_lively_meta(dir: &Path) -> BTreeMap<String, LivelyProp> {
    let files = Files::new(from_folders(vec![dir.to_path_buf()]));
    let Some(Value::Object(obj)) = files.json("LivelyProperties.json") else {
        return BTreeMap::new();
    };
    let mut out = BTreeMap::new();
    for (key, entry) in obj {
        let Some(map) = entry.as_object() else {
            continue;
        };
        let kind = map
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_ascii_lowercase();
        if matches!(kind.as_str(), "" | "label" | "button") {
            continue;
        }
        let folder = map
            .get("folder")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .replace('\\', "/")
            .trim_matches('/')
            .to_string();
        let default = map.get("value").cloned().unwrap_or(Value::Null);
        out.insert(
            key,
            LivelyProp {
                kind,
                folder,
                default,
            },
        );
    }
    out
}

fn list_folder_media(dir: &Path) -> Option<(PathBuf, Vec<String>)> {
    let canon_dir = dir.canonicalize().ok()?;
    if !canon_dir.is_dir() {
        return None;
    }
    let mut names = Vec::new();
    for entry in std::fs::read_dir(&canon_dir).ok()?.flatten() {
        let path = entry.path();
        let Ok(canon) = path.canonicalize() else {
            continue;
        };
        if !canon.starts_with(&canon_dir) || !canon.is_file() {
            continue;
        }
        let Some(ext) = canon.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        if !is_media_ext(ext) {
            continue;
        }
        if let Some(name) = entry.file_name().to_str() {
            names.push(name.to_string());
        }
    }
    names.sort();
    names.truncate(MAX_FOLDER_FILES);
    Some((canon_dir, names))
}

fn format_lively_value(meta: &LivelyProp, raw: &Value) -> Value {
    match meta.kind.as_str() {
        "dropdown" => {
            if let Some(n) = raw.as_i64() {
                json!(n)
            } else if let Some(n) = raw.as_f64() {
                json!(n as i64)
            } else if let Some(s) = raw.as_str() {
                json!(s.trim().parse::<i64>().unwrap_or(0))
            } else {
                json!(0)
            }
        }
        "folderdropdown" => {
            let Some(s) = raw.as_str() else {
                return json!("");
            };
            let trimmed = s.replace('\\', "/");
            let trimmed = trimmed.trim_start_matches('/');
            if trimmed.is_empty() {
                return json!("");
            }
            let combined = if !meta.folder.is_empty()
                && !trimmed.starts_with(&format!("{}/", meta.folder))
                && !trimmed.contains('/')
            {
                format!("{}/{trimmed}", meta.folder)
            } else {
                trimmed.to_string()
            };
            match clean(&combined) {
                Some(safe) => json!(safe),
                None => json!(""),
            }
        }
        _ => raw.clone(),
    }
}

/// The file or folder that an item names: anywhere on this PC when the person picked it, otherwise
/// only a part of the wallpaper.
fn picked(source: &Source, chosen: &Map<String, Value>, item: &Item) -> Option<PathBuf> {
    let mine = chosen.get(&item.key).and_then(Value::as_str);
    if let Some(path) = mine.map(Path::new).filter(|p| p.is_absolute()) {
        return path.canonicalize().ok();
    }
    let name = mine.or(item.default.as_str()).filter(|n| !n.is_empty())?;
    let part = clean(name)?;
    [&source.own, &source.dir].into_iter().find_map(|folder| {
        let folder = folder.canonicalize().ok()?;
        let full = folder.join(&part).canonicalize().ok()?;
        full.starts_with(&folder).then_some(full)
    })
}

fn build_props(
    source: &Source,
    adjust: &Adjust,
    lively_meta: &BTreeMap<String, LivelyProp>,
) -> PropsState {
    let mut state = PropsState::default();
    let mut effective = Map::new();

    for item in &source.items {
        if matches!(item.control, Control::Heading | Control::Note) {
            continue;
        }
        let raw = adjust.set.get(&item.key).unwrap_or(&item.default);
        let value = match &item.control {
            Control::File(_) => {
                let file = picked(source, &adjust.set, item);
                if let Some((canon, name)) = file.filter(|p| p.is_file()).and_then(|p| {
                    let name = p.file_name()?.to_str()?.to_string();
                    Some((p, name))
                }) {
                    let virt = format!(
                        "{}/{}",
                        percent_encode_segment(&item.key),
                        percent_encode_segment(&name)
                    );
                    state
                        .allowed
                        .insert(item.key.clone(), AllowedFile::File { path: canon, name });
                    json!(virt)
                } else {
                    json!("")
                }
            }
            Control::Folder => {
                let folder = picked(source, &adjust.set, item);
                if let Some((canon_dir, names)) = folder.and_then(|dir| list_folder_media(&dir)) {
                    let enc_key = percent_encode_segment(&item.key);
                    let virt_list: Vec<String> = names
                        .iter()
                        .map(|n| format!("{enc_key}/{}", percent_encode_segment(n)))
                        .collect();
                    let non_empty = !names.is_empty();
                    state.folders.insert(item.key.clone(), virt_list);
                    state.allowed.insert(
                        item.key.clone(),
                        AllowedFile::Folder {
                            dir: canon_dir,
                            files: names.into_iter().collect(),
                        },
                    );
                    json!(if non_empty { item.key.as_str() } else { "" })
                } else {
                    state.folders.insert(item.key.clone(), Vec::new());
                    json!("")
                }
            }
            _ => raw.clone(),
        };

        state.we.insert(item.key.clone(), json!({ "value": value }));
        effective.insert(item.key.clone(), value);
    }
    // Pages can depend on the order: Wallpaper Engine tells by name, Lively as the file has it.
    state.we.sort_keys();
    let mut lively: Vec<_> = lively_meta.iter().collect();
    lively.sort_by_key(|(key, _)| source.items.iter().position(|i| i.key == **key));

    for (key, meta) in lively {
        let raw = adjust
            .set
            .get(key)
            .or_else(|| effective.get(key))
            .unwrap_or(&meta.default);
        let val = if state.allowed.contains_key(key) {
            effective.get(key).cloned().unwrap_or_else(|| json!(""))
        } else {
            format_lively_value(meta, raw)
        };
        state.lively.insert(key.clone(), val);
    }
    for (key, val) in &effective {
        state
            .lively
            .entry(key.clone())
            .or_insert_with(|| val.clone());
    }

    state
}

fn diff_props(old: &PropsState, new: &PropsState) -> Option<String> {
    let mut we = Map::new();
    for (k, v) in &new.we {
        if old.we.get(k) != Some(v) {
            we.insert(k.clone(), v.clone());
        }
    }
    let mut lively = Map::new();
    for (k, v) in &new.lively {
        if old.lively.get(k) != Some(v) {
            lively.insert(k.clone(), v.clone());
        }
    }
    let mut folders = Map::new();
    for (k, v) in &new.folders {
        if old.folders.get(k) != Some(v) {
            folders.insert(k.clone(), json!(v));
        }
    }
    if we.is_empty() && lively.is_empty() && folders.is_empty() {
        return None;
    }
    Some(
        json!({
            "t": "set",
            "we": we,
            "lively": lively,
            "folders": folders,
        })
        .to_string(),
    )
}

fn resolve_file_request(uri: &str, allowed: &HashMap<String, AllowedFile>) -> Option<PathBuf> {
    let tail = uri
        .get(..FILES_ORIGIN.len())
        .filter(|p| p.eq_ignore_ascii_case(FILES_ORIGIN))
        .map(|_| &uri[FILES_ORIGIN.len()..])?;
    let path_part = tail.split(['?', '#']).next()?;
    let (raw_key, raw_name) = path_part.split_once('/')?;
    if raw_name.contains('/') {
        return None;
    }
    let key = percent_decode(raw_key)?;
    let name = percent_decode(raw_name)?;
    if name.is_empty()
        || matches!(name.as_str(), "." | "..")
        || name.contains(['/', '\\', ':', '\0'])
    {
        return None;
    }
    match allowed.get(&key)? {
        AllowedFile::File {
            path,
            name: expected,
        } => (name == *expected && path.is_file()).then(|| path.clone()),
        AllowedFile::Folder { dir, files } => {
            if !files.contains(&name) {
                return None;
            }
            let canon = dir.join(&name).canonicalize().ok()?;
            (canon.starts_with(dir) && canon.is_file()).then_some(canon)
        }
    }
}

fn sound_json(levels: &Levels) -> String {
    let mut out = String::with_capacity(900);
    out.push_str(r#"{"t":"sound","v":["#);
    for (i, &raw) in levels.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let v = if raw.is_finite() {
            raw.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let _ = write!(out, "{v:.3}");
    }
    out.push_str("]}");
    out
}

fn song_json(song: &Song) -> String {
    let state = match song.state {
        Playback::Stopped => 0,
        Playback::Playing => 1,
        Playback::Paused => 2,
    };
    let (cover, mime) = if song.cover.is_empty() {
        (String::new(), "")
    } else {
        (encode_base64(&song.cover), cover_mime(&song.cover))
    };
    json!({
        "t": "song",
        "v": {
            "title": song.title,
            "artist": song.artist,
            "album": song.album,
            "state": state,
            "cover": cover,
            "mime": mime,
        }
    })
    .to_string()
}

fn init_script(fps: u32, every: u32, over_video: bool, online: bool, props: &PropsState) -> String {
    let cfg = json!({
        "fps": fps.max(1),
        "every": every,
        "clear": over_video,
        "online": online,
        "we": props.we,
        "lively": props.lively,
        "folders": props.folders,
    })
    .to_string()
    .replace('\u{2028}', "\\u2028")
    .replace('\u{2029}', "\\u2029");
    HOST_JS.replace("__INIT__", &cfg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::Playback;
    use crate::source::{FileKind, Kind, Maker};
    use serde_json::json;

    fn test_dir(name: &str) -> PathBuf {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test-web-unit")
            .join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn make_source(dir: PathBuf, maker: Maker, items: Vec<Item>) -> Source {
        Source {
            path: dir.join("index.html"),
            kind: Kind::Web,
            maker,
            title: "Test".into(),
            own: dir.clone(),
            dir,
            file: "index.html".into(),
            preview: None,
            items,
        }
    }

    #[test]
    fn percent_encoding_handles_vietnamese_hashes_and_percents() {
        assert_eq!(
            wallpaper_url("index.html"),
            "https://wallpaper.naptop/index.html"
        );
        assert_eq!(
            wallpaper_url("Nền #1 100% đẹp/index.html"),
            "https://wallpaper.naptop/N%E1%BB%81n%20%231%20100%25%20%C4%91%E1%BA%B9p/index.html"
        );
        assert_eq!(
            wallpaper_url("\\sub\\a+b?c=1.html"),
            "https://wallpaper.naptop/sub/a%2Bb%3Fc%3D1.html"
        );
        assert_eq!(
            percent_decode("N%E1%BB%81n%20%231%20100%25").as_deref(),
            Some("Nền #1 100%")
        );
        assert_eq!(percent_decode("bad%2"), None);
        assert_eq!(percent_decode("bad%ZZ"), None);
    }

    #[test]
    fn navigation_stays_within_wallpaper_host() {
        assert!(allowed_navigation("https://wallpaper.naptop/index.html"));
        assert!(allowed_navigation(
            "HTTPS://WALLPAPER.NAPTOP/sub/page.html?x=1#top"
        ));
        for bad in [
            "https://wallpaper.naptop.evil.com/index.html",
            "http://wallpaper.naptop/index.html",
            "https://example.com/",
            "file:///C:/Windows/win.ini",
            "javascript:alert(1)",
            "data:text/html,<h1>hi</h1>",
            "about:blank",
        ] {
            assert!(!allowed_navigation(bad), "{bad}");
        }
    }

    #[test]
    fn browser_arguments_reflect_fps_and_network_mode() {
        let off = browser_args(30, false, None);
        assert!(off.contains("--disable-features=msSmartScreenProtection"));
        assert!(off.contains("--fake-vsync-rate=30"));
        assert!(off.contains("--host-resolver-rules=\"MAP * ~NOTFOUND\""));
        assert!(off.contains("webrtc-ip-handling-policy=disable_non_proxied_udp"));
        assert!(!off.contains("luid"));

        let card = LUID {
            LowPart: 65_501,
            HighPart: 0,
        };
        let on = browser_args(60, true, Some(card));
        assert!(on.contains("--use-adapter-luid=0,65501"));
        assert!(on.contains("--disable-features=msSmartScreenProtection"));
        assert!(on.contains("--fake-vsync-rate=60"));
        assert!(!on.contains("--host-resolver-rules"));
        assert!(!on.contains("webrtc-ip-handling-policy"));
    }

    #[test]
    fn a_page_draws_less_often_when_it_takes_too_much() {
        assert_eq!(turns(1, 25., 30), 1);
        assert_eq!(turns(1, 31., 30), 2);
        assert_eq!(turns(1, 100., 30), 4);
        // With half of the pictures it fits, and it stays there although all of them nearly would.
        assert_eq!(turns(2, 15.5, 30), 2);
        assert_eq!(turns(2, 14.5, 30), 2);
        assert_eq!(turns(2, 13., 30), 1);
        assert_eq!(turns(4, 5., 30), 1);
        assert_eq!(turns(30, 100., 10), MOST_TURNS);
        assert_eq!(turns(3, 0., 10), 1);
    }

    #[test]
    fn range_header_caps_pieces_at_4mb_and_rejects_bad_ranges() {
        assert_eq!(parse_range("bytes=0-99", 1000), Ok((0, 99)));
        assert_eq!(parse_range("bytes=100-", 1000), Ok((100, 999)));
        assert_eq!(parse_range("bytes=-250", 1000), Ok((750, 999)));
        assert_eq!(parse_range("bytes=-5000", 1000), Ok((0, 999)));

        let big = 20 * 1024 * 1024;
        assert_eq!(parse_range("bytes=0-", big), Ok((0, MAX_RANGE_CHUNK - 1)));
        assert_eq!(
            parse_range("bytes=1000-19999999", big),
            Ok((1000, 1000 + MAX_RANGE_CHUNK - 1))
        );
        assert_eq!(
            parse_range("bytes=-10000000", big),
            Ok((big - MAX_RANGE_CHUNK, big - 1))
        );

        for bad in [
            "bytes=1000-",
            "bytes=500-400",
            "bytes=-0",
            "bytes=-",
            "bytes=abc-def",
            "items=0-10",
            "",
        ] {
            assert_eq!(parse_range(bad, 1000), Err(()), "{bad}");
        }
        assert_eq!(parse_range("bytes=0-0", 0), Err(()));
    }

    #[test]
    fn chosen_files_and_folders_rewrite_and_stay_contained() {
        let dir = test_dir("files");
        let chosen_pic = dir.join("Nền #1 100%.png");
        std::fs::write(&chosen_pic, b"png").unwrap();

        let media_dir = dir.join("album");
        let sub_dir = media_dir.join("sub");
        let outside = dir.join("outside");
        std::fs::create_dir_all(&sub_dir).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(media_dir.join("a.jpg"), b"jpg").unwrap();
        std::fs::write(media_dir.join("b.mp4"), b"mp4").unwrap();
        std::fs::write(media_dir.join("notes.txt"), b"txt").unwrap();
        std::fs::write(sub_dir.join("nested.png"), b"nested").unwrap();
        std::fs::write(outside.join("secret.png"), b"secret").unwrap();

        let source = make_source(
            dir.clone(),
            Maker::Engine,
            vec![
                Item {
                    key: "bg".into(),
                    label: "Background".into(),
                    control: Control::File(FileKind::Picture),
                    default: json!(""),
                    condition: String::new(),
                },
                Item {
                    key: "slides".into(),
                    label: "Slides".into(),
                    control: Control::Folder,
                    default: json!(""),
                    condition: String::new(),
                },
            ],
        );
        let mut adjust = Adjust::default();
        adjust
            .set
            .insert("bg".into(), json!(chosen_pic.to_str().unwrap()));
        adjust
            .set
            .insert("slides".into(), json!(media_dir.to_str().unwrap()));

        let props = build_props(&source, &adjust, &BTreeMap::new());
        let bg_val = props.we["bg"]["value"].as_str().unwrap();
        assert_eq!(bg_val, "bg/N%E1%BB%81n%20%231%20100%25.png");
        assert_eq!(
            resolve_file_request(&format!("https://files.naptop/{bg_val}"), &props.allowed),
            Some(chosen_pic.canonicalize().unwrap())
        );
        assert_eq!(
            resolve_file_request("https://files.naptop/bg/other.png", &props.allowed),
            None
        );

        assert_eq!(
            props.folders["slides"],
            vec!["slides/a.jpg".to_string(), "slides/b.mp4".to_string()]
        );
        assert_eq!(
            resolve_file_request("https://files.naptop/slides/a.jpg", &props.allowed),
            Some(media_dir.join("a.jpg").canonicalize().unwrap())
        );
        for blocked in [
            "https://files.naptop/slides/notes.txt",
            "https://files.naptop/slides/sub/nested.png",
            "https://files.naptop/slides/sub%2Fnested.png",
            "https://files.naptop/slides/../outside/secret.png",
            "https://files.naptop/slides/..%2Foutside%2Fsecret.png",
            "https://files.naptop/unknown/a.jpg",
            "https://files.naptop/",
        ] {
            assert_eq!(
                resolve_file_request(blocked, &props.allowed),
                None,
                "{blocked}"
            );
        }

        // The author can only name files of the wallpaper, first of the folder of a preset.
        let own = dir.join("preset");
        std::fs::create_dir_all(&own).unwrap();
        std::fs::write(own.join("c.png"), b"png").unwrap();
        let named = |name: &str| {
            let mut source = source.clone();
            source.own = own.clone();
            source.items[0].default = json!(name);
            let props = build_props(&source, &Adjust::default(), &BTreeMap::new());
            props.we["bg"]["value"].as_str().unwrap().to_string()
        };
        assert_eq!(named("c.png"), "bg/c.png");
        assert_eq!(named("outside/secret.png"), "bg/secret.png");
        for blocked in ["../preset/c.png", chosen_pic.to_str().unwrap(), "no.png"] {
            assert_eq!(named(blocked), "", "{blocked}");
        }
    }

    #[test]
    fn lively_properties_and_diffs_produce_expected_json() {
        let dir = test_dir("lively");
        std::fs::write(
            dir.join("LivelyProperties.json"),
            "\u{feff}{\
                \"mode\": {\"type\": \"dropdown\", \"value\": 1, \"items\": [\"A\", \"B\"]},\
                \"bg\": {\"type\": \"folderDropdown\", \"value\": \"sky.jpg\", \"folder\": \"images\"},\
                \"speed\": {\"type\": \"slider\", \"value\": 5},\
                \"lbl\": {\"type\": \"label\", \"value\": \"Note\"}\
            }",
        )
        .unwrap();

        let meta = read_lively_meta(&dir);
        let source = make_source(
            dir,
            Maker::Lively,
            vec![
                Item {
                    key: "mode".into(),
                    label: "Mode".into(),
                    control: Control::List(vec![("A".into(), json!(0)), ("B".into(), json!(1))]),
                    default: json!(1),
                    condition: String::new(),
                },
                Item {
                    key: "bg".into(),
                    label: "BG".into(),
                    control: Control::List(vec![]),
                    default: json!("images/sky.jpg"),
                    condition: String::new(),
                },
                Item {
                    key: "speed".into(),
                    label: "Speed".into(),
                    control: Control::Slider {
                        min: 0.0,
                        max: 10.0,
                        step: 1.0,
                    },
                    default: json!(5),
                    condition: String::new(),
                },
            ],
        );

        let initial = build_props(&source, &Adjust::default(), &meta);
        assert!(initial.we.keys().eq(["bg", "mode", "speed"]));
        assert!(initial.lively.keys().eq(["mode", "bg", "speed"]));
        assert_eq!(initial.lively["mode"], json!(1));
        assert_eq!(initial.lively["bg"], json!("images/sky.jpg"));
        assert_eq!(initial.lively["speed"], json!(5));
        assert!(!initial.lively.contains_key("lbl"));

        let mut next_adj = Adjust::default();
        next_adj.set.insert("speed".into(), json!(8));
        next_adj.set.insert("bg".into(), json!("night.jpg"));
        let next = build_props(&source, &next_adj, &meta);
        assert_eq!(next.lively["bg"], json!("images/night.jpg"));

        let diff_str = diff_props(&initial, &next).unwrap();
        let diff: Value = serde_json::from_str(&diff_str).unwrap();
        assert_eq!(diff["t"], "set");
        assert_eq!(diff["we"]["speed"]["value"], json!(8));
        assert!(diff["we"].get("mode").is_none());
        assert_eq!(diff["lively"]["speed"], json!(8));
        assert_eq!(diff["lively"]["bg"], json!("images/night.jpg"));
        assert!(diff["lively"].get("mode").is_none());
        assert!(diff_props(&next, &next).is_none());

        let js = init_script(30, 1, true, false, &initial);
        assert!(!js.contains("__INIT__"));
        assert!(js.contains("\"fps\":30"));
        assert!(js.contains("\"clear\":true"));
        assert!(js.contains("\"online\":false"));
    }

    #[test]
    fn sound_and_song_json_format_cleanly() {
        let mut levels: Levels = [0.0; 128];
        levels[0] = 0.12345;
        levels[1] = 1.5;
        levels[2] = -0.2;
        levels[3] = f32::NAN;
        let text = sound_json(&levels);
        let parsed: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(parsed["t"], "sound");
        let arr = parsed["v"].as_array().unwrap();
        assert_eq!(arr.len(), 128);
        assert_eq!(arr[0].as_f64().unwrap(), 0.123);
        assert_eq!(arr[1].as_f64().unwrap(), 1.0);
        assert_eq!(arr[2].as_f64().unwrap(), 0.0);
        assert_eq!(arr[3].as_f64().unwrap(), 0.0);

        let song = Song {
            title: "Track".into(),
            artist: "Artist".into(),
            album: "Album".into(),
            state: Playback::Playing,
            cover: vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A],
        };
        let stext = song_json(&song);
        let sp: Value = serde_json::from_str(&stext).unwrap();
        assert_eq!(sp["t"], "song");
        assert_eq!(sp["v"]["title"], "Track");
        assert_eq!(sp["v"]["state"], 1);
        assert_eq!(sp["v"]["mime"], "image/png");
        assert_eq!(sp["v"]["cover"], "iVBORw0KGgo=");

        assert_eq!(encode_base64(b"a"), "YQ==");
        assert_eq!(encode_base64(b"ab"), "YWI=");
        assert_eq!(encode_base64(b"abc"), "YWJj");
        assert_eq!(cover_mime(b"\xff\xd8\xff\xe0"), "image/jpeg");
        assert_eq!(cover_mime(b"RIFF\0\0\0\0WEBP"), "image/webp");
    }

    #[test]
    fn folder_listing_ignores_links_escaping_folder_and_caps_at_1000() {
        let dir = test_dir("folder-limits");
        let inside = dir.join("in");
        let outside = dir.join("out");
        std::fs::create_dir_all(&inside).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("leak.png"), b"x").unwrap();

        let made = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .args([inside.join("way"), outside.clone()])
            .output()
            .unwrap();
        assert!(made.status.success());

        for i in 0..1005 {
            std::fs::write(inside.join(format!("p{i:04}.png")), b"p").unwrap();
        }
        let (_, names) = list_folder_media(&inside).unwrap();
        assert_eq!(names.len(), MAX_FOLDER_FILES);
        assert!(!names.iter().any(|n| n == "leak.png" || n == "way"));
        let _ = std::fs::remove_dir(inside.join("way"));
    }

    #[test]
    fn one_shot_timer_fires_and_drop_cancels_it() {
        use windows::Win32::UI::WindowsAndMessaging::{
            DispatchMessageW, GetMessageW, MSG, TranslateMessage,
        };

        let fired = Rc::new(RefCell::new(0u32));
        let f1 = Rc::clone(&fired);
        let _t1 = Timer::once(25, move || *f1.borrow_mut() += 1).unwrap();

        let cancelled_fired = Rc::new(RefCell::new(false));
        let f2 = Rc::clone(&cancelled_fired);
        let t2 = Timer::once(20, move || *f2.borrow_mut() = true).unwrap();
        drop(t2);

        let end = Instant::now() + Duration::from_secs(2);
        // SAFETY: Fallback wake-up timer so the test loop always terminates within 2 s.
        let wake = unsafe { SetTimer(None, 0, 50, None) };
        let mut msg = MSG::default();
        while *fired.borrow() == 0 && Instant::now() < end {
            // SAFETY: Pumping thread messages to dispatch the one-shot `Timer`.
            let r = unsafe { GetMessageW(&mut msg, None, 0, 0) };
            if r.0 <= 0 {
                break;
            }
            // SAFETY: Translating and dispatching the retrieved thread message.
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        if wake != 0 {
            // SAFETY: Cleaning up the fallback wake-up timer.
            let _ = unsafe { KillTimer(None, wake) };
        }
        assert_eq!(*fired.borrow(), 1);
        assert!(!*cancelled_fired.borrow());
    }

    // --- WebView2 desktop integration tests (run by coordinator on desktop) ---

    mod desktop_tests {
        use super::*;
        use std::io::Write as _;
        use std::net::{TcpListener, UdpSocket};
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        use std::thread;
        use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
        use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL};
        use windows::Win32::Graphics::Direct3D11::{
            D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice,
        };
        use windows::Win32::Graphics::DirectComposition::{
            DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
        };
        use windows::Win32::Graphics::Dxgi::IDXGIDevice;
        use windows::Win32::Graphics::Imaging::{
            CLSID_WICImagingFactory, GUID_WICPixelFormat32bppBGRA, IWICImagingFactory,
            WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
        };
        use windows::Win32::Media::MediaFoundation::{
            MF_MT_AVG_BITRATE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE,
            MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_VERSION, MFCreateMediaType, MFCreateMemoryBuffer,
            MFCreateSample, MFCreateSinkWriterFromURL, MFMediaType_Video, MFSTARTUP_NOSOCKET,
            MFShutdown, MFStartup, MFVideoFormat_H264, MFVideoFormat_RGB32,
            MFVideoInterlace_Progressive,
        };
        use windows::Win32::System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
            CoUninitialize,
        };
        use windows::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
            HWND_BOTTOM, MSG, RegisterClassW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
            SWP_SHOWWINDOW, SetWindowPos, TranslateMessage, WNDCLASSW, WS_EX_NOACTIVATE,
            WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_POPUP,
        };
        use windows_core::{HSTRING as H101, w as w101};

        unsafe extern "system" fn test_wnd_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            // SAFETY: Default window procedure for our invisible-to-focus test popup.
            unsafe { DefWindowProcW(h, m, w, l) }
        }

        struct TestHost {
            hwnd: HWND,
            dc: IDCompositionDevice,
            _target: IDCompositionTarget,
            root: IDCompositionVisual,
            com: bool,
        }

        impl TestHost {
            fn new(width: i32, height: i32) -> TestHost {
                let host = TestHost::unseen(width, height);
                let flags = SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOMOVE | SWP_NOSIZE;
                // SAFETY: Our own window.
                let _ = unsafe { SetWindowPos(host.hwnd, Some(HWND_BOTTOM), 0, 0, 0, 0, flags) };
                host
            }

            /// Pages draw in it all the same.
            fn unseen(width: i32, height: i32) -> TestHost {
                // SAFETY: Initializing STA COM for WebView2 on the test thread.
                let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
                let monitors = crate::desktop::monitors();
                let target_mon = monitors
                    .iter()
                    .find(|m| !m.primary)
                    .or_else(|| monitors.first());
                let (x, y) = target_mon.map_or((0, 0), |m| (m.rect.left, m.rect.top));

                // SAFETY: Creating a non-activating tool popup.
                let hwnd = unsafe {
                    let hi = GetModuleHandleW(None).unwrap();
                    let cls = w101!("NaptopWebTestPopup");
                    let _ = RegisterClassW(&WNDCLASSW {
                        lpfnWndProc: Some(test_wnd_proc),
                        hInstance: hi.into(),
                        lpszClassName: cls,
                        ..Default::default()
                    });
                    CreateWindowExW(
                        WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP,
                        cls,
                        w101!("NaptopWebTest"),
                        WS_POPUP,
                        x,
                        y,
                        width,
                        height,
                        None,
                        None,
                        Some(hi.into()),
                        None,
                    )
                    .unwrap()
                };

                // SAFETY: Creating a D3D11 + DirectComposition host visual tree for `hwnd`.
                let (dc, target, root) = unsafe {
                    let mut dev = None;
                    let mut fl = D3D_FEATURE_LEVEL::default();
                    D3D11CreateDevice(
                        None,
                        D3D_DRIVER_TYPE_HARDWARE,
                        Default::default(),
                        D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                        None,
                        D3D11_SDK_VERSION,
                        Some(&mut dev),
                        Some(&mut fl),
                        None,
                    )
                    .unwrap();
                    let dev = dev.unwrap();
                    let dxgi: IDXGIDevice = dev.cast().unwrap();
                    let dc: IDCompositionDevice = DCompositionCreateDevice(&dxgi).unwrap();
                    let target = dc.CreateTargetForHwnd(hwnd, true).unwrap();
                    let root = dc.CreateVisual().unwrap();
                    target.SetRoot(&root).unwrap();
                    dc.Commit().unwrap();
                    (dc, target, root)
                };

                TestHost {
                    hwnd,
                    dc,
                    _target: target,
                    root,
                    com,
                }
            }

            fn new_visual(&self) -> IUnknown {
                // SAFETY: Creating and attaching a child DirectComposition visual on the STA thread.
                unsafe {
                    let v = self.dc.CreateVisual().unwrap();
                    self.root.AddVisual(&v, true, None).unwrap();
                    self.dc.Commit().unwrap();
                    v.cast::<IUnknown>().unwrap()
                }
            }

            fn commit(&self) {
                // SAFETY: Committing DirectComposition visual updates after Shown.
                unsafe {
                    let _ = self.dc.Commit();
                }
            }
        }

        impl Drop for TestHost {
            fn drop(&mut self) {
                // SAFETY: Destroying the test popup window and balancing COM initialization.
                unsafe {
                    let _ = DestroyWindow(self.hwnd);
                    if self.com {
                        CoUninitialize();
                    }
                }
            }
        }

        fn pump_until(timeout: Duration, mut done: impl FnMut() -> bool) -> bool {
            let end = Instant::now() + timeout;
            // SAFETY: Periodic wake-up timer so GetMessageW does not block past `timeout`.
            let tid = unsafe { SetTimer(None, 0, 20, None) };
            let mut msg = MSG::default();
            let mut met = done();
            while !met && Instant::now() < end {
                // SAFETY: Pumping Win32/COM/WebView2 messages on the test thread.
                let r = unsafe { GetMessageW(&mut msg, None, 0, 0) };
                if r.0 <= 0 {
                    break;
                }
                // SAFETY: Translating and dispatching the retrieved message.
                unsafe {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                met = done();
            }
            if tid != 0 {
                // SAFETY: Removing the wake-up timer created above.
                let _ = unsafe { KillTimer(None, tid) };
            }
            met
        }

        fn it_dir(name: &str) -> PathBuf {
            let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("target")
                .join("test-web-it")
                .join(name);
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            dir
        }

        fn decode_png_bgra(png: &[u8]) -> (u32, u32, Vec<u8>) {
            // SAFETY: Decoding an in-memory PNG using Windows Imaging Component on our STA thread.
            unsafe {
                let factory: IWICImagingFactory =
                    CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).unwrap();
                let stream = factory.CreateStream().unwrap();
                stream.InitializeFromMemory(png).unwrap();
                let dec = factory
                    .CreateDecoderFromStream(
                        &stream,
                        std::ptr::null(),
                        WICDecodeMetadataCacheOnDemand,
                    )
                    .unwrap();
                let frame = dec.GetFrame(0).unwrap();
                let conv = factory.CreateFormatConverter().unwrap();
                conv.Initialize(
                    &frame,
                    &GUID_WICPixelFormat32bppBGRA,
                    WICBitmapDitherTypeNone,
                    None,
                    0.0,
                    WICBitmapPaletteTypeCustom,
                )
                .unwrap();
                let (mut w, mut h) = (0u32, 0u32);
                conv.GetSize(&mut w, &mut h).unwrap();
                let mut buf = vec![0u8; (w * h * 4) as usize];
                conv.CopyPixels(std::ptr::null(), w * 4, &mut buf).unwrap();
                (w, h, buf)
            }
        }

        fn write_60fps_mp4(path: &Path) {
            let (w, h, fps, frames) = (64u32, 64u32, 60u32, 120u32);
            // SAFETY: Generating a tiny 2-second 60fps H.264 MP4 in `target/` via Media Foundation.
            unsafe {
                MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).unwrap();
                let writer =
                    MFCreateSinkWriterFromURL(&H101::from(path.as_os_str()), None, None).unwrap();

                let out_type = MFCreateMediaType().unwrap();
                out_type
                    .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                    .unwrap();
                out_type
                    .SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)
                    .unwrap();
                out_type.SetUINT32(&MF_MT_AVG_BITRATE, 400_000).unwrap();
                out_type
                    .SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
                    .unwrap();
                out_type
                    .SetUINT64(&MF_MT_FRAME_SIZE, (u64::from(w) << 32) | u64::from(h))
                    .unwrap();
                out_type
                    .SetUINT64(&MF_MT_FRAME_RATE, (u64::from(fps) << 32) | 1)
                    .unwrap();
                let stream_idx = writer.AddStream(&out_type).unwrap();

                let in_type = MFCreateMediaType().unwrap();
                in_type
                    .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                    .unwrap();
                in_type
                    .SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)
                    .unwrap();
                in_type
                    .SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
                    .unwrap();
                in_type
                    .SetUINT64(&MF_MT_FRAME_SIZE, (u64::from(w) << 32) | u64::from(h))
                    .unwrap();
                in_type
                    .SetUINT64(&MF_MT_FRAME_RATE, (u64::from(fps) << 32) | 1)
                    .unwrap();
                writer
                    .SetInputMediaType(stream_idx, &in_type, None)
                    .unwrap();
                writer.BeginWriting().unwrap();

                let frame_dur = 10_000_000i64 / i64::from(fps);
                let byte_len = w * h * 4;
                for i in 0..frames {
                    let buf = MFCreateMemoryBuffer(byte_len).unwrap();
                    let mut ptr = std::ptr::null_mut();
                    buf.Lock(&mut ptr, None, None).unwrap();
                    let slice = std::slice::from_raw_parts_mut(ptr, byte_len as usize);
                    let c = ((i * 19) % 255) as u8;
                    for px in slice.as_chunks_mut::<4>().0 {
                        px[0] = c;
                        px[1] = 255 - c;
                        px[2] = 128;
                        px[3] = 255;
                    }
                    buf.Unlock().unwrap();
                    buf.SetCurrentLength(byte_len).unwrap();

                    let sample = MFCreateSample().unwrap();
                    sample.AddBuffer(&buf).unwrap();
                    sample.SetSampleTime(i64::from(i) * frame_dur).unwrap();
                    sample.SetSampleDuration(frame_dur).unwrap();
                    writer.WriteSample(stream_idx, &sample).unwrap();
                }
                writer.Finalize().unwrap();
                let _ = MFShutdown();
            }
        }

        fn tiny_red_png() -> Vec<u8> {
            // Minimal valid 1x1 red PNG (255, 0, 0, 255).
            vec![
                0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48,
                0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00,
                0x00, 0x90, 0x77, 0x53, 0xDE, 0x00, 0x00, 0x00, 0x0C, 0x49, 0x44, 0x41, 0x54, 0x08,
                0xD7, 0x63, 0xF8, 0xCF, 0xC0, 0x00, 0x00, 0x03, 0x01, 0x01, 0x00, 0x18, 0xDD, 0x8D,
                0xB0, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
            ]
        }

        #[test]
        #[ignore]
        fn webview_renders_color_and_vietnamese_path() {
            assert!(available(), "WebView2 runtime not installed");
            let host = TestHost::new(320, 200);
            let root = it_dir("color");
            let page_dir = root.join("Nền #1 100% đẹp");
            std::fs::create_dir_all(&page_dir).unwrap();
            let main_file = "trang #1 100%.html";
            std::fs::write(
                page_dir.join(main_file),
                "<!doctype html><style>html,body{margin:0;height:100%;background:rgb(20,200,60)}</style>",
            )
            .unwrap();

            let web = Web::new(root.join("data"));
            let visual = host.new_visual();
            let news: Rc<RefCell<Vec<News>>> = Default::default();
            let n2 = Rc::clone(&news);
            let source = Source {
                path: page_dir.join(main_file),
                kind: Kind::Web,
                maker: Maker::Plain,
                title: "Color".into(),
                own: page_dir.clone(),
                dir: page_dir,
                file: main_file.into(),
                preview: None,
                items: vec![],
            };
            let page = web.open(
                Order {
                    source,
                    adjust: Adjust::default(),
                    fps: 30,
                    size: (320, 200),
                    percent: 100,
                    over_video: false,
                    card: None,
                    memory: 0,
                    share: 0,
                },
                host.hwnd,
                &visual,
                Box::new(move |ev| n2.borrow_mut().push(ev)),
            );

            assert!(
                pump_until(Duration::from_secs(15), || {
                    news.borrow().contains(&News::Shown)
                }),
                "never shown: {:?}",
                news.borrow()
            );
            host.commit();
            pump_until(Duration::from_millis(200), || false);

            let shot: Rc<RefCell<Option<Option<Vec<u8>>>>> = Default::default();
            let s2 = Rc::clone(&shot);
            page.picture(Box::new(move |png| *s2.borrow_mut() = Some(png)));
            assert!(pump_until(Duration::from_secs(5), || shot
                .borrow()
                .is_some()));
            let png = shot.borrow().as_ref().unwrap().clone().expect("no PNG");
            let (w, h, bgra) = decode_png_bgra(&png);
            let idx = ((h / 2) * w + (w / 2)) as usize * 4;
            let (b, g, r) = (bgra[idx], bgra[idx + 1], bgra[idx + 2]);
            eprintln!("color capture {w}x{h} center RGB=({r},{g},{b})");
            assert!(
                r.abs_diff(20) <= 5 && g.abs_diff(200) <= 5 && b.abs_diff(60) <= 5,
                "unexpected color ({r},{g},{b})"
            );

            drop(page);
            drop(web);
            pump_until(Duration::from_millis(300), || false);
        }

        /// What a page tells with `console.error` or because it fails, while it plays unseen, and how
        /// busy it kept the graphics card in the last ten seconds. A limit for the memory is new, so
        /// the same page without one goes only when this one is there.
        fn hear(
            name: &str,
            html: &str,
            limits: (Option<Card>, u32, u32),
            seconds: u64,
            enough: impl Fn(&[News]) -> bool,
        ) -> (Vec<News>, f64) {
            assert!(available());
            let host = TestHost::unseen(1280, 720);
            let root = it_dir(name);
            let page_dir = root.join("page");
            std::fs::create_dir_all(&page_dir).unwrap();
            std::fs::write(page_dir.join("index.html"), html).unwrap();
            let web = Web::new(root.join("data"));
            let file = page_dir.join("index.html");
            let start = |(card, memory, share)| {
                let news: Rc<RefCell<Vec<News>>> = Default::default();
                let n2 = Rc::clone(&news);
                let page = web.open(
                    Order {
                        source: crate::source::open(&file, crate::text::Lang::En).unwrap(),
                        adjust: Adjust::default(),
                        fps: 60,
                        size: (1280, 720),
                        percent: 100,
                        over_video: false,
                        card,
                        memory,
                        share,
                    },
                    host.hwnd,
                    &host.new_visual(),
                    Box::new(move |ev| n2.borrow_mut().push(ev)),
                );
                (page, news)
            };
            let shown = |news: &RefCell<Vec<News>>| {
                pump_until(Duration::from_secs(15), || {
                    news.borrow().contains(&News::Shown)
                })
            };
            let before = (limits.1 > 0).then(|| start((None, 0, 0)));
            assert!(before.as_ref().is_none_or(|(_, news)| shown(news)));
            let (page, news) = start(limits);
            assert!(shown(&news), "{news:?}");
            drop(before);
            let mut busy = Vec::new();
            pump_until(Duration::from_secs(seconds), || {
                let p = page.inner.borrow();
                let b = p.browser.borrow();
                let now = b.taken.as_ref().map_or(0., |(_, t)| t.card());
                if busy.last().is_none_or(|(_, last)| *last != now) {
                    let mb = b.taken.as_ref().map_or(0, |(_, t)| t.memory() >> 20);
                    eprintln!("{now} % with {} turns, {mb} MB", b.turns);
                    busy.push((Instant::now(), now));
                }
                enough(&news.borrow())
            });
            let late = |at: &Instant| at.elapsed() < Duration::from_secs(10);
            let late: Vec<f64> = busy.iter().filter(|b| late(&b.0)).map(|b| b.1).collect();
            let busy = late.iter().sum::<f64>() / late.len().max(1) as f64;
            drop(page);
            drop(web);
            pump_until(Duration::from_millis(300), || false);
            (news.take(), busy)
        }

        #[test]
        #[ignore = "starts browsers"]
        fn a_page_draws_on_the_card_that_was_picked() {
            let html = r#"<!doctype html><canvas></canvas><script>
const gl = document.querySelector('canvas').getContext('webgl');
const about = gl.getExtension('WEBGL_debug_renderer_info');
console.error(gl.getParameter(about.UNMASKED_RENDERER_WEBGL));
</script>"#;
            for card in crate::cards::all() {
                let name = format!("card-{}", card.id);
                let told = |all: &[News]| all.iter().any(|n| matches!(n, News::Trouble(_)));
                let (news, _) = hear(&name, html, (Some(card.clone()), 0, 0), 20, told);
                eprintln!("{}: {news:?}", card.name);
                let right = |n: &News| matches!(n, News::Trouble(t) if t.contains(&card.name));
                assert!(news.iter().any(right), "not on {}", card.name);
            }
        }

        #[test]
        #[ignore = "starts a browser and takes a lot of memory for a moment"]
        fn a_page_that_takes_too_much_memory_ends() {
            let html = r#"<!doctype html><script>
const all = [];
setInterval(() => { if (all.length < 40) all.push(new Uint8Array(4e7).fill(1)); }, 100);
</script>"#;
            let failed = |all: &[News]| all.iter().any(|n| matches!(n, News::Failed(_)));
            let (news, _) = hear("memory", html, (None, 1024, 0), 30, failed);
            assert!(news.contains(&News::Failed(limits::TOO_MUCH.0)), "{news:?}");
        }

        #[test]
        #[ignore = "starts a browser and keeps the graphics card busy"]
        fn a_page_stays_within_its_share_of_the_card() {
            // As much work for each picture as the card does in about 10 ms.
            let html = r#"<!doctype html><canvas width="640" height="360"></canvas><script>
const gl = document.querySelector('canvas').getContext('webgl2');
const make = (kind, text) => { const s = gl.createShader(kind); gl.shaderSource(s, '#version 300 es\nprecision highp float;' + text); gl.compileShader(s); return s; };
const p = gl.createProgram();
gl.attachShader(p, make(gl.VERTEX_SHADER, 'in vec2 a; void main() { gl_Position = vec4(a, 0., 1.); }'));
gl.attachShader(p, make(gl.FRAGMENT_SHADER, `uniform float t; uniform int n; out vec4 c; void main() {
  float x = gl_FragCoord.x * .001 + t; for (int i = 0; i < n; i++) x = sin(x * 1.1 + gl_FragCoord.y) + cos(x);
  c = vec4(fract(x), .3, .5, 1.); }`));
gl.linkProgram(p); gl.useProgram(p);
gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW);
gl.enableVertexAttribArray(0); gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
const [t, turns] = ['t', 'n'].map((u) => gl.getUniformLocation(p, u));
let n = 200;
const paint = (now) => { gl.uniform1f(t, now / 1e3); gl.uniform1i(turns, n); gl.drawArrays(gl.TRIANGLES, 0, 3); };
for (let i = 0; i < 40; i++) {
  const from = performance.now();
  paint(i); gl.readPixels(0, 0, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, new Uint8Array(4));
  n = Math.ceil(n * Math.min(2, Math.sqrt(10 / Math.max(.1, performance.now() - from))));
}
let count = 0;
const draw = (now) => { count++; paint(now); requestAnimationFrame(draw); };
requestAnimationFrame(draw);
const rate = (from, to, name) => { let had; setTimeout(() => had = count, from); setTimeout(() => console.error(name + ' ' + (count - had) * 1000 / (to - from)), to); };
rate(200, 1200, 'before'); rate(15000, 25000, 'after');
</script>"#;
            let told = |all: &[News]| {
                let told = all.iter().filter(|n| matches!(n, News::Trouble(_)));
                told.count() == 2
            };
            for card in crate::cards::all() {
                let name = format!("share-{}", card.id);
                let (news, busy) = hear(&name, html, (Some(card.clone()), 0, 20), 35, told);
                eprintln!("{}: {news:?}, {busy} %", card.name);
                let rate = |name: &str| {
                    let mut all = news.iter().filter_map(|n| match n {
                        News::Trouble(t) => t.split_once(name)?.1.trim().parse::<f64>().ok(),
                        _ => None,
                    });
                    all.next().unwrap()
                };
                assert!(rate("after") < rate("before") * 0.6);
                assert!((5. ..25.).contains(&busy));
            }
        }

        #[test]
        #[ignore]
        fn webview_delivers_wallpaper_engine_and_lively_controls() {
            assert!(available());
            let host = TestHost::new(320, 200);
            let root = it_dir("controls");
            let web = Web::new(root.join("data"));

            // 1. Wallpaper Engine page: props, live set, pause/play, audio, song, file:/// + Range.
            let we_dir = root.join("we");
            std::fs::create_dir_all(&we_dir).unwrap();
            let chosen_img = root.join("pic #1.png");
            std::fs::write(&chosen_img, tiny_red_png()).unwrap();
            std::fs::write(
                we_dir.join("index.html"),
                r#"<!doctype html><script>
const state = { init: null, updated: null, fps: 0, paused: [], audio: 0, song: null, thumb: null, fileOk: false, rangeOk: false };
const check = () => {
  if (state.init && state.updated && state.fps === 30 && state.paused.join(',') === 'true,false'
      && state.audio > 0 && state.song === 'Hello' && state.thumb && state.fileOk && state.rangeOk) {
    console.error('WE_PASS');
  }
};
window.wallpaperPropertyListener = {
  state,
  applyGeneralProperties(p) { this.state.fps = p.fps; check(); },
  applyUserProperties(p) {
    const state = this.state;
    if (!state.init && p.sw && p.sl && p.bg) {
      state.init = [p.sw.value, p.sl.value];
      fetch('file:///' + p.bg.value).then(r => { state.fileOk = r.status === 200; check(); });
      fetch('file:///' + p.bg.value, { headers: { Range: 'bytes=0-7' } }).then(r => {
        state.rangeOk = r.status === 206; check();
      });
    } else if (p.sl && p.sl.value === 9) {
      state.updated = p.sl.value;
      check();
    }
  },
  setPaused(v) { this.state.paused.push(v); check(); },
};
window.wallpaperRegisterAudioListener(a => { if (a.length === 128 && a[0] > 0.4) { state.audio++; check(); } });
window.wallpaperRegisterMediaPropertiesListener(m => { state.song = m.title; check(); });
window.wallpaperRegisterMediaThumbnailListener(t => { if (t.primaryColor.startsWith('rgb(')) { state.thumb = t.primaryColor; check(); } });
</script>"#,
            )
            .unwrap();

            let we_source = make_source(
                we_dir,
                Maker::Engine,
                vec![
                    Item {
                        key: "sw".into(),
                        label: "Switch".into(),
                        control: Control::Switch,
                        default: json!(true),
                        condition: String::new(),
                    },
                    Item {
                        key: "sl".into(),
                        label: "Slider".into(),
                        control: Control::Slider {
                            min: 0.0,
                            max: 10.0,
                            step: 1.0,
                        },
                        default: json!(3),
                        condition: String::new(),
                    },
                    Item {
                        key: "bg".into(),
                        label: "BG".into(),
                        control: Control::File(FileKind::Picture),
                        default: json!(""),
                        condition: String::new(),
                    },
                ],
            );
            let mut adj = Adjust::default();
            adj.set
                .insert("bg".into(), json!(chosen_img.to_str().unwrap()));
            let visual = host.new_visual();
            let news: Rc<RefCell<Vec<News>>> = Default::default();
            let n2 = Rc::clone(&news);
            let page = web.open(
                Order {
                    source: we_source,
                    adjust: adj.clone(),
                    fps: 30,
                    size: (320, 200),
                    percent: 100,
                    over_video: false,
                    card: None,
                    memory: 0,
                    share: 0,
                },
                host.hwnd,
                &visual,
                Box::new(move |ev| n2.borrow_mut().push(ev)),
            );
            assert!(pump_until(Duration::from_secs(15), || {
                news.borrow().contains(&News::Shown)
            }));
            host.commit();
            assert!(
                news.borrow().contains(&News::Wants {
                    sound: true,
                    song: true
                }),
                "wants missing: {:?}",
                news.borrow()
            );

            adj.set.insert("sl".into(), json!(9));
            page.set(&adj, 0);
            page.pause();
            pump_until(Duration::from_millis(150), || false);
            page.play();
            pump_until(Duration::from_millis(150), || false);
            let mut levels = [0.0f32; 128];
            levels[0] = 0.75;
            page.sound(&levels);
            page.song(&Song {
                title: "Hello".into(),
                artist: "A".into(),
                album: "B".into(),
                state: Playback::Playing,
                cover: tiny_red_png(),
            });

            assert!(
                pump_until(Duration::from_secs(5), || {
                    news.borrow()
                        .iter()
                        .any(|n| matches!(n, News::Trouble(m) if m.contains("WE_PASS")))
                }),
                "WE controls failed: {:?}",
                news.borrow()
            );
            drop(page);

            // 2. Lively page: LivelyProperties.json dropdown + folderDropdown + live update.
            let lv_dir = root.join("lively");
            std::fs::create_dir_all(&lv_dir).unwrap();
            std::fs::write(
                lv_dir.join("LivelyProperties.json"),
                r#"{"mode":{"type":"dropdown","value":2,"items":["A","B","C"]},"bg":{"type":"folderDropdown","value":"sky.jpg","folder":"imgs"}}"#,
            )
            .unwrap();
            std::fs::write(
                lv_dir.join("index.html"),
                r#"<!doctype html><script>
const got = {};
function livelyPropertyListener(k, v) {
  got[k] = v;
  if (got.mode === 1 && got.bg === 'imgs/sky.jpg') console.error('LIVELY_PASS');
}
function livelyAudioListener(a) {
  if (a.length === 128 && a[0] === 0.75 && a[1] === 0.375 && a[2] === 0 && a[127] === 0.5) console.error('LIVELY_HEARS');
}
</script>"#,
            )
            .unwrap();
            let lv_source = make_source(lv_dir, Maker::Lively, vec![]);
            let visual2 = host.new_visual();
            let lv_news: Rc<RefCell<Vec<News>>> = Default::default();
            let ln2 = Rc::clone(&lv_news);
            let lv_page = web.open(
                Order {
                    source: lv_source,
                    adjust: Adjust::default(),
                    fps: 30,
                    size: (320, 200),
                    percent: 100,
                    over_video: false,
                    card: None,
                    memory: 0,
                    share: 0,
                },
                host.hwnd,
                &visual2,
                Box::new(move |ev| ln2.borrow_mut().push(ev)),
            );
            assert!(pump_until(Duration::from_secs(15), || {
                lv_news.borrow().contains(&News::Shown)
            }));
            let mut lv_adj = Adjust::default();
            lv_adj.set.insert("mode".into(), json!(1));
            lv_page.set(&lv_adj, 0);
            assert!(
                pump_until(Duration::from_secs(5), || {
                    lv_news
                        .borrow()
                        .iter()
                        .any(|n| matches!(n, News::Trouble(m) if m.contains("LIVELY_PASS")))
                }),
                "Lively controls failed: {:?}",
                lv_news.borrow()
            );
            let mut levels = [0.; 128];
            (levels[0], levels[64], levels[127]) = (1., 0.5, 1.);
            assert!(
                pump_until(Duration::from_secs(5), || {
                    lv_page.sound(&levels);
                    let hears =
                        |n: &News| matches!(n, News::Trouble(m) if m.contains("LIVELY_HEARS"));
                    lv_news.borrow().iter().any(hears)
                }),
                "Lively sound failed: {:?}",
                lv_news.borrow()
            );

            drop(lv_page);
            drop(web);
            pump_until(Duration::from_millis(300), || false);
        }

        #[test]
        #[ignore]
        fn the_page_of_the_guides_works() {
            use crate::scene::native;
            use crate::text::Lang;
            assert!(available());
            let host = TestHost::new(320, 200);
            let root = it_dir("guide");
            let web = Web::new(root.join("data"));
            for (i, (_, examples)) in native::guides().into_iter().enumerate() {
                let folder = root.join(i.to_string());
                native::page_template(&folder, "Guide", Lang::En).unwrap();
                let of = |kind, part: &str| {
                    let mut found = examples.iter().filter(|e| e.0 == kind);
                    found.find(|e| e.1.contains(part)).unwrap().1
                };
                let options = of("json", r#""type": "color", "text""#);
                std::fs::write(folder.join("index.html"), of("html", "")).unwrap();
                std::fs::write(folder.join("LivelyProperties.json"), options).unwrap();
                let source = crate::source::open(&folder.join("LivelyInfo.json"), Lang::En);
                let source = source.unwrap();
                assert_eq!(source.items.len(), 1);

                let visual = host.new_visual();
                let news: Rc<RefCell<Vec<News>>> = Default::default();
                let n2 = Rc::clone(&news);
                let page = web.open(
                    Order {
                        source,
                        adjust: Adjust::default(),
                        fps: 30,
                        size: (320, 200),
                        percent: 100,
                        over_video: false,
                        card: None,
                        memory: 0,
                        share: 0,
                    },
                    host.hwnd,
                    &visual,
                    Box::new(move |ev| n2.borrow_mut().push(ev)),
                );
                let told = |what: News| {
                    pump_until(Duration::from_secs(15), || news.borrow().contains(&what))
                };
                assert!(told(News::Shown), "{:?}", news.borrow());
                assert!(
                    told(News::Wants {
                        sound: true,
                        song: true
                    }),
                    "{:?}",
                    news.borrow()
                );
                host.commit();
                // How many pixels have the colour of the letters, and the colour of a corner.
                let look = || {
                    pump_until(Duration::from_millis(300), || false);
                    let shot: Rc<RefCell<Option<Option<Vec<u8>>>>> = Default::default();
                    let s2 = Rc::clone(&shot);
                    page.picture(Box::new(move |png| *s2.borrow_mut() = Some(png)));
                    pump_until(Duration::from_secs(5), || shot.borrow().is_some());
                    let png = shot.take().flatten().expect("no picture");
                    let (_, _, all) = decode_png_bgra(&png);
                    let all = all.as_chunks::<4>().0;
                    let white = all.iter().filter(|p| p[0] > 250 && p[2] > 250).count();
                    (white, [all[0][2], all[0][1], all[0][0]])
                };
                let quiet = look();
                assert_eq!(quiet.1, [0x12, 0x12, 0x2B]);
                page.song(&Song {
                    title: "A much longer title".into(),
                    artist: "Someone".into(),
                    album: String::new(),
                    state: Playback::Playing,
                    cover: Vec::new(),
                });
                let song = look();
                assert!(song.0 > quiet.0 * 3 / 2, "{} {}", song.0, quiet.0);
                page.sound(&[1.; 128]);
                let mut adjust = Adjust::default();
                adjust.set.insert("back".into(), json!("#204060"));
                page.set(&adjust, 0);
                let loud = look();
                assert!(loud.0 > song.0, "{} {}", loud.0, song.0);
                assert_eq!(loud.1, [0x20, 0x40, 0x60]);
                let wrong = |n: &News| matches!(n, News::Trouble(_));
                assert!(!news.borrow().iter().any(wrong), "{:?}", news.borrow());
                drop(page);
            }
            drop(web);
            pump_until(Duration::from_millis(300), || false);
        }

        #[test]
        #[ignore]
        fn webview_caps_rate_for_canvas_css_and_video() {
            assert!(available());
            let host = TestHost::new(320, 200);
            let root = it_dir("rate");
            let page_dir = root.join("page");
            std::fs::create_dir_all(&page_dir).unwrap();
            write_60fps_mp4(&page_dir.join("clip.mp4"));
            std::fs::write(
                page_dir.join("index.html"),
                r#"<!doctype html><style>
#box { width: 40px; height: 40px; background: #0f0; animation: tick 1ms steps(2) infinite; }
@keyframes tick { from { opacity: 0.4; } to { opacity: 1; } }
</style>
<canvas id="cv" width="64" height="64"></canvas><div id="box"></div>
<video id="v" src="clip.mp4" autoplay muted loop playsinline width="64" height="64"></video>
<script>
const ctx = cv.getContext('2d');
let rafN = 0, cssN = 0, vidStart = null, vidEnd = 0, measuring = false;
box.addEventListener('animationiteration', () => { if (measuring) cssN++; });
const draw = (t) => {
  if (measuring) rafN++;
  ctx.fillStyle = `rgb(${(t|0)%255}, 120, 40)`;
  ctx.fillRect(0, 0, 64, 64);
  requestAnimationFrame(draw);
};
requestAnimationFrame(draw);
const vf = (t, m) => {
  if (measuring) { if (vidStart === null) vidStart = m.presentedFrames; vidEnd = m.presentedFrames; }
  v.requestVideoFrameCallback(vf);
};
v.requestVideoFrameCallback(vf);
setTimeout(() => {
  measuring = true;
  const t0 = performance.now();
  setTimeout(() => {
    measuring = false;
    const secs = (performance.now() - t0) / 1000;
    const vidFps = vidStart === null ? 0 : (vidEnd - vidStart) / secs;
    console.error(`RATES canvas=${(rafN/secs).toFixed(1)} css=${(cssN/secs).toFixed(1)} video=${vidFps.toFixed(1)}`);
  }, 2000);
}, 1000);
</script>"#,
            )
            .unwrap();

            let web = Web::new(root.join("data"));
            let visual = host.new_visual();
            let news: Rc<RefCell<Vec<News>>> = Default::default();
            let n2 = Rc::clone(&news);
            let page = web.open(
                Order {
                    source: make_source(page_dir, Maker::Plain, vec![]),
                    adjust: Adjust::default(),
                    fps: 30,
                    size: (320, 200),
                    percent: 100,
                    over_video: false,
                    card: None,
                    memory: 0,
                    share: 0,
                },
                host.hwnd,
                &visual,
                Box::new(move |ev| n2.borrow_mut().push(ev)),
            );

            assert!(pump_until(Duration::from_secs(15), || {
                news.borrow().contains(&News::Shown)
            }));
            host.commit();
            assert!(
                pump_until(Duration::from_secs(8), || {
                    news.borrow()
                        .iter()
                        .any(|n| matches!(n, News::Trouble(m) if m.contains("RATES ")))
                }),
                "no rates reported: {:?}",
                news.borrow()
            );

            let line = news
                .borrow()
                .iter()
                .find_map(|n| match n {
                    News::Trouble(m) if m.contains("RATES ") => Some(m.clone()),
                    _ => None,
                })
                .unwrap();
            eprintln!("measured: {line}");
            let parse = |key: &str| -> f64 {
                line.split_whitespace()
                    .find_map(|tok| tok.strip_prefix(key))
                    .unwrap()
                    .parse()
                    .unwrap()
            };
            let (canvas, css, video) = (parse("canvas="), parse("css="), parse("video="));
            assert!((10.0..=35.0).contains(&canvas), "canvas={canvas}");
            assert!((10.0..=35.0).contains(&css), "css={css}");
            assert!((10.0..=35.0).contains(&video), "video={video}");

            drop(page);
            drop(web);
            pump_until(Duration::from_millis(300), || false);
        }

        #[test]
        #[ignore]
        fn webview_blocks_network_when_offline_and_allows_when_online() {
            assert!(available());
            let host = TestHost::new(320, 200);
            let root = it_dir("network");

            let tcp = TcpListener::bind("127.0.0.1:0").unwrap();
            let tcp_port = tcp.local_addr().unwrap().port();
            tcp.set_nonblocking(true).unwrap();
            let udp = UdpSocket::bind("127.0.0.1:0").unwrap();
            let udp_port = udp.local_addr().unwrap().port();
            udp.set_nonblocking(true).unwrap();

            let stop = Arc::new(AtomicBool::new(false));
            let tcp_hits = Arc::new(AtomicUsize::new(0));
            let udp_hits = Arc::new(AtomicUsize::new(0));

            let (s1, th) = (Arc::clone(&stop), Arc::clone(&tcp_hits));
            let tcp_thread = thread::spawn(move || {
                while !s1.load(Ordering::Relaxed) {
                    if let Ok((mut sock, _)) = tcp.accept() {
                        th.fetch_add(1, Ordering::SeqCst);
                        let _ = sock.write_all(
                            b"HTTP/1.1 200 OK\r\nAccess-Control-Allow-Origin: *\r\nContent-Length: 2\r\n\r\nok",
                        );
                    } else {
                        thread::sleep(Duration::from_millis(10));
                    }
                }
            });
            let (s2, uh) = (Arc::clone(&stop), Arc::clone(&udp_hits));
            let udp_thread = thread::spawn(move || {
                let mut buf = [0u8; 256];
                while !s2.load(Ordering::Relaxed) {
                    if udp.recv_from(&mut buf).is_ok() {
                        uh.fetch_add(1, Ordering::SeqCst);
                    } else {
                        thread::sleep(Duration::from_millis(10));
                    }
                }
            });

            let off_dir = root.join("offline");
            std::fs::create_dir_all(&off_dir).unwrap();
            std::fs::write(
                off_dir.join("index.html"),
                format!(
                    r#"<!doctype html><head>
<link rel="preconnect" href="http://127.0.0.1:{tcp_port}">
<link rel="preconnect" href="http://probe.naptop.test:{tcp_port}">
</head><body><script>
const targets = ['127.0.0.1:{tcp_port}', 'probe.naptop.test:{tcp_port}'];
for (const host of targets) {{
  fetch('http://' + host + '/fetch').catch(() => {{}});
  try {{ new WebSocket('ws://' + host + '/ws'); }} catch {{}}
  const img = new Image(); img.src = 'http://' + host + '/img';
  try {{ new EventSource('http://' + host + '/es'); }} catch {{}}
  try {{ navigator.sendBeacon('http://' + host + '/beacon', 'x'); }} catch {{}}
  const f = document.createElement('iframe'); f.src = 'http://' + host + '/frame'; document.body.append(f);
}}
const rtcGone = typeof RTCPeerConnection === 'undefined' && typeof WebTransport === 'undefined';
if (!rtcGone) {{
  for (const h of ['127.0.0.1:{udp_port}', 'probe.naptop.test:{udp_port}']) {{
    const pc = new RTCPeerConnection({{ iceServers: [{{ urls: 'stun:' + h }}] }});
    pc.createDataChannel('x');
    pc.createOffer().then(o => pc.setLocalDescription(o)).catch(() => {{}});
  }}
}} else {{
  console.error('RTC_REMOVED');
}}
</script></body>"#
                ),
            )
            .unwrap();

            let web = Web::new(root.join("data"));
            let visual = host.new_visual();
            let news: Rc<RefCell<Vec<News>>> = Default::default();
            let n2 = Rc::clone(&news);
            let off_page = web.open(
                Order {
                    source: make_source(off_dir, Maker::Plain, vec![]),
                    adjust: Adjust::default(),
                    fps: 30,
                    size: (320, 200),
                    percent: 100,
                    over_video: false,
                    card: None,
                    memory: 0,
                    share: 0,
                },
                host.hwnd,
                &visual,
                Box::new(move |ev| n2.borrow_mut().push(ev)),
            );

            assert!(pump_until(Duration::from_secs(15), || {
                news.borrow().contains(&News::Shown)
            }));
            pump_until(Duration::from_secs(2), || false);
            assert!(
                news.borrow()
                    .iter()
                    .any(|n| matches!(n, News::Trouble(m) if m.contains("RTC_REMOVED"))),
                "WebRTC was not removed: {:?}",
                news.borrow()
            );
            assert_eq!(tcp_hits.load(Ordering::SeqCst), 0, "offline leaked TCP");
            assert_eq!(udp_hits.load(Ordering::SeqCst), 0, "offline leaked UDP");
            drop(off_page);

            // Now online page must reach the local TCP listener via fetch.
            let on_dir = root.join("online");
            std::fs::create_dir_all(&on_dir).unwrap();
            std::fs::write(
                on_dir.join("index.html"),
                format!(
                    r#"<!doctype html><script>fetch('http://127.0.0.1:{tcp_port}/ok').catch(() => {{}});</script>"#
                ),
            )
            .unwrap();
            let visual2 = host.new_visual();
            let on_news: Rc<RefCell<Vec<News>>> = Default::default();
            let on2 = Rc::clone(&on_news);
            let on_page = web.open(
                Order {
                    source: make_source(on_dir, Maker::Plain, vec![]),
                    adjust: Adjust {
                        net: true,
                        ..Adjust::default()
                    },
                    fps: 30,
                    size: (320, 200),
                    percent: 100,
                    over_video: false,
                    card: None,
                    memory: 0,
                    share: 0,
                },
                host.hwnd,
                &visual2,
                Box::new(move |ev| on2.borrow_mut().push(ev)),
            );
            assert!(pump_until(Duration::from_secs(15), || {
                tcp_hits.load(Ordering::SeqCst) >= 1
            }));

            drop(on_page);
            drop(web);
            stop.store(true, Ordering::Relaxed);
            let _ = tcp_thread.join();
            let _ = udp_thread.join();
            pump_until(Duration::from_millis(300), || false);
        }

        #[test]
        #[ignore]
        fn webview_blocks_popups_downloads_dialogs_and_permissions() {
            assert!(available());
            let host = TestHost::new(320, 200);
            let root = it_dir("blocks");
            let page_dir = root.join("page");
            std::fs::create_dir_all(&page_dir).unwrap();
            std::fs::write(
                page_dir.join("index.html"),
                r#"<!doctype html><body><a id="dl" download="bad.txt" href="data:text/plain,hi">dl</a><script>
window.open('https://wallpaper.naptop/other.html');
document.getElementById('dl').click();
alert('blocked');
confirm('blocked');
prompt('blocked');
if (navigator.geolocation) navigator.geolocation.getCurrentPosition(() => {}, () => {});
if (window.Notification) Notification.requestPermission().catch(() => {});
location.href = 'https://example.com/';
setTimeout(() => {
  if (location.origin === 'https://wallpaper.naptop') console.error('BLOCKED_OK');
}, 300);
</script></body>"#,
            )
            .unwrap();

            let web = Web::new(root.join("data"));
            let visual = host.new_visual();
            let news: Rc<RefCell<Vec<News>>> = Default::default();
            let n2 = Rc::clone(&news);
            let page = web.open(
                Order {
                    source: make_source(page_dir, Maker::Plain, vec![]),
                    adjust: Adjust::default(),
                    fps: 30,
                    size: (320, 200),
                    percent: 100,
                    over_video: false,
                    card: None,
                    memory: 0,
                    share: 0,
                },
                host.hwnd,
                &visual,
                Box::new(move |ev| n2.borrow_mut().push(ev)),
            );

            assert!(
                pump_until(Duration::from_secs(15), || {
                    news.borrow()
                        .iter()
                        .any(|n| matches!(n, News::Trouble(m) if m.contains("BLOCKED_OK")))
                }),
                "page did not complete safely: {:?}",
                news.borrow()
            );
            assert!(
                !news.borrow().iter().any(|n| matches!(n, News::Failed(_))),
                "unexpected failure: {:?}",
                news.borrow()
            );

            drop(page);
            drop(web);
            pump_until(Duration::from_millis(300), || false);
        }

        /// The wallpaper lies in Explorer's window. A page that took the keyboard would take it from
        /// the icons that the person just clicked.
        #[test]
        #[ignore]
        fn a_click_does_not_take_the_keyboard() {
            use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
            use windows::Win32::UI::WindowsAndMessaging::{
                GUITHREADINFO, GetGUIThreadInfo, WINDOW_STYLE, WS_CHILD, WS_DISABLED, WS_VISIBLE,
            };

            assert!(available());
            let host = TestHost::new(320, 200);
            // SAFETY: Two child windows of our own: one for the icons, one like the player's.
            let kinds = [(WINDOW_STYLE(0), 200, 100), (WS_DISABLED, 320, 200)];
            let [icons, wallpaper] = kinds.map(|(more, w, h)| unsafe {
                let name = w101!("NaptopWebTestPopup");
                let style = WS_CHILD | WS_VISIBLE | more;
                let ex = WS_EX_NOREDIRECTIONBITMAP;
                CreateWindowExW(
                    ex,
                    name,
                    None,
                    style,
                    0,
                    0,
                    w,
                    h,
                    Some(host.hwnd),
                    None,
                    None,
                    None,
                )
                .unwrap()
            });
            let in_front = || {
                let mut info = GUITHREADINFO {
                    cbSize: size_of::<GUITHREADINFO>() as u32,
                    ..Default::default()
                };
                // SAFETY: The structure is a local with its size set.
                let _ = unsafe { GetGUIThreadInfo(0, &mut info) };
                info.hwndActive
            };
            let before = in_front();
            // SAFETY: Our own window on this thread, which is not the one in front.
            let _ = unsafe { SetFocus(Some(icons)) };
            // SAFETY: Only asks.
            let focus = || unsafe { GetFocus() };
            assert_eq!(focus(), icons);

            let page_dir = it_dir("focus").join("page");
            std::fs::create_dir_all(&page_dir).unwrap();
            let main = "<!doctype html><input autofocus><script>\
                addEventListener('mousedown', () => { throw new Error('pressed') })</script>";
            std::fs::write(page_dir.join("index.html"), main).unwrap();
            let web = Web::new(page_dir.join("../data"));
            let heard: Rc<RefCell<Vec<News>>> = Rc::default();
            let tell = Rc::clone(&heard);
            let order = Order {
                source: make_source(page_dir.clone(), Maker::Plain, vec![]),
                adjust: Adjust::default(),
                fps: 30,
                size: (320, 200),
                percent: 100,
                over_video: false,
                card: None,
                memory: 0,
                share: 0,
            };
            let page = web.open(
                order,
                wallpaper,
                &host.new_visual(),
                Box::new(move |n| tell.borrow_mut().push(n)),
            );
            let was = |what: &dyn Fn(&News) -> bool| heard.borrow().iter().any(what);
            assert!(pump_until(Duration::from_secs(15), || was(
                &|n| *n == News::Shown
            )));
            assert_eq!(focus(), icons, "an opened page took it");

            for (x, y, down) in [(20, 12, false), (20, 12, true), (20, 12, false)] {
                page.mouse(x, y, down);
                pump_until(Duration::from_millis(150), || false);
            }
            let pressed = |n: &News| matches!(n, News::Trouble(t) if t.contains("pressed"));
            assert!(was(&pressed), "the click did not arrive");
            assert_eq!(focus(), icons, "the click took it");
            assert_eq!(in_front(), before);
            drop(page);
            drop(web);
            pump_until(Duration::from_millis(300), || false);
        }

        #[test]
        #[ignore]
        fn pages_of_different_rates_leave_each_other_alone() {
            assert!(available());
            let host = TestHost::new(320, 200);
            let root = it_dir("rates");
            let page_dir = root.join("page");
            std::fs::create_dir_all(&page_dir).unwrap();
            let main =
                "<!doctype html><style>html,body{margin:0;height:100%;background:#123}</style>";
            std::fs::write(page_dir.join("index.html"), main).unwrap();

            let web = Web::new(root.join("data"));
            type Heard = Rc<RefCell<Vec<News>>>;
            let open = |fps: u32| -> (Page, Heard) {
                let heard = Heard::default();
                let tell = Rc::clone(&heard);
                let order = Order {
                    source: make_source(page_dir.clone(), Maker::Plain, vec![]),
                    adjust: Adjust::default(),
                    fps,
                    size: (320, 200),
                    percent: 100,
                    over_video: false,
                    card: None,
                    memory: 0,
                    share: 0,
                };
                let tell = Box::new(move |n| tell.borrow_mut().push(n));
                (web.open(order, host.hwnd, &host.new_visual(), tell), heard)
            };
            let count =
                |heard: &Heard, what: News| heard.borrow().iter().filter(|n| **n == what).count();
            let shown = |heard: &Heard| {
                let begun = Instant::now();
                let ok = pump_until(Duration::from_secs(15), || count(heard, News::Shown) > 0);
                assert!(ok, "never shown: {:?}", heard.borrow());
                begun.elapsed()
            };

            let (slow, slow_heard) = open(30);
            eprintln!("first page after {:?}", shown(&slow_heard));
            let (fast, fast_heard) = open(60);
            eprintln!("page with another rate after {:?}", shown(&fast_heard));

            // A page that is paused keeps its place and says when it draws again.
            slow.pause();
            pump_until(Duration::from_millis(200), || false);
            let late = Rc::new(Cell::new(false));
            let told = Rc::clone(&late);
            slow.picture(Box::new(move |png| told.set(png.is_none())));
            assert!(late.get(), "a paused page has no picture");
            slow.play();
            assert!(pump_until(Duration::from_secs(3), || {
                count(&slow_heard, News::Awake) == 1
            }));

            drop(fast);
            pump_until(Duration::from_millis(500), || false);
            assert_eq!(*slow_heard.borrow(), [News::Shown, News::Awake]);

            // The same rate again, while its browser is still ending.
            drop(slow);
            let (again, again_heard) = open(30);
            eprintln!("opened again after {:?}", shown(&again_heard));

            // Dropping a page while it opens must not crash or tell anything afterwards.
            let (gone, gone_heard) = open(30);
            drop(gone);
            pump_until(Duration::from_millis(500), || false);
            assert!(gone_heard.borrow().is_empty());

            drop(again);
            drop(web);
            pump_until(Duration::from_millis(300), || false);
        }
    }
}
