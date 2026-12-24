//! Plays effect wallpapers in a locked process of their own, because they can come from a stranger.
//! That process cannot open anything. It asks for each file by its name, and gets a handle that can
//! only read. Both sides write lines of JSON to each other, each with one key that says what it is.
#![allow(unsafe_code)]

use crate::library::{self, is_remote};
use crate::limits::{Cards, TOO_MUCH};
use crate::look::{Adjust, Look};
use crate::scene::files::{Ask, from_folders, plain};
use crate::scene::native::{self, Design};
use crate::scene::run::{LIVE, PICTURES, Task};
use crate::scene::{Trouble, Wants};
use crate::shared::Shared;
use crate::song::Song;
use crate::source::{Control, Maker, Problem, Source};
use crate::text::Lang;
use serde_json::{Value, json};
use std::cell::Cell;
use std::collections::HashSet;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::*};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{
    DUPLICATE_HANDLE_OPTIONS, DUPLICATE_SAME_ACCESS, DuplicateHandle, E_OUTOFMEMORY,
    ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND, ERROR_NOT_SUPPORTED, HANDLE, HANDLE_FLAG_INHERIT,
    INVALID_HANDLE_VALUE, LUID, SetHandleInformation, WAIT_TIMEOUT,
};
use windows::Win32::Security::Isolation::{
    CreateAppContainerProfile, DeleteAppContainerProfile, DeriveAppContainerSidFromAppContainerName,
};
use windows::Win32::Security::{
    CreateRestrictedToken, DISABLE_MAX_PRIVILEGE, FreeSid, PSID, SECURITY_CAPABILITIES,
    TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE, TOKEN_QUERY,
};
use windows::Win32::Storage::FileSystem::{FILE_READ_ATTRIBUTES, FILE_READ_DATA, SYNCHRONIZE};
use windows::Win32::System::IO::{CreateIoCompletionPort, GetQueuedCompletionStatus};
use windows::Win32::System::JobObjects::*;
use windows::Win32::System::Memory::{FILE_MAP_READ, FILE_MAP_WRITE};
use windows::Win32::System::Pipes::{CreatePipe, PIPE_NOWAIT, SetNamedPipeHandleState};
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::Win32::System::SystemServices::JOB_OBJECT_MSG_PROCESS_MEMORY_LIMIT;
use windows::Win32::System::Threading::*;
use windows_core::{Error, HSTRING, PCWSTR, PWSTR, Result, w};

/// What Windows calls the box that the process is locked in.
const PROFILE: PCWSTR = if cfg!(test) {
    w!("Naptop.Test")
} else {
    w!("Naptop.Wallpaper")
};
/// How this program is told that it is the locked process.
const LOCKED: &str = if cfg!(test) {
    "--exact cage::tests::child --ignored --nocapture"
} else {
    "--scene"
};
/// The most memory that it can use, in megabytes, when nobody says anything else.
const MOST_MEMORY: u32 = 1024;
/// How much can wait in a pipe. The locked process always reads at once.
const PIPE_ROOM: u32 = 1 << 20;
const LONGEST_LINE: u64 = 1 << 20;
/// Far more than any wallpaper has to say in a second.
const MOST_LINES: u32 = 5000;
/// Seconds without a word after which it counts as hanging, at the start and later.
const LONGEST_START: u32 = 20;
const LONGEST_SILENCE: u32 = 5;
const LONGEST_TRY: Duration = Duration::from_secs(10);

/// How to play a wallpaper.
#[derive(Clone, Debug)]
pub struct Order {
    pub source: Source,
    pub adjust: Adjust,
    /// Lies on top of another wallpaper, which shines through. Then `adjust.back` is only a picture of
    /// that one, for a preview.
    pub over: bool,
    pub look: Look,
    /// Of the display, or of the picture for `Canvas::Memory`.
    pub size: (u32, u32),
    /// How often the display refreshes in a second.
    pub refresh: u32,
    /// Where to start, in seconds.
    pub at: f64,
    /// The graphics card that draws it.
    pub card: Option<LUID>,
    /// The most megabytes that it may take, or 0 for the usual limit.
    pub memory: u32,
    pub lang: Lang,
}

/// What the wallpaper is drawn on.
pub enum Canvas {
    /// One made by DCompositionCreateSurfaceHandle. Windows shows it.
    Surface(HANDLE),
    /// Only memory, for `picture`.
    Memory,
}

#[derive(Clone, Debug, PartialEq)]
pub enum News {
    /// The first picture is there.
    Shown,
    /// It cannot play, or stopped playing. An HRESULT.
    Failed(i32),
    Wants(Wants),
    /// The card was too slow, so it draws with this per cent of the display's size from now on.
    Size(u32),
    /// Something is wrong in a file that a person wrote. What played before goes on.
    Trouble(Trouble),
    /// After troubles: everything was read again and nothing is wrong now.
    Fixed,
    /// Where each layer of a wallpaper made in Naptop lies, in per cent of the picture: its middle,
    /// its width and height, and how far it is turned in degrees. Only for `Canvas::Memory`, whenever
    /// something of it changed.
    Boxes(Vec<(String, [f32; 5])>),
    /// The process ended by itself, or was closed because it hung.
    Gone,
}

/// A picture without alpha, rows from the top.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub size: (u32, u32),
    /// Four bytes for each pixel, the last one is always 255.
    pub bgra: Vec<u8>,
}

/// Sound and mouse. The locked process can only read them.
pub struct Page(Shared);

impl Page {
    /// `levels`: 64 numbers for the left side and 64 for the right, 0 to 1.
    /// `mouse`: 0 to 1 from the top left corner, and whether its button is down. None leaves the last
    /// ones.
    pub fn write(&self, levels: Option<&[f32; 128]>, mouse: Option<([f32; 2], bool)>) {
        let all = self.0.numbers();
        for (i, x) in levels.into_iter().flatten().enumerate() {
            all[i].store(x.to_bits(), Relaxed);
        }
        if let Some(([x, y], down)) = mouse {
            all[128].store(x.to_bits(), Relaxed);
            all[129].store(y.to_bits(), Relaxed);
            all[130].store(down.into(), Relaxed);
        }
    }
}

type Tell = dyn Fn(News) + Send + Sync;

/// A wallpaper that plays. Ends when this is dropped.
pub struct Cage {
    inner: Arc<Inner>,
    live: Arc<Page>,
    size: (u32, u32),
    /// For `Canvas::Memory`: the last two pictures, and the number of the last one that was taken.
    pictures: Option<(Shared, Cell<u32>)>,
}

struct Inner {
    job: OwnedHandle,
    /// Where Windows says what happens to the job.
    port: OwnedHandle,
    process: OwnedHandle,
    to: Mutex<File>,
    /// Files outside of the wallpaper's folders that the person picked for it.
    picks: Mutex<HashSet<String>>,
    /// The wallpaper lies in Naptop's own folder.
    at_home: bool,
    /// A person set how much memory it may have.
    limited: bool,
    /// Nobody wants to hear from it any more.
    over: AtomicBool,
    playing: AtomicBool,
    shown: AtomicBool,
    /// The most of the graphics card's time in per cent, or 0 for all of it.
    share: AtomicU32,
    /// Counts what it said.
    heard: AtomicU32,
    /// How many seconds it has played.
    at: AtomicU64,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn raw(h: &OwnedHandle) -> HANDLE {
    HANDLE(h.as_raw_handle())
}

/// # Safety
/// The handle must be open and have no other owner.
unsafe fn own(h: HANDLE) -> OwnedHandle {
    // SAFETY: Promised by the caller.
    unsafe { OwnedHandle::from_raw_handle(h.0) }
}

/// Copies a handle into another process, with these rights only. None copies its rights too.
fn give(process: &OwnedHandle, h: HANDLE, rights: Option<u32>) -> Result<isize> {
    let how = match rights {
        Some(_) => DUPLICATE_HANDLE_OPTIONS(0),
        None => DUPLICATE_SAME_ACCESS,
    };
    let mut there = HANDLE::default();
    // SAFETY: Both processes are open, and the result is a local.
    unsafe {
        let (me, rights) = (GetCurrentProcess(), rights.unwrap_or(0));
        DuplicateHandle(me, h, raw(process), &mut there, rights, false, how)?;
    }
    Ok(there.0 as isize)
}

/// Both ends, first the one to read from.
fn pipe() -> Result<(OwnedHandle, OwnedHandle)> {
    let (mut read, mut write) = Default::default();
    // SAFETY: Both results are locals and get their owners at once.
    unsafe {
        CreatePipe(&mut read, &mut write, None, PIPE_ROOM)?;
        Ok((own(read), own(write)))
    }
}

struct Sid(PSID);

impl Drop for Sid {
    fn drop(&mut self) {
        // SAFETY: Both calls that make one say that FreeSid frees it.
        unsafe { FreeSid(self.0) };
    }
}

fn profile() -> Result<Sid> {
    let mut tries = 0;
    loop {
        // SAFETY: Fixed names, and the result gets its owner at once.
        let made = unsafe { CreateAppContainerProfile(PROFILE, PROFILE, PROFILE, None) };
        match made {
            Ok(sid) => return Ok(Sid(sid)),
            Err(e) if e.code() == ERROR_ALREADY_EXISTS.to_hresult() => {
                // SAFETY: As above.
                let sid = unsafe { DeriveAppContainerSidFromAppContainerName(PROFILE)? };
                return Ok(Sid(sid));
            }
            // Fails without a real reason when another process makes it at the same moment.
            Err(_) if tries < 20 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => return Err(e),
        }
    }
}

/// Forgets the box that the locked processes run in. For the uninstaller.
pub fn remove_profile() {
    // SAFETY: A fixed name.
    let _ = unsafe { DeleteAppContainerProfile(PROFILE) };
}

/// What a new process gets besides its command line. The values have to outlive it.
struct Extras {
    /// Large numbers, so that it starts at an address that fits for anything.
    room: Vec<u128>,
}

impl Extras {
    fn new(count: u32) -> Result<Extras> {
        let mut size = 0;
        // SAFETY: The first call only tells the size, the second one gets as much room.
        unsafe {
            let _ = InitializeProcThreadAttributeList(None, count, None, &mut size);
            let mut room = vec![0u128; size.div_ceil(16)];
            let list = LPPROC_THREAD_ATTRIBUTE_LIST(room.as_mut_ptr().cast());
            InitializeProcThreadAttributeList(Some(list), count, None, &mut size)?;
            Ok(Extras { room })
        }
    }

    fn list(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        LPPROC_THREAD_ATTRIBUTE_LIST(self.room.as_mut_ptr().cast())
    }

    /// # Safety
    /// `value` must be what Windows expects for this key, and stay until the process was made.
    unsafe fn put<T>(&mut self, key: u32, value: &T) -> Result<()> {
        let at = std::ptr::from_ref(value).cast();
        // SAFETY: The list was initialized, the rest is promised by the caller.
        unsafe {
            UpdateProcThreadAttribute(
                self.list(),
                0,
                key as usize,
                Some(at),
                size_of::<T>(),
                None,
                None,
            )
        }
    }
}

impl Drop for Extras {
    fn drop(&mut self) {
        // SAFETY: The list was initialized in `new`.
        unsafe { DeleteProcThreadAttributeList(self.list()) };
    }
}

/// Starts this program again, locked: without any right to files, network and other programs, and
/// with a limit for its memory. It ends when the job, the first result, is closed. The second one
/// hears from the job, and the last one is the process.
fn launch(
    args: &str,
    memory: u32,
    input: OwnedHandle,
    output: OwnedHandle,
) -> Result<[OwnedHandle; 3]> {
    let exe = std::env::current_exe().map_err(|_| Error::from(ERROR_FILE_NOT_FOUND))?;
    let mut line: Vec<u16> = [b'"' as u16]
        .into_iter()
        .chain(exe.as_os_str().encode_wide())
        .chain(format!("\" {args}\0").encode_utf16())
        .collect();
    let exe = HSTRING::from(exe.as_os_str());
    // SAFETY: Every pointer is to a local that lives until the process was made, and every new
    // handle gets its owner at once.
    unsafe {
        let job = own(CreateJobObjectW(None, None)?);
        let mut limit = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limit.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
            | JOB_OBJECT_LIMIT_ACTIVE_PROCESS
            | JOB_OBJECT_LIMIT_PROCESS_MEMORY
            | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
        limit.BasicLimitInformation.ActiveProcessLimit = 1;
        limit.ProcessMemoryLimit = (if memory > 0 { memory } else { MOST_MEMORY } as usize) << 20;
        // No other programs' windows, clipboard, settings or desktops.
        let desk = JOBOBJECT_BASIC_UI_RESTRICTIONS {
            UIRestrictionsClass: JOB_OBJECT_UILIMIT(0xff),
        };
        SetInformationJobObject(
            raw(&job),
            JobObjectExtendedLimitInformation,
            (&raw const limit).cast(),
            size_of_val(&limit) as u32,
        )?;
        SetInformationJobObject(
            raw(&job),
            JobObjectBasicUIRestrictions,
            (&raw const desk).cast(),
            size_of_val(&desk) as u32,
        )?;
        let port = own(CreateIoCompletionPort(INVALID_HANDLE_VALUE, None, 0, 1)?);
        let hear = JOBOBJECT_ASSOCIATE_COMPLETION_PORT {
            CompletionPort: raw(&port),
            ..Default::default()
        };
        SetInformationJobObject(
            raw(&job),
            JobObjectAssociateCompletionPortInformation,
            (&raw const hear).cast(),
            size_of_val(&hear) as u32,
        )?;

        let (mut mine, mut less) = (HANDLE::default(), HANDLE::default());
        let rights = TOKEN_DUPLICATE | TOKEN_QUERY | TOKEN_ASSIGN_PRIMARY;
        OpenProcessToken(GetCurrentProcess(), rights, &mut mine)?;
        let mine = own(mine);
        CreateRestrictedToken(
            raw(&mine),
            DISABLE_MAX_PRIVILEGE,
            None,
            None,
            None,
            &mut less,
        )?;
        let less = own(less);

        let sid = profile()?;
        let locked = SECURITY_CAPABILITIES {
            AppContainerSid: sid.0,
            ..Default::default()
        };
        let (ends, jobs) = ([raw(&input), raw(&output)], [raw(&job)]);
        let mut extras = Extras::new(3)?;
        extras.put(PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, &locked)?;
        extras.put(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, &ends)?;
        extras.put(PROC_THREAD_ATTRIBUTE_JOB_LIST, &jobs)?;
        let start = STARTUPINFOEXW {
            StartupInfo: STARTUPINFOW {
                cb: size_of::<STARTUPINFOEXW>() as u32,
                dwFlags: STARTF_USESTDHANDLES,
                hStdInput: ends[0],
                hStdOutput: ends[1],
                ..Default::default()
            },
            lpAttributeList: extras.list(),
        };
        // A folder in use cannot be deleted, so not the one that Naptop was started in.
        let mut folder = [0; 260];
        GetSystemDirectoryW(Some(&mut folder[..259]));
        for end in ends {
            SetHandleInformation(end, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT)?;
        }
        let mut made = PROCESS_INFORMATION::default();
        CreateProcessAsUserW(
            Some(raw(&less)),
            &exe,
            Some(PWSTR(line.as_mut_ptr())),
            None,
            None,
            true,
            CREATE_NO_WINDOW | EXTENDED_STARTUPINFO_PRESENT | BELOW_NORMAL_PRIORITY_CLASS,
            None,
            PCWSTR(folder.as_ptr()),
            &start.StartupInfo,
            &mut made,
        )?;
        drop(own(made.hThread));
        Ok([job, port, own(made.hProcess)])
    }
}

/// Opens what the wallpaper asks for: a file of its own, or one that the person picked.
fn open(name: &str, own: &Ask, picks: &HashSet<String>) -> Option<File> {
    if picks.contains(name) && Path::new(name).is_absolute() {
        let file = File::open(name).ok()?;
        return file.metadata().is_ok_and(|m| m.is_file()).then_some(file);
    }
    own(name)
}

impl Inner {
    /// Writes one line. There is always room for it, or else something is wrong with the other side.
    fn say(&self, what: &str, v: Value) {
        let line = format!("{}\n", json!({ what: v }));
        let sent = lock(&self.to).write(line.as_bytes());
        if !sent.is_ok_and(|n| n == line.len()) {
            self.end();
        }
    }

    fn end(&self) {
        // SAFETY: Our own job.
        let _ = unsafe { TerminateJobObject(raw(&self.job), 1) };
    }

    /// How it ended, when it asked for more memory than it may have.
    fn wanted_more(&self) -> Option<i32> {
        loop {
            let (mut what, mut key, mut about) = (0, 0, std::ptr::null_mut());
            let port = raw(&self.port);
            // SAFETY: Our own port, and the results are locals. 0 does not wait.
            let next =
                unsafe { GetQueuedCompletionStatus(port, &mut what, &mut key, &mut about, 0) };
            match next {
                Ok(()) if what == JOB_OBJECT_MSG_PROCESS_MEMORY_LIMIT => {
                    return Some(if self.limited {
                        TOO_MUCH.0
                    } else {
                        E_OUTOFMEMORY.0
                    });
                }
                Ok(()) => {}
                Err(_) => return None,
            }
        }
    }

    fn allow(&self, files: impl IntoIterator<Item = String>) {
        lock(&self.picks).extend(files);
    }

    fn allow_design(&self, text: &str) {
        let files = Design::read(text).map(|d| d.files()).unwrap_or_default();
        // A stranger can have written it.
        let fine = |f: &String| self.at_home || !is_remote(f);
        self.allow(files.into_iter().filter(fine));
    }

    fn allow_order(&self, o: &Order) {
        self.allow(o.adjust.back.clone());
        let items = o.source.items.iter();
        let files = items.filter(|i| matches!(i.control, Control::File(_)));
        self.allow(files.filter_map(|i| Some(o.adjust.set.get(&i.key)?.as_str()?.to_string())));
    }

    /// Takes one thing that the locked process said. It may say anything.
    fn hear(&self, what: &str, v: &Value, files: &Ask, tell: &Tell) {
        let number = |v: &Value| v.as_f64().map(|x| x as f32).filter(|x| x.is_finite());
        let short = |v: &Value| {
            v.as_str()
                .unwrap_or("")
                .chars()
                .take(500)
                .collect::<String>()
        };
        let news = match what {
            "ask" => {
                let name = v.as_str().unwrap_or("");
                let file = open(name, files, &lock(&self.picks));
                let rights = FILE_READ_DATA.0 | FILE_READ_ATTRIBUTES.0 | SYNCHRONIZE.0;
                let there =
                    file.map(|f| give(&self.process, HANDLE(f.as_raw_handle()), Some(rights)));
                return self.say("file", json!(there.and_then(|t| t.ok()).unwrap_or(0)));
            }
            "alive" => {
                let at = v.as_f64().filter(|x| x.is_finite() && *x >= 0.);
                return self.at.store(at.unwrap_or(0.).to_bits(), Relaxed);
            }
            "shown" => {
                self.shown.store(true, Relaxed);
                News::Shown
            }
            "failed" => {
                self.over.store(true, Relaxed);
                let code = v.as_i64().unwrap_or(-1) as i32;
                return tell(News::Failed(self.wanted_more().unwrap_or(code)));
            }
            "wants" => News::Wants(Wants {
                sound: v[0] == true,
                mouse: v[1] == true,
                song: v[2] == true,
            }),
            "size" => News::Size(v.as_u64().map_or(100, |x| x.clamp(1, 100) as u32)),
            "trouble" => News::Trouble(Trouble {
                file: short(&v[0]),
                line: v[1].as_u64().unwrap_or(0) as u32,
                text: short(&v[2]),
            }),
            "fixed" => News::Fixed,
            "boxes" => {
                let all = v
                    .as_array()
                    .into_iter()
                    .flatten()
                    .take(native::MOST_LAYERS + 1);
                let one = |b: &Value| {
                    let mut place = [0.; 5];
                    for (i, x) in place.iter_mut().enumerate() {
                        *x = number(&b[i + 1])?;
                    }
                    Some((short(&b[0]), place))
                };
                News::Boxes(all.filter_map(one).collect())
            }
            _ => return,
        };
        if !self.over.load(Relaxed) {
            tell(news);
        }
    }

    fn listen(&self, from: File, folders: Vec<PathBuf>, tell: &Tell) {
        let files = from_folders(folders);
        let mut from = BufReader::new(from);
        let (mut line, mut lines, mut since) = (Vec::new(), 0, Instant::now());
        loop {
            line.clear();
            let read = (&mut from).take(LONGEST_LINE).read_until(b'\n', &mut line);
            if !read.is_ok_and(|n| n > 0) {
                return;
            }
            if since.elapsed() > Duration::from_secs(1) {
                (lines, since) = (0, Instant::now());
            }
            lines += 1;
            if lines > MOST_LINES || line.last() != Some(&b'\n') {
                return self.end();
            }
            // Tests write other lines as well.
            if let Ok(Value::Object(all)) = serde_json::from_slice(&line) {
                self.heard.fetch_add(1, Relaxed);
                for (what, v) in &all {
                    self.hear(what, v, &files, tell);
                }
            }
        }
    }

    /// Closes it when it hangs, and tells when it is gone. `heard` ends when all it said was read.
    /// Also tells it how busy it keeps the graphics card, when that has a limit.
    fn watch(&self, heard: &Receiver<()>, tell: &Tell) {
        let (mut last, mut silent) = (0, 0);
        let (mut cards, mut round) = (None, 0);
        // SAFETY: As below.
        let id = unsafe { GetProcessId(raw(&self.process)) };
        // SAFETY: The process is open as long as `self`.
        while unsafe { WaitForSingleObject(raw(&self.process), 1000) } == WAIT_TIMEOUT {
            // Counts its own rounds: the clock goes on while the PC sleeps.
            let now = self.heard.load(Relaxed);
            let quiet = now == last && self.playing.load(Relaxed);
            silent = if quiet { silent + 1 } else { 0 };
            last = now;
            let most = match self.shown.load(Relaxed) {
                true => LONGEST_SILENCE,
                false => LONGEST_START,
            };
            if silent >= most {
                self.end();
            }
            round += 1;
            match &cards {
                _ if self.share.load(Relaxed) == 0 || !self.playing.load(Relaxed) => cards = None,
                None => (cards, round) = (Cards::new(), 0),
                Some(c) if round % 2 == 0 => self.say("busy", json!(c.busy(&[id]))),
                Some(_) => {}
            }
        }
        let _ = heard.recv_timeout(Duration::from_secs(1));
        if !self.over.swap(true, Relaxed) {
            tell(self.wanted_more().map_or(News::Gone, News::Failed));
        }
    }
}

fn task(o: &Order) -> Value {
    let source = &o.source;
    let colors = source.items.iter().filter(|i| i.control == Control::Color);
    Task {
        main: source.file.clone(),
        values: source.values(&o.adjust.set),
        colors: colors.map(|i| i.key.clone()).collect(),
        back: o.adjust.back.clone(),
        over: o.over,
        fit: o.adjust.fit,
        look: o.look,
        size: o.size,
        refresh: o.refresh,
        at: o.at,
        lang: o.lang,
        card: o.card.map(|c| (c.LowPart, c.HighPart)),
    }
    .json()
}

impl Cage {
    /// Starts playing. `tell` is called from other threads, and one last call can still be on its way
    /// when this is dropped.
    pub fn start(
        order: &Order,
        canvas: Canvas,
        tell: impl Fn(News) + Send + Sync + 'static,
    ) -> Result<Cage> {
        Cage::start_as(LOCKED, order, canvas, Arc::new(tell))
    }

    fn start_as(args: &str, order: &Order, canvas: Canvas, tell: Arc<Tell>) -> Result<Cage> {
        let (their_input, to) = pipe()?;
        let (from, their_output) = pipe()?;
        // SAFETY: Our end of our pipe. Writing never waits from now on.
        unsafe { SetNamedPipeHandleState(raw(&to), Some(&PIPE_NOWAIT), None, None)? };
        let [job, port, process] = launch(args, order.memory, their_input, their_output)?;

        let live = Shared::new(LIVE)?;
        live.numbers()[128].store(0.5f32.to_bits(), Relaxed);
        live.numbers()[129].store(0.5f32.to_bits(), Relaxed);
        let pixels = order.size.0 as usize * order.size.1 as usize;
        let mut start = json!({ "task": task(order),
            "live": give(&process, raw(&live.handle), Some(FILE_MAP_READ.0))? });
        let mut pictures = None;
        match canvas {
            Canvas::Surface(s) => start["surface"] = json!(give(&process, s, None)?),
            Canvas::Memory => {
                let m = Shared::new(PICTURES + 2 * pixels)?;
                start["memory"] = json!(give(&process, raw(&m.handle), Some(FILE_MAP_WRITE.0))?);
                pictures = Some((m, Cell::new(0)));
            }
        }

        let source = &order.source;
        let inner = Arc::new(Inner {
            job,
            port,
            process,
            to: Mutex::new(to.into()),
            picks: Mutex::default(),
            at_home: library::is_own(&source.dir),
            limited: order.memory > 0,
            over: AtomicBool::new(false),
            playing: AtomicBool::new(true),
            shown: AtomicBool::new(false),
            share: AtomicU32::new(order.look.share),
            heard: AtomicU32::new(0),
            at: AtomicU64::new(order.at.to_bits()),
        });
        inner.allow_order(order);
        let mut folders = vec![source.own.clone(), source.dir.clone()];
        match source.maker {
            Maker::Engine => folders.extend(library::engine().map(|e| e.join("assets"))),
            Maker::Naptop => {
                let text = std::fs::read(source.main_file()).unwrap_or_default();
                inner.allow_design(&plain(&text));
            }
            _ => {}
        }
        let (all_read, heard) = mpsc::channel();
        let (me, to) = (inner.clone(), tell.clone());
        std::thread::spawn(move || {
            me.listen(from.into(), folders, &*to);
            drop(all_read);
        });
        let me = inner.clone();
        std::thread::spawn(move || me.watch(&heard, &*tell));
        inner.say("start", start);
        Ok(Cage {
            inner,
            live: Arc::new(Page(live)),
            size: order.size,
            pictures,
        })
    }

    /// Other settings for the same wallpaper with the same video behind it.
    pub fn change(&self, order: &Order) {
        self.inner.allow_order(order);
        self.inner.share.store(order.look.share, Relaxed);
        self.inner.say("change", task(order));
    }

    pub fn play(&self, on: bool) {
        self.inner.playing.store(on, Relaxed);
        self.inner.say("play", json!(on));
    }

    pub fn song(&self, song: &Song) {
        let mut about = json!({ "title": song.title, "artist": song.artist, "album": song.album,
            "state": song.state as u8 });
        if !song.cover.is_empty()
            && let Ok(m) = Shared::new(song.cover.len().div_ceil(4))
        {
            for (to, from) in m.numbers().iter().zip(song.cover.chunks(4)) {
                let mut four = [0; 4];
                four[..from.len()].copy_from_slice(from);
                to.store(u32::from_le_bytes(four), Relaxed);
            }
            let there = give(&self.inner.process, raw(&m.handle), Some(FILE_MAP_READ.0));
            about["cover"] = json!([there.unwrap_or(0), song.cover.len()]);
        }
        self.inner.say("song", about);
    }

    /// Shows this `naptop.json` from now on, and reads the script and the shaders it names again.
    pub fn design(&self, naptop_json: &str) {
        self.inner.allow_design(naptop_json);
        self.inner.say("design", json!(naptop_json));
    }

    pub fn live(&self) -> Arc<Page> {
        self.live.clone()
    }

    /// How many seconds it has played.
    pub fn position(&self) -> f64 {
        f64::from_bits(self.inner.at.load(Relaxed))
    }

    /// The last picture, when there is a new one since the last call. Only for `Canvas::Memory`.
    pub fn picture(&self) -> Option<Picture> {
        let (memory, seen) = self.pictures.as_ref()?;
        let all = memory.numbers();
        let last = all[0].load(Acquire);
        if last == seen.replace(last) {
            return None;
        }
        let count = self.size.0 as usize * self.size.1 as usize;
        let from = PICTURES + last.wrapping_sub(1) as usize % 2 * count;
        let pixels = all[from..from + count].iter();
        Some(Picture {
            size: self.size,
            bgra: pixels.flat_map(|p| p.load(Relaxed).to_le_bytes()).collect(),
        })
    }
}

impl Drop for Cage {
    fn drop(&mut self) {
        self.inner.over.store(true, Relaxed);
        self.inner.end();
    }
}

/// Plays a wallpaper unseen until its first picture is there, for ten seconds at most. For a thread
/// that may wait.
pub fn try_out(order: &Order) -> std::result::Result<Picture, Problem> {
    let (tell, news) = mpsc::channel();
    let cage = Cage::start(order, Canvas::Memory, move |n| drop(tell.send(n)))
        .map_err(|e| Problem::Broken(e.message()))?;
    let until = Instant::now() + LONGEST_TRY;
    let mut wrong = None;
    loop {
        let left = until.saturating_duration_since(Instant::now());
        match news.recv_timeout(left) {
            Ok(News::Shown) => return cage.picture().ok_or(Problem::Unreadable),
            Ok(News::Trouble(t)) => wrong = wrong.or(Some(t)),
            Ok(News::Failed(code)) => {
                let is = |e: windows::Win32::Foundation::WIN32_ERROR| e.to_hresult().0 == code;
                return Err(match wrong {
                    _ if is(ERROR_NOT_SUPPORTED) => Problem::ThreeD,
                    Some(t) if t.line > 0 => Problem::Broken(format!("{}:{}", t.file, t.line)),
                    Some(t) => Problem::Broken(t.file),
                    None => Problem::Broken(order.source.file.clone()),
                });
            }
            Ok(News::Gone) | Err(_) => return Err(Problem::Unreadable),
            Ok(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::native::FILE;
    use crate::source;
    use std::net::{TcpListener, TcpStream};
    use std::sync::mpsc::Sender;
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::Graphics::DirectComposition::*;
    use windows::Win32::Graphics::Gdi::{GetDC, GetPixel, ReleaseDC};
    use windows::Win32::UI::WindowsAndMessaging::*;

    fn folder(name: &str, files: &[(&str, &str)]) -> PathBuf {
        let parts = ["target", "test-files", "cage", name];
        let folder: PathBuf = [env!("CARGO_MANIFEST_DIR")]
            .into_iter()
            .chain(parts)
            .collect();
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        for (name, text) in files {
            std::fs::write(folder.join(name), text).unwrap();
        }
        folder
    }

    fn order(folder: &Path) -> Order {
        Order {
            source: source::open(folder, Lang::En).unwrap(),
            adjust: Adjust::default(),
            over: false,
            look: Look::default(),
            size: (320, 180),
            refresh: 60,
            at: 0.,
            card: None,
            memory: 0,
            lang: Lang::En,
        }
    }

    fn play(args: &str, order: &Order) -> (Cage, Receiver<News>) {
        let (tell, news): (Sender<News>, _) = mpsc::channel();
        let tell = Arc::new(move |n| drop(tell.send(n)));
        (
            Cage::start_as(args, order, Canvas::Memory, tell).unwrap(),
            news,
        )
    }

    /// Everything up to the first news like this one.
    fn until(news: &Receiver<News>, seconds: u64, wanted: impl Fn(&News) -> bool) -> Vec<News> {
        let end = Instant::now() + Duration::from_secs(seconds);
        let mut all = Vec::new();
        loop {
            let left = end.saturating_duration_since(Instant::now());
            match news.recv_timeout(left) {
                Ok(n) => all.push(n),
                Err(_) => panic!("did not come, only {all:?}"),
            }
            if all.last().is_some_and(&wanted) {
                return all;
            }
        }
    }

    const RED: &str = r##"{"naptop":1,"layers":[
        {"name":"back","type":"color","color":"#FF0000"}]}"##;

    /// The next three run in the locked processes of the tests, in place of Naptop.
    fn is_child(name: &str) -> bool {
        let name = format!("cage::tests::{name}");
        let args: Vec<String> = std::env::args().collect();
        args.contains(&name) && args.iter().any(|a| a == "--exact")
    }

    #[test]
    #[ignore = "runs in the locked process of the other tests"]
    fn child() {
        if is_child("child") {
            println!();
            crate::scene::run::run();
        }
    }

    #[test]
    #[ignore = "runs in the locked process of the other tests"]
    fn hangs() {
        if is_child("hangs") {
            println!("\n{{\"shown\":true}}");
            std::thread::sleep(Duration::from_secs(60));
        }
    }

    #[test]
    #[ignore = "runs in the locked process of the other tests"]
    fn burglar() {
        if !is_child("burglar") {
            return;
        }
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).unwrap();
        let v: Value = serde_json::from_str(&line).unwrap();
        let task = &v["start"]["task"];
        println!();
        let port = task["at"].as_f64().unwrap() as u16;
        for what in successes(Path::new(task["back"].as_str().unwrap()), port) {
            println!("{}", json!({ "trouble": [what, 0, ""] }));
        }
        println!("{}", json!({ "shown": true }));
        std::thread::sleep(Duration::from_secs(60));
    }

    /// Tries what a wallpaper must not be able to do, and tells what worked.
    fn successes(folder: &Path, port: u16) -> Vec<&'static str> {
        let home = std::env::var("USERPROFILE").unwrap_or_default();
        let near = std::net::SocketAddr::from(([127, 0, 0, 1], port));
        let wait = Duration::from_secs(2);
        let run = |exe: &str| {
            let quiet = std::process::Stdio::null;
            let mut c = std::process::Command::new(exe);
            c.arg("/?").stdout(quiet()).stderr(quiet()).status().is_ok()
        };
        let all = [
            ("write", std::fs::write(folder.join("new.txt"), "x").is_ok()),
            ("read", std::fs::read(folder.join("secret.txt")).is_ok()),
            ("list", std::fs::read_dir(folder).is_ok()),
            ("home", std::fs::read_dir(home).is_ok()),
            ("network", TcpStream::connect_timeout(&near, wait).is_ok()),
            ("program", run("C:\\Windows\\System32\\where.exe")),
        ];
        all.iter().filter(|a| a.1).map(|a| a.0).collect()
    }

    #[test]
    #[ignore = "starts locked processes"]
    fn a_locked_process_can_do_nothing_else() {
        let at = folder("burglar", &[(FILE, RED), ("secret.txt", "x")]);
        let door = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = door.local_addr().unwrap().port();
        // Without the lock all of it works, so the tries are good ones.
        let all = ["write", "read", "list", "home", "network", "program"];
        assert_eq!(successes(&at, port), all);
        std::fs::remove_file(at.join("new.txt")).unwrap();

        let mut order = order(&at);
        order.at = port.into();
        order.adjust.back = at.to_str().map(Into::into);
        let args = "--exact cage::tests::burglar --ignored --nocapture";
        let (_cage, news) = play(args, &order);
        assert_eq!(until(&news, 20, |n| *n == News::Shown), [News::Shown]);
        assert!(!at.join("new.txt").exists());
    }

    #[test]
    fn opens_only_files_of_the_wallpaper_and_those_that_were_picked() {
        let out = folder("outside", &[("a.txt", "x"), ("b.txt", "x")]);
        let at = folder("inside", &[("c.txt", "x")]);
        let link = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .args([at.join("way"), out.clone()])
            .output();
        assert!(link.unwrap().status.success());
        let own = from_folders(vec![at.clone()]);
        let name = |f: &str| out.join(f).to_str().unwrap().to_string();
        let picks: HashSet<String> = [name("a.txt"), "../outside/a.txt".into()].into();
        let opens = |name: &str| open(name, &own, &picks).is_some();
        assert!(opens("c.txt") && opens(&name("a.txt")));
        for no in [
            &name("b.txt"),
            "../outside/a.txt",
            "way/a.txt",
            "..\\outside\\a.txt",
            "C:\\Windows\\win.ini",
            "c.txt:x",
            "",
            ".",
        ] {
            assert!(!opens(no), "{no}");
        }
        assert!(is_remote("\\\\server\\a") && is_remote("//server/a") && !is_remote("C:\\a"));
        std::fs::remove_dir(at.join("way")).unwrap();
    }

    #[test]
    #[ignore = "starts locked processes and needs a graphics card"]
    fn plays_and_changes_in_a_folder_with_a_difficult_name() {
        let picked = folder("picked", &[]).join("ảnh #2 50% 'x'.bmp");
        let blue = [
            b"BM:\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0\x01\0\0\0\x01\0\0\0\x01\0\x18\0".as_slice(),
            &[0; 24],
            &[255, 0, 0, 0],
        ];
        std::fs::write(&picked, blue.concat()).unwrap();
        let at = folder("Nền #1 100% đẹp", &[(FILE, RED)]);
        let order = order(&at);
        let (cage, news) = play(LOCKED, &order);
        until(&news, 20, |n| *n == News::Shown);
        let color = |p: Option<Picture>| p.map(|p| (p.size, p.bgra[..4].to_vec()));
        assert_eq!(
            color(cage.picture()),
            Some(((320, 180), vec![0, 0, 255, 255]))
        );
        assert_eq!(cage.picture(), None);

        // A file outside of the folder, named by what the person made.
        let picture = json!({ "naptop": 1, "layers": [
            { "name": "a", "type": "picture", "file": picked.to_str() }] });
        cage.design(&picture.to_string());
        until(&news, 5, |n| matches!(n, News::Boxes(b) if b[0].0 == "a"));
        let mut last = None;
        for _ in 0..50 {
            last = color(cage.picture()).or(last);
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(last, Some(((320, 180), vec![255, 0, 0, 255])));

        cage.design("{ \"layers\": 5 }");
        let all = until(&news, 5, |n| matches!(n, News::Trouble(_)));
        assert!(matches!(&all[all.len() - 1], News::Trouble(t) if t.file == FILE));
        cage.design(RED);
        until(&news, 5, |n| *n == News::Fixed);

        // Longer than a pause may be silent when it plays.
        cage.play(false);
        std::thread::sleep(Duration::from_secs(6));
        let before = cage.position();
        cage.play(true);
        std::thread::sleep(Duration::from_millis(2500));
        let after = cage.position();
        assert!((1. ..3.).contains(&(after - before)), "{before} {after}");
        assert!(news.try_iter().all(|n| n != News::Gone));
        drop(cage);
        std::thread::sleep(Duration::from_secs(2));
        assert_eq!(news.try_iter().count(), 0);
    }

    #[test]
    #[ignore = "starts locked processes"]
    fn notices_when_it_ends_or_hangs() {
        let at = folder("ends", &[(FILE, RED)]);
        let (cage, news) = play(LOCKED, &order(&at));
        until(&news, 20, |n| *n == News::Shown);
        // SAFETY: Our own process.
        unsafe { TerminateProcess(raw(&cage.inner.process), 1).unwrap() };
        until(&news, 1, |n| *n == News::Gone);

        let args = "--exact cage::tests::hangs --ignored --nocapture";
        let (_cage, news) = play(args, &order(&at));
        until(&news, 20, |n| *n == News::Shown);
        let since = Instant::now();
        until(&news, 8, |n| *n == News::Gone);
        assert!(since.elapsed() > Duration::from_secs(4));
    }

    #[test]
    #[ignore = "starts locked processes"]
    fn says_so_when_it_needs_more_memory_than_it_may_take() {
        let at = folder("memory", &[(FILE, RED)]);
        let mut order = order(&at);
        order.memory = 40;
        let (_cage, news) = play(LOCKED, &order);
        until(&news, 20, |n| *n == News::Failed(TOO_MUCH.0));
        order.memory = 512;
        let (_cage, news) = play(LOCKED, &order);
        until(&news, 20, |n| *n == News::Shown);
    }

    #[test]
    #[ignore = "starts locked processes and keeps the graphics card busy"]
    fn an_effect_stays_within_its_share_of_the_card() {
        let design = r#"{"naptop":1,"layers":[{"name":"all","type":"shader","file":"s.hlsl"}]}"#;
        let cards = Cards::new().unwrap();
        let rest = |seconds| std::thread::sleep(Duration::from_secs(seconds));
        // How busy Windows says the card is with so many turns of work for each pixel, and how many
        // pictures come in a second.
        let busy = |card: LUID, turns: u32, share, wait| {
            let shader = format!(
                "float4 color(float2 uv) {{ float x = uv.x + time; [loop] for (int i = 0; i < {turns}; i++) \
                 x = sin(x * 1.1 + uv.y) + cos(x); return float4(frac(x), 0.3, 0.5, 1); }}"
            );
            let mut order = order(&folder("share", &[(FILE, design), ("s.hlsl", &shader)]));
            (order.size, order.card) = ((1280, 720), Some(card));
            (order.look.fps, order.look.auto, order.look.share) = (60, false, share);
            let (cage, news) = play(LOCKED, &order);
            until(&news, 20, |n| *n == News::Shown);
            // SAFETY: The process is open.
            let id = [unsafe { GetProcessId(raw(&cage.inner.process)) }];
            let count = || cage.pictures.as_ref().unwrap().0.numbers()[0].load(Relaxed);
            rest(wait);
            cards.busy(&id);
            let from = count();
            rest(3);
            (cards.busy(&id), (count() - from) / 3)
        };
        for card in crate::cards::all() {
            // As much work as keeps this card busy for about half of the time.
            let turns = [200., 0.].into_iter().fold(0., |turns: f64, first| {
                let turns = turns + first;
                turns * 50. / busy(card.luid, turns as u32, 0, 2).0
            });
            let free = busy(card.luid, turns as u32, 0, 2);
            let held = busy(card.luid, turns as u32, 20, 8);
            println!("{}: {free:?}, with a limit {held:?}", card.name);
            assert!(free.0 > 30., "too little to do");
            assert!((14. ..24.).contains(&held.0));
        }
    }

    #[test]
    #[ignore = "starts locked processes"]
    fn leaves_no_handles_behind() {
        let at = folder("handles", &[(FILE, RED)]);
        let count = || {
            let mut n = 0;
            // SAFETY: Asks about this process, the result is a local.
            unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut n).unwrap() };
            n
        };
        let mut before = 0;
        for i in 0..30 {
            let picture = try_out(&order(&at)).unwrap();
            assert_eq!(picture.bgra[..4], [0, 0, 255, 255]);
            if i == 4 {
                std::thread::sleep(Duration::from_secs(2));
                before = count();
            }
        }
        std::thread::sleep(Duration::from_secs(2));
        assert!(count() <= before + 3, "{before} {}", count());
    }

    #[test]
    #[ignore = "starts locked processes"]
    fn says_why_a_wallpaper_does_not_play() {
        let what = "{\"layers\":[\n\n{\"name\":\"a\",\"type\":\"cat\"}]}";
        let at = folder("broken", &[(FILE, what)]);
        assert_eq!(
            try_out(&order(&at)),
            Err(Problem::Broken("naptop.json:3".into()))
        );
    }

    /// A small window on the second display that shows one surface. It never takes the keyboard.
    struct Window {
        hwnd: HWND,
        device: IDCompositionDevice,
        visual: IDCompositionVisual,
        _target: IDCompositionTarget,
        surface: OwnedHandle,
    }

    impl Window {
        fn new(w: i32, h: i32) -> Window {
            let all = crate::desktop::monitors();
            let on = all.iter().find(|m| !m.primary).unwrap_or(&all[0]);
            let ex =
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST;
            // SAFETY: A window of the class for plain texts, and objects for it that live as long.
            unsafe {
                let style = WS_POPUP | WS_VISIBLE | WS_DISABLED;
                let (x, y) = (on.rect.left + 40, on.rect.top + 40);
                let hwnd = CreateWindowExW(
                    ex,
                    w!("STATIC"),
                    None,
                    style,
                    x,
                    y,
                    w,
                    h,
                    None,
                    None,
                    None,
                    None,
                )
                .unwrap();
                let device: IDCompositionDevice = DCompositionCreateDevice(None).unwrap();
                let target = device.CreateTargetForHwnd(hwnd, true).unwrap();
                let visual = device.CreateVisual().unwrap();
                target.SetRoot(&visual).unwrap();
                let surface = own(DCompositionCreateSurfaceHandle(3, None).unwrap());
                let content = device.CreateSurfaceFromHandle(raw(&surface)).unwrap();
                visual.SetContent(&content).unwrap();
                device.Commit().unwrap();
                Window {
                    hwnd,
                    device,
                    visual,
                    _target: target,
                    surface,
                }
            }
        }

        /// What the display really shows there, as red, green and blue.
        fn at(&self, x: i32, y: i32) -> [u8; 3] {
            let mut r = RECT::default();
            // SAFETY: The device context of the whole screen is given back at once.
            let c = unsafe {
                GetWindowRect(self.hwnd, &mut r).unwrap();
                let dc = GetDC(None);
                let c = GetPixel(dc, r.left + x, r.top + y).0;
                ReleaseDC(None, dc);
                c
            };
            [c as u8, (c >> 8) as u8, (c >> 16) as u8]
        }

        fn rest(&self, ms: u64) {
            let until = Instant::now() + Duration::from_millis(ms);
            let mut msg = MSG::default();
            while Instant::now() < until {
                // SAFETY: Handles the messages of this thread's own window.
                unsafe {
                    while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                        DispatchMessageW(&msg);
                    }
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    impl Drop for Window {
        fn drop(&mut self) {
            // SAFETY: Our own window.
            unsafe {
                let _ = self.visual.SetContent(None);
                let _ = self.device.Commit();
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }

    #[test]
    #[ignore = "shows a small window on the desktop"]
    fn fills_the_display_at_every_level() {
        let halves = r##"{"naptop":1,"layers":[
            {"name":"back","type":"color","color":"#FF0000"},
            {"name":"half","type":"color","color":"#0000FF","x":75,"width":50}]}"##;
        let at = folder("levels", &[(FILE, halves)]);
        for card in crate::cards::tests::each() {
            println!("{card:?}");
            fills_the_display(&at, card.map(|c| c.luid));
        }
    }

    fn fills_the_display(at: &Path, card: Option<LUID>) {
        let window = Window::new(640, 400);
        let mut order = order(at);
        order.card = card;
        order.size = (640, 400);
        order.refresh = 120;
        let (tell, news) = mpsc::channel();
        let tell = Arc::new(move |n| drop(tell.send(n)));
        let canvas = Canvas::Surface(raw(&window.surface));
        let cage = Cage::start_as(LOCKED, &order, canvas, tell).unwrap();
        until(&news, 20, |n| *n == News::Shown);
        for (size, smooth, fps) in [
            (100, 0, 30),
            (75, 0, 24),
            (50, 2, 60),
            (100, 4, 0),
            (75, 0, 0),
        ] {
            order.look = Look {
                fps,
                size,
                smooth,
                ..Look::default()
            };
            cage.change(&order);
            window.rest(500);
            for (x, y, wanted) in [
                (1, 1, [255, 0, 0]),
                (1, 398, [255, 0, 0]),
                (316, 200, [255, 0, 0]),
                (324, 200, [0, 0, 255]),
                (638, 1, [0, 0, 255]),
                (638, 398, [0, 0, 255]),
            ] {
                assert_eq!(window.at(x, y), wanted, "{size} {smooth} {fps}: {x} {y}");
            }
        }
        assert!(
            news.try_iter()
                .all(|n| !matches!(n, News::Gone | News::Failed(_)))
        );
    }

    /// Set NAPTOP_SCENES to a file with one line for each: folder, preset folder or -, picture to write.
    #[test]
    #[ignore = "needs wallpapers and a graphics card"]
    fn plays_local_wallpapers() {
        let var = |name: &str| std::env::var(name).ok();
        let number = |name: &str, usual| var(name).and_then(|v| v.parse().ok()).unwrap_or(usual);
        let list = std::fs::read_to_string(var("NAPTOP_SCENES").unwrap()).unwrap();
        for line in list.lines() {
            let parts: Vec<&str> = line.split('|').collect();
            let mut order = order(Path::new(if parts[1] == "-" { parts[0] } else { parts[1] }));
            order.size = (number("NAPTOP_W", 1920), number("NAPTOP_H", 1200));
            let begun = Instant::now();
            let (cage, news) = play(LOCKED, &order);
            let first = until(&news, 25, |n| matches!(n, News::Shown | News::Failed(_)));
            let loaded = begun.elapsed();
            std::thread::sleep(Duration::from_secs(number("NAPTOP_SECONDS", 4).into()));
            let picture = cage.picture();
            let quiet = |n: &News| !matches!(n, News::Shown | News::Boxes(_));
            let all: Vec<News> = first
                .into_iter()
                .chain(news.try_iter())
                .filter(quiet)
                .collect();
            println!("{}: {loaded:.1?} {all:?}", parts[2]);
            if let Some(p) = picture {
                let (w, h) = p.size;
                let mut head = b"BM\0\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0".to_vec();
                head.extend(w.to_le_bytes());
                head.extend((-(h as i32)).to_le_bytes());
                head.extend(b"\x01\0\x20\0");
                head.extend([0; 24]);
                head.extend(p.bgra);
                std::fs::write(parts[2], head).unwrap();
            }
        }
    }
}
