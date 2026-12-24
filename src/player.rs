//! One display: the windows behind the icons, and the wallpaper that plays in them.
#![allow(unsafe_code)]

use crate::cage::{self, Cage, Canvas};
use crate::cards::{self, Card};
use crate::desktop::Monitor;
use crate::live::{EV_LIVE, EV_SONG, Inbox, Listener, Live, Way};
use crate::look::{Adjust, General, Look};
use crate::scene::Wants;
use crate::source::{self, Kind, Maker, Source};
use crate::still::Still;
use crate::text::Lang;
use crate::video::{CMD_CLOSE, CMD_PAUSE, CMD_PLAY, EV_CLOSED, EV_FAILED, EV_SHOWN, Worker, post};
use crate::web::{self, Web};
use std::ffi::c_void;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Once, PoisonError};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{Interface, PCWSTR, Result, w};

pub const WM_PLAYER: u32 = WM_APP + 1;
pub(crate) const WM_WALLPAPER_DESTROYED: u32 = WM_APP + 5;

/// The code in a message that says that a wallpaper left a note, next to those of `video.rs`.
const EV_NOTE: u32 = 4;
/// Read and write, for DCompositionCreateSurfaceHandle.
const ALL_RIGHTS: u32 = 3;

// Unique across all Player instances so a shared notify HWND can fan out WM_PLAYER safely.
static NEXT_TOKEN: AtomicUsize = AtomicUsize::new(1);

fn next_token() -> usize {
    NEXT_TOKEN.fetch_add(1, Ordering::Relaxed)
}

/// A wallpaper, and how a display shows it.
#[derive(Clone)]
pub struct Show {
    pub source: Source,
    pub adjust: Adjust,
    pub look: Look,
    /// The graphics card that the person picked, as `cards.rs` names it, or None for that of the
    /// display.
    pub card: Option<String>,
    /// The most megabytes that it may take, or 0 for what Naptop finds right.
    pub memory: u32,
    pub lang: Lang,
    /// The layers that the person put on top. They are a wallpaper of their own, made in Naptop.
    pub top: Option<Box<Show>>,
}

impl Show {
    pub fn new(source: Source, adjust: Adjust, general: &General, lang: Lang) -> Show {
        Show {
            source,
            top: Show::on_top(&adjust, general, lang).map(Box::new),
            look: adjust.look(general),
            card: adjust.card(general).map(Into::into),
            memory: general.limits.memory,
            adjust,
            lang,
        }
    }

    /// Without its layers, when their file is gone or broken, a wallpaper still plays.
    fn on_top(adjust: &Adjust, general: &General, lang: Lang) -> Option<Show> {
        let source = source::open(Path::new(adjust.top.as_ref()?), lang).ok()?;
        let as_below = Adjust {
            level: adjust.level,
            card: adjust.card.clone(),
            ..Adjust::default()
        };
        let made_here = source.maker == Maker::Naptop;
        made_here.then(|| Show::new(source, as_below, general, lang))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Nothing,
    Change,
    Reopen,
}

/// What it takes to get from one to the other.
pub fn step(old: &Show, new: &Show) -> Step {
    let same_top = match (&old.top, &new.top) {
        (Some(a), Some(b)) => step(a, b) == Step::Nothing,
        (a, b) => a.is_none() && b.is_none(),
    };
    match step_below(old, new) {
        Step::Nothing if !same_top => Step::Change,
        step => step,
    }
}

/// The same for the wallpaper without the layers on top.
fn step_below(old: &Show, new: &Show) -> Step {
    let (a, b) = (&old.adjust, &new.adjust);
    let (from, to) = (&old.source, &new.source);
    let other = (&from.path, from.kind, from.maker) != (&to.path, to.kind, to.maker)
        || old.card != new.card
        || (to.kind != Kind::Video && old.memory != new.memory);
    let (reopen, change) = match to.kind {
        Kind::Video => (a.fit != b.fit, false),
        Kind::Scene => (
            a.back != b.back || old.lang != new.lang,
            a.fit != b.fit || a.set != b.set || old.look != new.look,
        ),
        Kind::Web => (
            (&a.back, a.net, old.look.fps, old.look.size)
                != (&b.back, b.net, new.look.fps, new.look.size)
                || (b.back.is_some() && a.fit != b.fit),
            a.set != b.set || old.look.share != new.look.share,
        ),
    };
    match (other || reopen, change) {
        (true, _) => Step::Reopen,
        (_, true) => Step::Change,
        _ => Step::Nothing,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Signal {
    Shown,
    Failed(i32),
    /// Something is wrong in the code of the wallpaper, or None when it was put right.
    Trouble(Option<String>),
}

/// What all displays share.
pub struct Helpers {
    pub web: Web,
    pub live: Live,
}

enum Note {
    Scene(cage::News),
    Web(web::News),
    /// What a page looks like, before it sleeps. None when it does not answer.
    Picture(Option<Vec<u8>>),
}

/// Filled by any thread, emptied after a message.
type Notes = Arc<Mutex<Vec<Note>>>;

fn lock(notes: &Notes) -> MutexGuard<'_, Vec<Note>> {
    notes.lock().unwrap_or_else(PoisonError::into_inner)
}

fn leave(notes: &Notes, notify: usize, token: usize, note: Note) {
    lock(notes).push(note);
    post(notify, token, EV_NOTE, 0);
}

/// A wallpaper that plays, or is about to.
struct Act {
    token: usize,
    show: Show,
    /// Goes onto the screen with the first picture.
    visual: IDCompositionVisual2,
    shown: bool,
    wants: Wants,
    notes: Notes,
    what: What,
}

enum What {
    Video(Worker),
    Scene(Cage, OwnedHandle),
    Web(Sheet),
}

/// A web page. It turns black when it is paused, so a picture of it has to be there before.
struct Sheet {
    page: web::Page,
    inbox: Arc<Inbox>,
    /// The video behind it.
    back: Option<Back>,
    state: State,
    /// It draws. Otherwise it was only just asked to.
    awake: bool,
    /// The answer to the question what it looks like.
    picture: Option<Option<Vec<u8>>>,
    /// Something changed since that question.
    stale: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Awake,
    FallingAsleep,
    Asleep,
    WakingUp,
}

struct Back {
    file: String,
    visual: IDCompositionVisual2,
    worker: Option<Worker>,
    shown: bool,
    at: f64,
    last: Option<Still>,
}

/// The last picture of something that no longer plays.
struct Old {
    token: usize,
    visual: IDCompositionVisual2,
    /// It would turn black without them.
    _page: Option<web::Page>,
    _surface: Option<OwnedHandle>,
}

pub struct Player {
    layer: HWND,
    hwnd: HWND,
    /// None in the one that draws layers on top. Its wallpaper never needs it.
    backdrop: HWND,
    backdrop_after: HWND,
    /// What the backdrop shows. It covers everything but `top`.
    still: Option<Still>,
    /// Draws the layers on top, and the file that they are from.
    top: Option<(PathBuf, Box<Player>)>,
    /// It is a `top` itself.
    over: bool,
    notify: HWND,
    monitor: Monitor,
    helpers: Rc<Helpers>,
    dcomp: IDCompositionDesktopDevice,
    _target: IDCompositionTarget,
    root: IDCompositionVisual2,
    act: Option<Act>,
    /// On the screen until `act` has its first picture, or while it rests.
    old: Option<Old>,
    /// Videos that still have to hand over their last picture.
    closing: Vec<Worker>,
    paused: bool,
    /// `act` ends as soon as its picture can stay without it.
    resting: bool,
    last_position: f64,
    /// The one that the person picked for what is open, if it is in this PC.
    card: Option<Card>,
    /// A video that could not be played behind a page.
    bad_back: Option<String>,
}

impl Drop for Player {
    fn drop(&mut self) {
        if let Some(act) = self.act.take() {
            self.helpers.live.leave(act.token);
        }
        // A page needs its window until it is closed.
        self.old = None;
        self.closing.clear();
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
    // Disabled, or a click on a web page takes the keyboard from the desktop's icons.
    let style = WS_CHILD | WS_CLIPSIBLINGS | WS_DISABLED | v;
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

/// With `over`, one window for what lies on top of a wallpaper. Otherwise the two for a wallpaper.
fn create_windows(layer: HWND, mon: &Monitor, over: bool) -> Result<(HWND, HWND, HWND)> {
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
    let class = w!("NaptopWallpaper");
    let ex = WS_EX_NOREDIRECTIONBITMAP | WS_EX_NOACTIVATE;
    if over {
        // Where the backdrop is, and in front of it. Transparent for painting too, or Windows would
        // leave out of the backdrop what this window covers.
        let (parent, after) = defview.unwrap_or((layer, HWND_TOP));
        let b = map_rect(parent, mon);
        let top = create_child(parent, class, ex | WS_EX_TRANSPARENT, true, b, hi)?;
        let keep = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        // SAFETY: Our own new window.
        let _ = unsafe { SetWindowPos(top, Some(after), 0, 0, 0, 0, keep) };
        return Ok((top, HWND::default(), after));
    }
    let video = create_child(layer, class, ex, true, map_rect(layer, mon), hi)?;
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
    pub fn new(
        layer: HWND,
        monitor: &Monitor,
        notify: HWND,
        helpers: &Rc<Helpers>,
    ) -> Result<Player> {
        Player::make(layer, monitor, notify, helpers, false)
    }

    fn make(
        layer: HWND,
        monitor: &Monitor,
        notify: HWND,
        helpers: &Rc<Helpers>,
        over: bool,
    ) -> Result<Player> {
        let (hwnd, backdrop, backdrop_after) = create_windows(layer, monitor, over)?;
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
            layer,
            hwnd,
            backdrop,
            backdrop_after,
            still: None,
            top: None,
            over,
            notify,
            monitor: monitor.clone(),
            helpers: Rc::clone(helpers),
            dcomp,
            _target,
            root,
            act: None,
            old: None,
            closing: Vec::new(),
            paused: false,
            resting: false,
            last_position: 0.0,
            card: None,
            bad_back: None,
        })
    }

    pub(crate) fn hwnd(&self) -> HWND {
        self.hwnd
    }

    fn set_backdrop(&mut self, still: Still) {
        let after = self.top.as_ref().map_or(self.backdrop_after, |t| t.1.hwnd);
        // SAFETY: Showing the backdrop DIB below the icons, and below the layers on top.
        unsafe {
            SetWindowLongPtrW(self.backdrop, GWLP_USERDATA, still.handle().0 as isize);
            let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW;
            let _ = SetWindowPos(self.backdrop, Some(after), 0, 0, 0, 0, flags);
            let _ = InvalidateRect(Some(self.backdrop), None, false);
            let _ = UpdateWindow(self.backdrop);
            // Only waits, for one picture of the display. What lies below may go after that.
            let _ = DwmFlush();
        }
        self.still = Some(still);
    }

    /// Waits, for two pictures of the display, until what was committed is on it.
    fn wait_for_screen(&self) {
        // SAFETY: Our own device. Both calls only wait.
        unsafe {
            let _ = self.dcomp.WaitForCommitCompletion();
            let _ = DwmFlush();
        }
    }

    fn clear_backdrop(&mut self) {
        if self.still.is_none() {
            return;
        }
        self.wait_for_screen();
        // SAFETY: Hiding the backdrop if still alive and clearing GWLP_USERDATA before the bitmap goes.
        unsafe {
            if IsWindow(Some(self.backdrop)).as_bool() {
                let _ = ShowWindow(self.backdrop, SW_HIDE);
                SetWindowLongPtrW(self.backdrop, GWLP_USERDATA, 0);
            }
        }
        self.still = None;
    }

    /// Plays from this second on. What is on the screen stays until the first picture is there.
    pub fn open(&mut self, show: &Show, at: f64) -> Result<()> {
        self.retire();
        self.card = show.card.as_deref().and_then(cards::find);
        (self.paused, self.resting) = (false, false);
        self.last_position = at.max(0.0);
        let at = self.last_position;

        let token = next_token();
        let notes = Notes::default();
        let visual = self.visual()?;
        let what = match show.source.kind {
            Kind::Video => {
                let file = show.source.main_file().to_string_lossy().into_owned();
                What::Video(self.worker(token, file, show, at)?)
            }
            Kind::Scene => {
                // SAFETY: The new handle gets its owner at once, and `visual` is ours.
                let surface = unsafe {
                    let new = DCompositionCreateSurfaceHandle(ALL_RIGHTS, None)?;
                    let surface = OwnedHandle::from_raw_handle(new.0);
                    visual.SetContent(&self.dcomp.CreateSurfaceFromHandle(new)?)?;
                    surface
                };
                let canvas = Canvas::Surface(HANDLE(surface.as_raw_handle()));
                let (to, notify) = (Arc::clone(&notes), self.notify.0 as usize);
                let tell = move |news| leave(&to, notify, token, Note::Scene(news));
                What::Scene(Cage::start(&self.order(show, at), canvas, tell)?, surface)
            }
            Kind::Web => What::Web(self.sheet(show, at, token, &notes, &visual)?),
        };
        self.act = Some(Act {
            token,
            show: show.clone(),
            visual,
            shown: false,
            wants: Wants {
                mouse: matches!(what, What::Web(_)),
                ..Default::default()
            },
            notes,
            what,
        });
        // The same layers go on at once. Others come with the first picture of their wallpaper.
        if let (Some((file, top)), Some(new)) = (&mut self.top, &show.top)
            && *file == new.source.path
        {
            let went = if top.plays() {
                top.play();
                top.change(new)
            } else {
                top.open(new, top.last_position)
            };
            if went.is_err() {
                self.top = None;
            }
        }
        Ok(())
    }

    /// Puts the layers on top that belong to what is on the screen now. If they fail, the wallpaper
    /// goes on without them.
    fn cover(&mut self) {
        let act = self.act.as_ref().filter(|a| a.shown);
        let Some(new) = act.and_then(|a| a.show.top.clone()) else {
            self.top = None;
            return;
        };
        let file = &new.source.path;
        if self.top.as_ref().is_some_and(|(old, _)| old == file) {
            return;
        }
        self.top = None;
        let open = || -> Result<Player> {
            let (at, to) = (&self.monitor, &self.helpers);
            let mut top = Player::make(self.layer, at, self.notify, to, true)?;
            top.open(&new, 0.0)?;
            if self.paused {
                top.pause();
            }
            Ok(top)
        };
        self.top = open().ok().map(|top| (file.clone(), Box::new(top)));
    }

    fn visual(&self) -> Result<IDCompositionVisual2> {
        // SAFETY: Our own device.
        unsafe { self.dcomp.CreateVisual() }
    }

    /// The card that draws: the one that the person picked, if it is there, or that of the display.
    fn drawer(&self) -> Option<LUID> {
        self.card.as_ref().map(|c| c.luid).or(self.monitor.card)
    }

    fn worker(&self, token: usize, file: String, show: &Show, at: f64) -> Result<Worker> {
        let (card, size, fit) = (self.drawer(), self.monitor.rect.size(), show.adjust.fit);
        Worker::spawn(token, self.notify, card, size, file, fit, at)
    }

    /// The video that the person put behind a wallpaper, if it is still there.
    /// shortcut: waits for a network drive that does not answer, ask on another thread when it matters
    fn back(&self, show: &Show) -> Option<String> {
        let file = show.adjust.back.clone();
        file.filter(|f| self.bad_back.as_ref() != Some(f) && Path::new(f).is_file())
    }

    fn order(&self, show: &Show, at: f64) -> cage::Order {
        cage::Order {
            source: show.source.clone(),
            adjust: Adjust {
                back: self.back(show),
                ..show.adjust.clone()
            },
            over: self.over,
            look: show.look,
            size: self.monitor.rect.size(),
            refresh: self.monitor.refresh,
            at,
            card: self.drawer(),
            memory: show.memory,
            lang: show.lang,
        }
    }

    fn sheet(
        &self,
        show: &Show,
        at: f64,
        token: usize,
        notes: &Notes,
        visual: &IDCompositionVisual2,
    ) -> Result<Sheet> {
        let back = match self.back(show) {
            Some(file) => Some(Back {
                visual: self.visual()?,
                worker: Some(self.worker(next_token(), file.clone(), show, at)?),
                file,
                shown: false,
                at,
                last: None,
            }),
            None => None,
        };
        let front = self.visual()?;
        // SAFETY: All of them are our own. Next to nothing, "above" means below everything else.
        unsafe {
            visual.AddVisual(&front, true, None)?;
            if let Some(b) = &back {
                visual.AddVisual(&b.visual, true, None)?;
            }
        }
        let order = web::Order {
            source: show.source.clone(),
            adjust: show.adjust.clone(),
            fps: show.look.rate(self.monitor.refresh),
            size: self.monitor.rect.size(),
            percent: show.look.size,
            over_video: back.is_some(),
            card: self.card.clone(),
            memory: show.memory,
            share: show.look.share,
        };
        let (to, notify) = (Arc::clone(notes), self.notify.0 as usize);
        let tell = Box::new(move |news| leave(&to, notify, token, Note::Web(news)));
        let page = self
            .helpers
            .web
            .open(order, self.hwnd, &front.cast()?, tell);
        Ok(Sheet {
            page,
            inbox: Arc::default(),
            back,
            state: State::Awake,
            awake: false,
            picture: None,
            stale: false,
        })
    }

    /// Other settings for the wallpaper that is open. Nothing happens while it rests.
    pub fn change(&mut self, show: &Show) -> Result<()> {
        let Some(act) = self.act.as_ref().filter(|_| self.plays()) else {
            return Ok(());
        };
        match step_below(&act.show, show) {
            Step::Nothing => {}
            Step::Reopen => {
                let (at, paused) = (self.position(), self.paused);
                self.open(show, at)?;
                if paused {
                    self.pause();
                }
                return Ok(());
            }
            Step::Change => {
                let order = self.order(show, 0.0);
                match &mut self.act {
                    Some(Act {
                        what: What::Scene(cage, _),
                        ..
                    }) => cage.change(&order),
                    Some(Act {
                        what: What::Web(sheet),
                        ..
                    }) => {
                        // It has to draw for that. `settle` puts it to sleep again.
                        sheet.stale = sheet.state == State::FallingAsleep;
                        if sheet.state == State::Asleep {
                            self.wake_up();
                        }
                        if let Some(What::Web(sheet)) = self.act.as_ref().map(|a| &a.what) {
                            sheet.page.set(&show.adjust, show.look.share);
                        }
                    }
                    _ => {}
                }
            }
        }
        if let Some(act) = &mut self.act {
            act.show = show.clone();
        }
        self.listen();
        match (&mut self.top, &show.top) {
            (Some((file, top)), Some(new)) if *file == new.source.path => {
                if top.change(new).is_err() {
                    self.top = None;
                }
            }
            // `ready` does it for a wallpaper that has no picture yet.
            _ if self.act.as_ref().is_some_and(|a| a.shown) => self.cover(),
            _ => {}
        }
        Ok(())
    }

    /// Shows this `naptop.json` instead of the one on the disk.
    pub fn design(&self, naptop_json: &str) {
        if let Some(What::Scene(cage, _)) = self.act.as_ref().map(|a| &a.what) {
            cage.design(naptop_json);
        }
    }

    /// The same for the layers on top.
    pub fn design_top(&self, naptop_json: &str) {
        if let Some((_, top)) = &self.top {
            top.design(naptop_json);
        }
    }

    pub fn play(&mut self) {
        if let Some((_, top)) = &mut self.top {
            top.play();
        }
        self.paused = false;
        match self.act.as_ref().map(|a| &a.what) {
            Some(What::Video(worker)) => worker.send(CMD_PLAY),
            Some(What::Scene(cage, _)) => cage.play(true),
            _ => {}
        }
        self.listen();
        self.settle();
    }

    /// The picture stands still. A wallpaper without one yet gets its first one.
    pub fn pause(&mut self) {
        if let Some((_, top)) = &mut self.top {
            top.pause();
        }
        self.last_position = self.position();
        self.paused = true;
        match self.act.as_ref().map(|a| &a.what) {
            Some(What::Video(worker)) => worker.send(CMD_PAUSE),
            Some(What::Scene(cage, _)) => cage.play(false),
            _ => {}
        }
        self.listen();
        self.settle();
    }

    /// Ends everything but the picture.
    pub fn close(&mut self) {
        if let Some((_, top)) = &mut self.top {
            top.close();
        }
        self.last_position = self.position();
        (self.paused, self.resting) = (true, true);
        let Some(act) = &self.act else { return };
        if !act.shown {
            return; // `ready` comes back here.
        }
        match &act.what {
            What::Video(_) => {
                let token = act.token;
                if let Some(Act {
                    visual,
                    what: What::Video(worker),
                    ..
                }) = self.act.take()
                {
                    worker.send(CMD_CLOSE);
                    self.closing.push(worker);
                    self.old = Some(Old {
                        token,
                        visual,
                        _page: None,
                        _surface: None,
                    });
                }
            }
            // The surface keeps the last picture.
            // shortcut: a reset of the graphics card loses it, copy it as videos do when that happens
            What::Scene(..) => self.retire(),
            What::Web(_) => self.settle(),
        }
    }

    /// Something is open and does not rest.
    pub fn plays(&self) -> bool {
        self.act.is_some() && !self.resting
    }

    pub fn is_paused(&self) -> bool {
        self.paused
    }

    pub fn position(&self) -> f64 {
        let at = match self.act.as_ref().map(|a| &a.what) {
            Some(What::Video(worker)) => worker.position(),
            Some(What::Scene(cage, _)) => cage.position(),
            Some(What::Web(Sheet { back: Some(b), .. })) => {
                b.worker.as_ref().map_or(b.at, Worker::position)
            }
            _ => self.last_position,
        };
        if at.is_finite() && at >= 0.0 {
            at
        } else {
            self.last_position
        }
    }

    /// Stops what plays. Its last picture stays until there is a new one.
    fn retire(&mut self) {
        let Some(act) = self.act.take() else { return };
        self.helpers.live.leave(act.token);
        if !act.shown {
            return;
        }
        let (mut page, mut surface) = (None, None);
        match act.what {
            What::Video(_) => {}
            What::Scene(_, s) => surface = Some(s),
            // The backdrop has the picture of one that sleeps.
            What::Web(sheet) if sheet.state == State::Asleep => {}
            What::Web(sheet) => page = Some(sheet.page),
        }
        self.old = Some(Old {
            token: act.token,
            visual: act.visual,
            _page: page,
            _surface: surface,
        });
    }

    fn fail(&mut self, code: i32) -> Option<Signal> {
        self.last_position = self.position();
        self.retire();
        Some(Signal::Failed(code))
    }

    /// The first picture is there.
    fn ready(&mut self) -> Option<Signal> {
        let act = self.act.as_mut()?;
        if act.shown {
            return None;
        }
        if let What::Web(sheet) = &act.what
            && !sheet.is_up()
        {
            return None; // It or the video behind it is still missing.
        }
        // SAFETY: Both are our own.
        let done = unsafe {
            let added = self.root.AddVisual(&act.visual, false, None);
            added.and_then(|()| self.dcomp.Commit())
        };
        act.shown = true;
        if let Err(err) = done {
            return self.fail(err.code().0);
        }
        // The new one covers the old one now, as soon as the graphics card has drawn it.
        self.wait_for_screen();
        if let Some(old) = self.old.take() {
            // SAFETY: Both are our own.
            unsafe {
                let _ = self.root.RemoveVisual(&old.visual);
                let _ = self.dcomp.Commit();
            }
        }
        self.clear_backdrop();
        self.listen();
        self.cover();
        if self.resting {
            self.close();
        } else {
            self.settle();
        }
        Some(Signal::Shown)
    }

    /// Sound, mouse and song for the one that plays.
    fn listen(&self) {
        let Some(act) = &self.act else { return };
        let live = &self.helpers.live;
        let way = match &act.what {
            What::Scene(cage, _) => Way::Scene(cage.live()),
            What::Web(sheet) => Way::Web(Arc::clone(&sheet.inbox)),
            What::Video(_) => return,
        };
        if self.paused || !act.shown || act.wants == Wants::default() {
            return live.leave(act.token);
        }
        live.listen(Listener {
            token: act.token,
            wants: act.wants,
            rate: act.show.look.rate(self.monitor.refresh),
            area: self.monitor.rect,
            way,
        });
    }

    fn sheet_mut(&mut self) -> Option<(usize, &mut Sheet)> {
        let act = self.act.as_mut().filter(|a| a.shown)?;
        match &mut act.what {
            What::Web(sheet) => Some((act.token, sheet)),
            _ => None,
        }
    }

    /// Brings a page one step nearer to sleep, or back from it.
    fn settle(&mut self) {
        let (paused, resting) = (self.paused, self.resting);
        let (notify, size) = (self.notify.0 as usize, self.monitor.rect.size());
        let Some((_, sheet)) = self.sheet_mut() else {
            return;
        };
        match sheet.state {
            State::Awake if paused => self.fall_asleep(notify),
            State::Asleep if !paused => self.wake_up(),
            State::Asleep if resting => self.retire(),
            State::WakingUp if sheet.is_up() => {
                sheet.state = State::Awake;
                self.clear_backdrop();
                self.settle();
            }
            State::FallingAsleep if sheet.is_down() => {
                if !paused || sheet.stale {
                    self.wake_up();
                    return self.settle();
                }
                let still = sheet.last_picture(size);
                if let Ok(still) = still {
                    self.set_backdrop(still);
                }
                if let Some((_, sheet)) = self.sheet_mut() {
                    sheet.page.pause();
                    sheet.awake = false;
                    sheet.state = State::Asleep;
                }
                self.settle();
            }
            _ => {}
        }
    }

    fn fall_asleep(&mut self, notify: usize) {
        let Some(act) = &mut self.act else { return };
        let What::Web(sheet) = &mut act.what else {
            return;
        };
        (sheet.state, sheet.stale, sheet.picture) = (State::FallingAsleep, false, None);
        if let Some(b) = &mut sheet.back
            && let Some(worker) = &b.worker
        {
            b.at = worker.position();
            worker.send(CMD_CLOSE);
        }
        let (to, token) = (Arc::clone(&act.notes), act.token);
        let done = move |png| leave(&to, notify, token, Note::Picture(png));
        sheet.page.picture(Box::new(done));
    }

    /// Also when it was only about to sleep.
    fn wake_up(&mut self) {
        let Some(Act {
            show,
            what: What::Web(sheet),
            ..
        }) = &self.act
        else {
            return;
        };
        sheet.page.play();
        let again = sheet.back.as_ref().filter(|b| b.worker.is_none());
        // Without a new thread the wallpaper goes on without its video.
        let worker = again.map(|b| self.worker(next_token(), b.file.clone(), show, b.at).ok());
        if let Some((_, sheet)) = self.sheet_mut() {
            sheet.state = State::WakingUp;
            if let (Some(b), Some(worker)) = (&mut sheet.back, worker) {
                b.shown = worker.is_none();
                b.worker = worker;
            }
        }
    }

    pub fn on_message(&mut self, token: usize, lparam: isize) -> Vec<Signal> {
        // shortcut: layers that failed only come back when the wallpaper is opened the next time, try
        // again after a while when that is noticed
        if let Some((_, top)) = &mut self.top
            && let Some(Signal::Failed(_)) = top.on_message(token, lparam).last()
        {
            self.top = None;
        }
        let raw = lparam as u64;
        let (event, code) = ((raw & 0xFFFF_FFFF) as u32, (raw >> 32) as u32 as i32);
        if let Some(i) = self.closing.iter().position(|w| w.token == token) {
            if event == EV_CLOSED || event == EV_FAILED {
                let worker = self.closing.swap_remove(i);
                self.closed(&worker);
            }
            return Vec::new();
        }
        let Some(act) = &mut self.act else {
            return Vec::new();
        };
        if act.token != token {
            return self.on_back(token, event).into_iter().collect();
        }
        match (event, &mut act.what) {
            (EV_NOTE, _) => {
                let notes = std::mem::take(&mut *lock(&act.notes));
                let mut signals = Vec::new();
                for note in notes {
                    // One of them can be the end of it.
                    if self.act.as_ref().is_some_and(|a| a.token == token) {
                        signals.extend(self.hear(note));
                    }
                }
                return signals;
            }
            (EV_LIVE, What::Web(sheet)) => {
                let news = sheet.inbox.take();
                if let Some(levels) = &news.levels {
                    sheet.page.sound(levels);
                }
                if let Some((x, y, down)) = news.mouse {
                    sheet.page.mouse(x, y, down);
                }
                None
            }
            (EV_SONG, what) => {
                if let Some(song) = self.helpers.live.song() {
                    match what {
                        What::Scene(cage, _) => cage.song(&song),
                        What::Web(sheet) => sheet.page.song(&song),
                        What::Video(_) => {}
                    }
                }
                None
            }
            (EV_SHOWN, What::Video(worker)) => {
                let Some(picture) = worker.take_swapchain() else {
                    return Vec::new();
                };
                // SAFETY: Our own visual, which is not on the screen yet.
                match unsafe { act.visual.SetContent(&picture) } {
                    Ok(()) => self.ready(),
                    Err(err) => self.fail(err.code().0),
                }
            }
            // The worker has ended. Its last frame stays on screen until the next open or drop.
            (EV_FAILED, What::Video(_)) => self.fail(code),
            _ => None,
        }
        .into_iter()
        .collect()
    }

    /// A video that rests has handed over its last picture.
    fn closed(&mut self, worker: &Worker) {
        if self.old.as_ref().is_none_or(|o| o.token != worker.token) {
            return; // Something else is on the screen by now.
        }
        if let Some(still) = worker.take_still() {
            // Unbind swap chain only after the backdrop is visible so GPU memory frees cleanly.
            self.set_backdrop(still);
            if let Some(old) = self.old.take() {
                // SAFETY: Both are our own.
                unsafe {
                    let _ = self.root.RemoveVisual(&old.visual);
                    let _ = self.dcomp.Commit();
                }
            }
        }
    }

    /// News of the video behind a page.
    fn on_back(&mut self, token: usize, event: u32) -> Option<Signal> {
        let act = self.act.as_mut()?;
        let What::Web(sheet) = &mut act.what else {
            return None;
        };
        let falling = sheet.state == State::FallingAsleep;
        let is_it = |b: &&mut Back| b.worker.as_ref().is_some_and(|w| w.token == token);
        let back = sheet.back.as_mut().filter(is_it)?;
        match event {
            EV_SHOWN => {
                let picture = back.worker.as_ref()?.take_swapchain()?;
                // SAFETY: Both are our own.
                let shown = unsafe {
                    let set = back.visual.SetContent(&picture);
                    set.and_then(|()| self.dcomp.Commit())
                };
                back.shown = shown.is_ok();
            }
            EV_CLOSED => back.last = back.worker.take()?.take_still(),
            EV_FAILED if falling => back.worker = None,
            EV_FAILED => {
                // As if there was none.
                self.bad_back = Some(back.file.clone());
                let show = act.show.clone();
                let (paused, resting) = (self.paused, self.resting);
                if let Err(err) = self.open(&show, 0.0) {
                    return self.fail(err.code().0);
                }
                if paused {
                    self.pause();
                }
                if resting {
                    self.close();
                }
                return None;
            }
            _ => return None,
        }
        self.go_on()
    }

    /// A part of a page is there or gone.
    fn go_on(&mut self) -> Option<Signal> {
        if self.act.as_ref()?.shown {
            self.settle();
            return None;
        }
        self.ready()
    }

    fn hear(&mut self, note: Note) -> Option<Signal> {
        let act = self.act.as_mut()?;
        match (note, &mut act.what) {
            (Note::Scene(cage::News::Shown), _) => return self.ready(),
            (Note::Scene(cage::News::Failed(code)), _)
            | (Note::Web(web::News::Failed(code)), _) => {
                return self.fail(code);
            }
            (Note::Scene(cage::News::Gone), _) => {
                return self.fail(ERROR_PROCESS_ABORTED.to_hresult().0);
            }
            (Note::Scene(cage::News::Wants(wants)), _) => {
                act.wants = wants;
                self.listen();
            }
            (Note::Web(web::News::Wants { sound, song }), _) => {
                (act.wants.sound, act.wants.song) = (sound, song);
                self.listen();
            }
            (Note::Scene(cage::News::Trouble(t)), _) => {
                return Some(Signal::Trouble(Some(t.to_string())));
            }
            (Note::Web(web::News::Trouble(text)), _) => return Some(Signal::Trouble(Some(text))),
            (Note::Scene(cage::News::Fixed), _) => return Some(Signal::Trouble(None)),
            (Note::Web(web::News::Shown | web::News::Awake), What::Web(sheet)) => {
                sheet.awake = true;
                return self.go_on();
            }
            (Note::Picture(png), What::Web(sheet)) => {
                sheet.picture = Some(png);
                self.settle();
            }
            _ => {}
        }
        None
    }
}

impl Sheet {
    /// The page draws, and the video behind it too.
    fn is_up(&self) -> bool {
        self.awake && self.back.as_ref().is_none_or(|b| b.shown)
    }

    /// Everything for the last picture is there.
    fn is_down(&self) -> bool {
        self.picture.is_some() && self.back.as_ref().is_none_or(|b| b.worker.is_none())
    }

    /// The page on top of its video. Black where neither has anything.
    fn last_picture(&mut self, size: (u32, u32)) -> Result<Still> {
        let mut still = match self.back.as_mut().and_then(|b| b.last.take()) {
            Some(still) => still,
            None => Still::new(size)?,
        };
        if let Some(png) = self.picture.take().flatten() {
            still.cover(&png)?;
        }
        Ok(still)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coverage::Rect;
    use crate::look::Fit;
    use crate::look::Level;
    use crate::source;
    use crate::video::LIVE_WORKERS;
    use serde_json::json;
    use std::path::PathBuf;
    use std::time::{Duration, Instant};
    use windows::Win32::Graphics::Dwm::*;
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};

    fn sample() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/samples/Cảnh biển #1 100%.mp4")
    }

    fn show(file: &Path) -> Show {
        let source = source::open(file, Lang::En).unwrap();
        Show::new(source, Adjust::default(), &General::default(), Lang::En)
    }

    fn helpers(notify: HWND) -> Rc<Helpers> {
        let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/test-web-it/player");
        Rc::new(Helpers {
            web: Web::new(data),
            live: Live::new(notify),
        })
    }

    /// Writes a wallpaper of its own for a test.
    fn made(name: &str, file: &str, text: &str) -> Show {
        let parts = ["target", "test-files", "player", name];
        let folder: PathBuf = [env!("CARGO_MANIFEST_DIR")]
            .into_iter()
            .chain(parts)
            .collect();
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(file), text).unwrap();
        show(&folder.join(file))
    }

    #[test]
    fn opens_again_only_when_there_is_no_other_way() {
        let changed = |from: &Show, how: &dyn Fn(&mut Show)| {
            let mut to = from.clone();
            how(&mut to);
            step(from, &to)
        };
        let set = |s: &mut Show| drop(s.adjust.set.insert("speed".into(), json!(2)));
        let fit = |s: &mut Show| s.adjust.fit = Fit::Contain;
        let look = |s: &mut Show| s.look = Level::Nice.look(s.look);
        let back = |s: &mut Show| s.adjust.back = Some("D:\\sea.mp4".into());
        let net = |s: &mut Show| s.adjust.net = true;
        let lang = |s: &mut Show| s.lang = Lang::Vi;
        let name = |s: &mut Show| s.source.path = "D:\\other.mp4".into();
        let card = |s: &mut Show| s.card = Some("10de-2d98".into());
        let memory = |s: &mut Show| s.memory = 512;
        let share = |s: &mut Show| s.look.share = 30;
        let layers = made(
            "step",
            "naptop.json",
            r#"{"naptop":1,"title":"","layers":[]}"#,
        );
        let top = |s: &mut Show| s.top = Some(Box::new(layers.clone()));
        let hows: [&dyn Fn(&mut Show); 12] = [
            &|_| {},
            &set,
            &fit,
            &look,
            &back,
            &net,
            &lang,
            &name,
            &card,
            &memory,
            &share,
            &top,
        ];
        let steps = |from: &Show| hows.map(|how| changed(from, how));

        use Step::{Change, Nothing, Reopen};
        let video = steps(&made("step", "sea.mp4", ""));
        let same = [
            Nothing, Nothing, Reopen, Nothing, Nothing, Nothing, Nothing, Reopen, Reopen, Nothing,
            Nothing, Change,
        ];
        assert_eq!(video, same);
        let mut page = made("step", "index.html", "");
        page.source.kind = Kind::Scene;
        let scene = [
            Nothing, Change, Change, Change, Reopen, Nothing, Reopen, Reopen, Reopen, Reopen,
            Change, Change,
        ];
        assert_eq!(steps(&page), scene);
        page.source.kind = Kind::Web;
        let web = [
            Nothing, Change, Nothing, Reopen, Reopen, Reopen, Nothing, Reopen, Reopen, Reopen,
            Change, Change,
        ];
        assert_eq!(steps(&page), web);
        // The video behind a page has to cover the display in another way.
        back(&mut page);
        assert_eq!(changed(&page, &fit), Reopen);
        // Nothing of the wallpaper, but something of the layers on top of it.
        top(&mut page);
        let finer = |s: &mut Show| look(s.top.as_mut().unwrap());
        assert_eq!(
            (changed(&page, &top), changed(&page, &finer)),
            (Nothing, Change)
        );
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
                let news = pl.on_message(msg.wParam.0, msg.lParam.0);
                got = got.or(news.into_iter().next());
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

    /// Stands in for the WorkerW of Windows 10: a plain window with no SHELLDLL_DefView beside it.
    struct Desk {
        /// Gets the messages of the player.
        window: TestWindow,
        monitor: Monitor,
        player: Option<Player>,
        helpers: Rc<Helpers>,
        /// Something of the wallpaper has to be there all the time from now on.
        watched: bool,
        /// And red layers on its right half.
        covered: bool,
    }

    /// Its colour stands in for the picture Windows draws there. Blue, green and red.
    const PICTURE: [u8; 3] = [20, 60, 120];
    const RED: [u8; 3] = [60, 60, 200];
    const GREEN: [u8; 3] = [60, 200, 60];

    fn share(px: &[[u8; 4]], color: [u8; 3]) -> f64 {
        let is = |p: &&[u8; 4]| (0..3).all(|c| p[c].abs_diff(color[c]) < 8);
        px.iter().filter(is).count() as f64 / px.len() as f64
    }

    impl Desk {
        fn new() -> Desk {
            let mut desk = Desk::without_player();
            let (layer, helpers) = (desk.window.0, desk.helpers.clone());
            desk.player = Some(Player::new(layer, &desk.monitor, layer, &helpers).unwrap());
            desk
        }

        fn without_player() -> Desk {
            // On the last display, which is seldom the one a person is using.
            let display = crate::desktop::monitors().pop().unwrap();
            let (x, y) = (display.rect.left + 40, display.rect.top + 40);
            let rect = Rect::new(x, y, x + 320, y + 200);
            // SAFETY: Making a small window that stays on top for the length of this test. Pages and
            // pictures need COM on this thread.
            let layer = unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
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
            let monitor = Monitor {
                rect,
                work: rect,
                ..display
            };
            let mut desk = Desk {
                helpers: helpers(layer.0),
                window: layer,
                monitor,
                player: None,
                watched: false,
                covered: false,
            };
            desk.rest(Duration::from_millis(150));
            assert!(share(&desk.look(), PICTURE) > 0.95, "test window hidden");
            desk
        }

        /// A place on the real desktop. The window shows it as it is, also when others cover it.
        fn behind_the_icons() -> Desk {
            let mut desk = Desk::without_player();
            let layer = crate::desktop::icon_layer().unwrap();
            let r = crate::desktop::monitors().pop().unwrap().rect;
            let (x, y) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
            let place = Rect::new(x, y, x + 320, y + 200);
            // SAFETY: Only asks Windows to show one window in another, until ours is gone.
            unsafe {
                let desktop = FindWindowW(w!("Progman"), None).unwrap();
                let mut all = RECT::default();
                GetWindowRect(desktop, &mut all).unwrap();
                let to = RECT {
                    right: 320,
                    bottom: 200,
                    ..Default::default()
                };
                let about = DWM_THUMBNAIL_PROPERTIES {
                    dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_RECTSOURCE | DWM_TNP_VISIBLE,
                    rcDestination: to,
                    rcSource: RECT {
                        left: x - all.left,
                        top: y - all.top,
                        right: x - all.left + 320,
                        bottom: y - all.top + 200,
                    },
                    fVisible: true.into(),
                    ..Default::default()
                };
                let picture = DwmRegisterThumbnail(desk.window.0, desktop).unwrap();
                DwmUpdateThumbnailProperties(picture, &about).unwrap();
            }
            let monitor = Monitor {
                rect: place,
                work: place,
                ..desk.monitor.clone()
            };
            let (to, helpers) = (desk.window.0, desk.helpers.clone());
            desk.player = Some(Player::new(layer, &monitor, to, &helpers).unwrap());
            desk
        }

        fn look(&self) -> Vec<[u8; 4]> {
            let px = screenshot(self.monitor.rect);
            if self.watched {
                for color in [PICTURE, [0; 3]] {
                    let share = share(&px, color);
                    assert!(share < 0.02, "{share} of the screen shows {color:?}");
                }
            }
            if self.covered {
                let red = share(&px, RED);
                assert!((0.48..0.52).contains(&red), "{red} of the screen is red");
            }
            px
        }

        fn p(&mut self) -> &mut Player {
            self.player.as_mut().unwrap()
        }

        /// Waits for this, looking at the screen all the time.
        fn until(&mut self, what: &str, done: &dyn Fn(&Player, Option<&Signal>) -> bool) {
            let began = Instant::now();
            loop {
                let got = pump(&mut self.player);
                assert!(!matches!(got, Some(Signal::Failed(_))), "{what}: {got:?}");
                self.look();
                if done(self.p(), got.as_ref()) {
                    break;
                }
                assert!(began.elapsed() < Duration::from_secs(12), "{what}");
                std::thread::sleep(Duration::from_millis(2));
            }
            eprintln!("{what}: {:?}", began.elapsed());
            // A few frames for the desktop to be composed again.
            self.rest(Duration::from_millis(150));
        }

        fn rest(&mut self, time: Duration) {
            let end = Instant::now() + time;
            while Instant::now() < end {
                pump(&mut self.player);
                self.look();
                std::thread::sleep(Duration::from_millis(2));
            }
        }

        fn open(&mut self, what: &str, show: &Show) {
            self.p().open(show, 0.0).unwrap();
            self.until(what, &|_, got| got == Some(&Signal::Shown));
        }
    }

    #[test]
    #[ignore = "needs a desktop"]
    fn last_frame_stays_on_older_windows() {
        let mut desk = Desk::new();
        desk.open("video", &show(&sample()));
        assert!(share(&desk.look(), PICTURE) < 0.01, "video not visible");

        desk.p().pause();
        desk.rest(Duration::from_millis(150));
        let paused = desk.look();
        desk.p().close();
        desk.until("rest", &|p, _| p.old.is_none());
        let resting = desk.look();
        assert!(share(&resting, PICTURE) < 0.01, "last frame not visible");
        let sum: u64 = paused
            .iter()
            .zip(&resting)
            .map(|(a, b)| (0..3).map(|c| u64::from(a[c].abs_diff(b[c]))).sum::<u64>())
            .sum();
        let mean = sum as f64 / (paused.len() * 3) as f64;
        eprintln!("mean difference between paused and resting: {mean:.2}");
        assert!(mean < 4.0, "resting shows another picture: {mean:.2}");
    }

    #[test]
    #[ignore = "needs a desktop"]
    fn all_kinds_play_rest_and_follow_each_other_without_a_flash() {
        let layers = |color| {
            let layer = json!({ "name": "a", "type": "color", "color": color });
            json!({ "naptop": 1, "title": "t", "layers": [layer] }).to_string()
        };
        let scene = made("scene", "naptop.json", &layers("#C83C3C"));
        let html = "<body style='background:#3CC83C'>";
        let page = made("page", "index.html", html);
        let half =
            "<body style='margin:0'><div style='width:50vw;height:100vh;background:#3CC83C'>";
        let mut over = made("over", "index.html", half);
        over.adjust.back = Some(sample().to_string_lossy().into());
        let bad = made("bad", "video.mp4", "no video");
        let video = show(&sample());
        for card in cards::tests::each() {
            let mut all = [&scene, &page, &over, &video].map(Clone::clone);
            for show in &mut all {
                show.card = card.as_ref().map(|c| c.id.clone());
            }
            plays_rests_and_follows(all, &bad);
        }
    }

    /// A wallpaper with one colour on one half of it.
    fn half(name: &str, x: u32, color: &str) -> Show {
        let layer = json!({ "name": "a", "type": "color", "color": color, "width": 50, "x": x });
        let all = json!({ "naptop": 1, "title": "t", "layers": [layer] });
        made(name, "naptop.json", &all.to_string())
    }

    /// The layers on top are on the screen.
    fn is_covered(p: &Player, _: Option<&Signal>) -> bool {
        let act = p.top.as_ref().and_then(|(_, t)| t.act.as_ref());
        act.is_some_and(|a| a.shown)
    }

    #[test]
    #[ignore = "needs a desktop with icons"]
    fn layers_on_top_are_behind_the_icons_too() {
        let page = "<body style='background:#3CC83C'>";
        let mut show = made("below-icons", "index.html", page);
        show.top = Some(Box::new(half("top-icons", 75, "#C83C3C")));
        let mut desk = Desk::behind_the_icons();
        let both = |desk: &Desk, when: &str| {
            let px = desk.look();
            let (red, green) = (share(&px, RED), share(&px, GREEN));
            assert!(red > 0.4 && green > 0.4, "{when}: {red} red, {green} green");
        };
        desk.open("a page", &show);
        desk.until("its layers", &is_covered);
        // Naptop itself may be running, with a picture of its own in front of this page.
        assert!(share(&desk.look(), RED) > 0.4);
        desk.p().pause();
        desk.rest(Duration::from_secs(1));
        assert!(desk.p().still.is_some());
        both(&desk, "asleep");
        desk.p().close();
        desk.rest(Duration::from_millis(500));
        both(&desk, "resting");
        let old = desk.p().hwnd;
        // SAFETY: Only asks what is above another window.
        let above = |w: HWND| unsafe { GetWindow(w, GW_HWNDPREV) }.unwrap_or_default();
        let (top, backdrop) = (desk.p().top.as_ref().unwrap().1.hwnd, desk.p().backdrop);
        assert_eq!((above(backdrop), old == top), (top, false));
    }

    #[test]
    #[ignore = "needs a desktop"]
    fn layers_on_top_of_a_wallpaper_come_rest_and_go_with_it() {
        let top = half("top", 75, "#C83C3C");
        let text = |show: Show| std::fs::read_to_string(show.source.main_file()).unwrap();
        let green = [
            half("green-left", 25, "#3CC83C"),
            half("green-right", 75, "#3CC83C"),
        ]
        .map(text);
        let scene = r##"{ "naptop": 1, "title": "t", "layers": [
            { "name": "a", "type": "color", "color": "#3CC83C" }] }"##;
        let page = "<body style='background:#3CC83C'>";
        let all = [
            made("below-scene", "naptop.json", scene),
            made("below-page", "index.html", page),
            show(&sample()),
        ];
        let rests = |p: &Player, _: Option<&Signal>| {
            let done = |p: &Player| p.act.is_none() && p.closing.is_empty();
            done(p) && p.top.as_ref().is_some_and(|(_, t)| done(t))
        };
        let mut desk = Desk::new();
        for bare in all {
            let half = |desk: &Desk| {
                let green = share(&desk.look(), GREEN);
                let video = bare.source.kind == Kind::Video;
                assert!(video || (0.48..0.52).contains(&green), "{green} is green");
            };
            let mut both = bare.clone();
            both.top = Some(Box::new(top.clone()));
            desk.covered = false;
            desk.open("a wallpaper with layers", &both);
            desk.until("its layers", &is_covered);
            (desk.watched, desk.covered) = (true, true);
            half(&desk);
            desk.p().pause();
            desk.rest(Duration::from_millis(500));
            half(&desk);
            desk.p().close();
            desk.until("both rest", &rests);
            desk.rest(Duration::from_millis(300));
            half(&desk);
            desk.open("both again", &both);
            desk.until("both are back", &is_covered);
            half(&desk);
            // A new way to cover the display opens the wallpaper again, and the layers stay.
            let token = |p: &Player| p.top.as_ref().unwrap().1.act.as_ref().unwrap().token;
            let before = token(desk.p());
            both.adjust.fit = Fit::Stretch;
            both.adjust.back = Some(sample().to_string_lossy().into());
            desk.p().change(&both).unwrap();
            desk.rest(Duration::from_secs(1));
            assert_eq!(token(desk.p()), before);

            desk.covered = false;
            desk.p().design_top(&green[0]);
            desk.rest(Duration::from_millis(500));
            assert!(share(&desk.look(), RED) < 0.01);
            desk.p().design_top(&green[1]);
            both.top = None;
            desk.p().change(&both).unwrap();
            assert!(desk.p().top.is_none());
            both.top = Some(Box::new(top.clone()));
            desk.p().change(&both).unwrap();
            desk.until("layers on what plays already", &is_covered);
            assert!((0.48..0.52).contains(&share(&desk.look(), RED)));
            desk.open("without layers", &bare);
            assert!(desk.p().top.is_none());
            assert!(share(&desk.look(), RED) < 0.01);
        }
    }

    fn plays_rests_and_follows([scene, page, mut over, video]: [Show; 4], bad: &Show) {
        let sleeps = |p: &Player, _: Option<&Signal>| {
            let sheet = p.act.as_ref().map(|a| &a.what);
            matches!(sheet, Some(What::Web(s)) if s.state == State::Asleep)
        };
        let awake = |p: &Player, _: Option<&Signal>| {
            let sheet = p.act.as_ref().map(|a| &a.what);
            matches!(sheet, Some(What::Web(s)) if s.state == State::Awake)
        };
        let rests = |p: &Player, _: Option<&Signal>| p.act.is_none() && p.closing.is_empty();

        let mut desk = Desk::new();
        desk.open("video", &video);
        desk.watched = true;

        desk.open("scene", &scene);
        assert!(share(&desk.look(), RED) > 0.99);
        desk.p().pause();
        desk.rest(Duration::from_millis(300));
        let mut other = scene.clone();
        other.look.size = 50;
        desk.p().change(&other).unwrap();
        desk.rest(Duration::from_millis(300));
        desk.p().close();
        desk.until("scene rests", &rests);
        desk.rest(Duration::from_millis(500));
        assert!(share(&desk.look(), RED) > 0.99);
        desk.open("scene again", &scene);
        assert!(share(&desk.look(), RED) > 0.99);

        desk.open("page", &page);
        assert!(share(&desk.look(), GREEN) > 0.99);
        desk.p().pause();
        desk.until("page sleeps", &sleeps);
        assert!(share(&desk.look(), GREEN) > 0.99);
        desk.p().play();
        desk.until("page wakes up", &awake);
        assert!(share(&desk.look(), GREEN) > 0.99);
        // Paused again while it still wakes up, and played while it falls asleep.
        desk.p().pause();
        desk.rest(Duration::from_millis(20));
        desk.p().play();
        desk.rest(Duration::from_millis(5));
        desk.p().pause();
        desk.until("page sleeps after all", &sleeps);
        assert!(share(&desk.look(), GREEN) > 0.99);
        desk.p().close();
        desk.until("page rests", &rests);
        assert!(share(&desk.look(), GREEN) > 0.99);

        desk.open("page over a video", &over);
        let green = share(&desk.look(), GREEN);
        assert!((0.48..0.52).contains(&green), "{green}");
        desk.p().pause();
        desk.until("both sleep", &sleeps);
        let green = share(&desk.look(), GREEN);
        assert!((0.48..0.52).contains(&green), "{green}");
        desk.p().play();
        desk.until("both wake up", &awake);
        desk.p().close();
        desk.until("both rest", &rests);
        let green = share(&desk.look(), GREEN);
        assert!((0.48..0.52).contains(&green), "{green}");

        // A video that cannot be played counts as none.
        over.adjust.back = Some(bad.source.path.to_string_lossy().into());
        desk.watched = false;
        desk.open("page without its video", &over);
        assert!(desk.p().bad_back.is_some());
        desk.open("video again", &video);
        desk.watched = true;
        desk.rest(Duration::from_millis(300));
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
        let video = show(&sample());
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
            refresh: 60,
            card: None,
        };
        let helpers = helpers(notify);
        let handles = || -> u32 {
            let mut n = 0u32;
            // SAFETY: Querying process handle count.
            unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut n).unwrap() };
            n
        };

        // Warm up DComp/DXGI/MF process pools once before recording baseline handles.
        {
            let mut p = Some(Player::new(parent, &mon, notify, &helpers).unwrap());
            p.as_mut().unwrap().open(&video, 0.0).unwrap();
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
            let mut p = Some(Player::new(parent, &mon, notify, &helpers).unwrap());
            p.as_mut().unwrap().open(&video, (i % 5) as f64).unwrap();
            if i % 3 == 0 {
                p.as_mut().unwrap().close();
                p.as_mut().unwrap().open(&video, 0.0).unwrap();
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
