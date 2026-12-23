//! What the locked process does: it draws one wallpaper. It cannot open anything by itself. The first
//! line it reads brings the way to the sound, the mouse and what to draw on, and it asks for each file.
#![allow(unsafe_code)]

use super::engine::{Input, Scene, Start};
use super::files::Files;
use super::gpu::{Card, Gpu, Target, Timer};
use super::native::{self, Date, Design};
use super::pace::Pace;
use super::{Trouble, Wants};
use crate::look::{Fit, Look};
use crate::shared::Shared;
use crate::song::{Playback, Song};
use crate::text::Lang;
use serde_json::{Value, json};
use std::fs::File;
use std::io::{BufRead, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::Ordering::*;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{ERROR_INVALID_DATA, HANDLE, LUID, WAIT_OBJECT_0};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_UNKNOWN};
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Media::MediaFoundation::{MF_VERSION, MFSTARTUP_NOSOCKET, MFStartup};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::*;
use windows_core::{Interface, Result};

/// Numbers in the memory for sound and mouse: 128 levels, two for the mouse, one for its button.
pub const LIVE: usize = 131;
/// Numbers in front of the two pictures in the memory of a preview: how many were drawn.
pub const PICTURES: usize = 1;
/// How long the first picture can wait for the videos inside of the wallpaper.
const LONGEST_WARM_UP: Duration = Duration::from_secs(3);
/// Goes on without the display after this time, for instance when it was unplugged.
const LONGEST_WAIT: u32 = 200;
/// Between -7 and 7. Everything else on this PC gets the card first.
const CARD_PRIORITY: i32 = -5;

/// All that it takes to play a wallpaper, as the parent sends it.
#[derive(Clone, Debug, PartialEq)]
pub struct Task {
    pub main: String,
    pub values: super::setting::User,
    pub colors: Vec<String>,
    pub back: Option<String>,
    pub fit: Fit,
    pub look: Look,
    pub size: (u32, u32),
    pub refresh: u32,
    pub at: f64,
    pub lang: Lang,
    pub card: Option<(u32, i32)>,
}

impl Task {
    pub fn json(&self) -> Value {
        let l = self.look;
        json!({ "main": self.main, "values": self.values, "colors": self.colors, "back": self.back,
            "fit": self.fit.name(), "look": [l.fps, l.size, l.smooth, u32::from(l.auto)],
            "size": [self.size.0, self.size.1], "refresh": self.refresh, "at": self.at,
            "lang": self.lang.code(), "card": self.card.map(|(low, high)| json!([low, high])) })
    }

    fn read(v: &Value) -> Option<Task> {
        let text = |v: &Value| v.as_str().map(String::from);
        let number = |v: &Value| u32::try_from(v.as_u64()?).ok();
        let look = &v["look"];
        let high = v["card"][1].as_i64().and_then(|x| i32::try_from(x).ok());
        Some(Task {
            main: text(&v["main"])?,
            values: v["values"].as_object()?.clone(),
            colors: v["colors"].as_array()?.iter().filter_map(text).collect(),
            back: text(&v["back"]),
            fit: Fit::from_name(v["fit"].as_str()?),
            look: Look {
                fps: number(&look[0])?,
                size: number(&look[1])?,
                smooth: number(&look[2])?,
                auto: number(&look[3])? == 1,
            },
            size: (number(&v["size"][0])?, number(&v["size"][1])?),
            refresh: number(&v["refresh"])?,
            at: v["at"].as_f64()?,
            lang: match v["lang"].as_str()? {
                "vi" => Lang::Vi,
                _ => Lang::En,
            },
            card: number(&v["card"][0]).zip(high),
        })
    }
}

fn say(what: &str, v: Value) {
    let line = format!("{}\n", json!({ what: v }));
    let mut out = std::io::stdout().lock();
    let sent = out.write_all(line.as_bytes()).and_then(|()| out.flush());
    if sent.is_err() {
        // Nobody is there any more.
        std::process::exit(0);
    }
}

fn say_trouble(t: &Trouble) {
    say("trouble", json!([t.file, t.line, t.text]));
}

fn raw(h: &OwnedHandle) -> HANDLE {
    HANDLE(h.as_raw_handle())
}

/// A handle that the parent put into this process, or None for 0.
fn given(v: &Value) -> Option<OwnedHandle> {
    let h = v.as_i64().filter(|h| *h != 0)? as isize;
    // SAFETY: The parent copied it into this process for this one use.
    Some(unsafe { OwnedHandle::from_raw_handle(h as _) })
}

/// What the parent wants, and a bell that rings for it.
struct Orders {
    all: Receiver<(String, Value)>,
    bell: Arc<OwnedHandle>,
}

/// Reads what the parent writes. Its answers to questions come back separately, because the question
/// can be asked in the middle of carrying out an order.
fn listen() -> Result<(Orders, Receiver<Option<File>>)> {
    // SAFETY: A new event without a name, with its owner at once.
    let bell = Arc::new(unsafe {
        let e = CreateEventW(None, false, false, None)?;
        OwnedHandle::from_raw_handle(e.0)
    });
    let (orders, all) = mpsc::channel();
    let (answers, files) = mpsc::channel();
    let ring = bell.clone();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(|l| l.ok()) {
            let line = serde_json::from_str::<Value>(&line).unwrap_or_default();
            let Value::Object(line) = line else { continue };
            for (what, v) in line {
                if what == "file" {
                    let _ = answers.send(given(&v).map(File::from));
                    continue;
                }
                let _ = orders.send((what, v));
                // SAFETY: The event lives as long as this thread.
                let _ = unsafe { SetEvent(raw(&ring)) };
            }
        }
        std::process::exit(0);
    });
    Ok((Orders { all, bell }, files))
}

/// Where in the day it is, from 0 to 1, and which day.
fn today() -> (f64, Date) {
    // SAFETY: Only reads the clock.
    let t = unsafe { GetLocalTime() };
    let minutes = f64::from(t.wHour) * 60. + f64::from(t.wMinute);
    let seconds = minutes * 60. + f64::from(t.wSecond) + f64::from(t.wMilliseconds) / 1000.;
    let date = Date {
        year: t.wYear,
        month: t.wMonth,
        day: t.wDay,
        weekday: t.wDayOfWeek,
    };
    (seconds / 86400., date)
}

fn song(v: &Value) -> Song {
    let text = |key: &str| v[key].as_str().unwrap_or("").to_string();
    let mut cover = Vec::new();
    let len = v["cover"][1].as_u64().unwrap_or(0) as usize;
    if let Some(h) = given(&v["cover"][0])
        && let Ok(m) = Shared::open(h, len.div_ceil(4), false)
    {
        let bytes = m
            .numbers()
            .iter()
            .flat_map(|n| n.load(Relaxed).to_le_bytes());
        cover = bytes.take(len).collect();
    }
    Song {
        title: text("title"),
        artist: text("artist"),
        album: text("album"),
        state: match v["state"].as_u64() {
            Some(1) => Playback::Playing,
            Some(2) => Playback::Paused,
            _ => Playback::Stopped,
        },
        cover,
    }
}

fn write(to: &[std::sync::atomic::AtomicU32], px: &[u8]) {
    for (to, from) in to.iter().zip(px.as_chunks::<4>().0) {
        to.store(u32::from_le_bytes(*from), Relaxed);
    }
}

/// What the pictures go to.
enum Out {
    Screen {
        chain: IDXGISwapChain2,
        /// None only while its size changes.
        back: Option<Rc<Target>>,
        /// Says that Windows can take the next picture.
        ready: OwnedHandle,
    },
    Memory {
        room: Shared,
        to: Rc<Target>,
        count: u32,
    },
}

impl Out {
    fn screen(
        gpu: &Gpu,
        surface: &OwnedHandle,
        display: (u32, u32),
        size: (u32, u32),
    ) -> Result<Out> {
        let chain = gpu.chain(raw(surface), size.0, size.1)?;
        stretch(&chain, display, size)?;
        // SAFETY: The caller of this function has to close the handle, so it gets an owner.
        let ready =
            unsafe { OwnedHandle::from_raw_handle(chain.GetFrameLatencyWaitableObject().0) };
        let back = Some(Rc::new(gpu.back(&chain)?));
        Ok(Out::Screen { chain, back, ready })
    }

    fn target(&self) -> Option<Rc<Target>> {
        match self {
            Out::Screen { back, .. } => back.clone(),
            Out::Memory { to, .. } => Some(to.clone()),
        }
    }
}

/// Lets Windows show a smaller picture as large as the display.
fn stretch(chain: &IDXGISwapChain2, display: (u32, u32), size: (u32, u32)) -> Result<()> {
    let m = DXGI_MATRIX_3X2_F {
        _11: display.0 as f32 / size.0 as f32,
        _22: display.1 as f32 / size.1 as f32,
        ..Default::default()
    };
    // SAFETY: The matrix is a local.
    unsafe { chain.SetMatrixTransform(&m) }
}

struct Show {
    task: Task,
    scene: Scene,
    out: Out,
    live: Shared,
    /// Rings when the next picture is due.
    alarm: OwnedHandle,
    timer: Timer,
    pace: Pace,
    /// Per cent of the display's size.
    size: u32,
    playing: bool,
    /// One picture has to be drawn although it stands still.
    once: bool,
    shown: bool,
    begun: Instant,
    /// Seconds of playing.
    time: f64,
    last: Instant,
    next: Instant,
    /// Windows already asked for the next picture, but it was too early or nothing changed.
    asked: bool,
    said: Instant,
    wants: Option<Wants>,
    troubles: usize,
    boxes: Vec<(String, [f32; 5])>,
}

impl Show {
    fn new(first: &Value, files: Receiver<Option<File>>) -> Result<Show> {
        let task = Task::read(&first["task"]).ok_or(ERROR_INVALID_DATA)?;
        let live = given(&first["live"]).ok_or(ERROR_INVALID_DATA)?;
        let mut files = Files::new(Box::new(move |name| {
            say("ask", json!(name));
            files.recv().ok().flatten()
        }));
        if task.main == native::FILE {
            let text = files.text(native::FILE).unwrap_or_default();
            if let Err(t) = Design::read(&text) {
                say_trouble(&t);
            }
        } else if let Err(e) = files.mount(&task.main.replace(".json", ".pkg")) {
            return Err(windows_core::Error::new(
                ERROR_INVALID_DATA.to_hresult(),
                e.to_string(),
            ));
        }
        let gpu = Gpu::new(match task.card {
            Some((low, high)) => Card::Id(LUID {
                LowPart: low,
                HighPart: high,
            }),
            None => Card::Usual,
        })?;
        // SAFETY: A plain call on a living object. Not every card can do this, and that is fine.
        let _ = unsafe {
            let device: IDXGIDevice = gpu.device.cast()?;
            device.SetGPUThreadPriority(CARD_PRIORITY)
        };
        let surface = given(&first["surface"]);
        let size = match surface {
            Some(_) => task.look.pixels(task.size),
            None => task.size,
        };
        let start = Start {
            main: task.main.clone(),
            values: task.values.clone(),
            colors: task.colors.clone(),
            back: task.back.clone(),
            fit: task.fit,
            size,
            display: task.size,
            smooth: task.look.smooth,
            lang: task.lang,
        };
        let scene = Scene::load(files, &start, gpu)?;
        let out = match surface {
            Some(s) => Out::screen(&scene.gpu, &s, task.size, size)?,
            None => {
                let room = given(&first["memory"]).ok_or(ERROR_INVALID_DATA)?;
                let count = size.0 as usize * size.1 as usize;
                Out::Memory {
                    room: Shared::open(room, PICTURES + 2 * count, true)?,
                    to: Rc::new(
                        scene
                            .gpu
                            .target(size.0, size.1, 1, DXGI_FORMAT_R8G8B8A8_UNORM)?,
                    ),
                    count: 0,
                }
            }
        };
        // SAFETY: A new timer without a name, with its owner at once.
        let alarm = unsafe {
            let kind = CREATE_WAITABLE_TIMER_HIGH_RESOLUTION;
            let t = CreateWaitableTimerExW(None, None, kind, TIMER_ALL_ACCESS.0)
                .or_else(|_| CreateWaitableTimerExW(None, None, 0, TIMER_ALL_ACCESS.0))?;
            OwnedHandle::from_raw_handle(t.0)
        };
        let now = Instant::now();
        Ok(Show {
            live: Shared::open(live, LIVE, false)?,
            alarm,
            timer: Timer::new(&scene.gpu),
            pace: Pace::new(task.look.auto),
            size: task.look.size,
            playing: true,
            once: false,
            shown: false,
            begun: now,
            time: task.at,
            last: now,
            next: now,
            asked: false,
            said: now,
            wants: None,
            troubles: 0,
            boxes: Vec::new(),
            task,
            scene,
            out,
        })
    }

    fn period(&self) -> Duration {
        let rate = self.task.look.rate(self.task.refresh);
        Duration::from_secs_f64(1. / f64::from(rate.max(1)))
    }

    /// Waits for the next picture or the next order. True when it is time to draw.
    fn wait(&mut self, bell: HANDLE) -> bool {
        if !self.playing && !self.once {
            // SAFETY: The event is open as long as the process.
            unsafe { WaitForSingleObject(bell, INFINITE) };
            return false;
        }
        let what = match &self.out {
            // As often as the display: Windows itself says when.
            Out::Screen { ready, .. } if self.task.look.fps == 0 && !self.asked => raw(ready),
            _ => {
                let left = self.next.saturating_duration_since(Instant::now());
                let due = -((left.as_nanos() / 100) as i64);
                // SAFETY: Our own timer, and the time is a local. 0 rings at once.
                let set = unsafe {
                    SetWaitableTimerEx(raw(&self.alarm), &due.min(-1), 0, None, None, None, 0)
                };
                if set.is_err() {
                    std::thread::sleep(left);
                    return true;
                }
                raw(&self.alarm)
            }
        };
        // SAFETY: Both are open.
        let rang = unsafe { WaitForMultipleObjects(&[bell, what], false, LONGEST_WAIT) };
        let mine = rang.0 == WAIT_OBJECT_0.0 + 1;
        if mine && what != raw(&self.alarm) {
            self.asked = true;
            // Windows can go faster than this display, when another one is faster.
            let left = self.next.saturating_duration_since(Instant::now());
            return left < self.period() / 4;
        }
        mine
    }

    fn obey(&mut self, what: &str, v: &Value) -> Result<()> {
        match what {
            "play" => {
                self.playing = v == true;
                self.scene.play(self.playing);
                self.last = Instant::now();
                self.next = self.last;
            }
            "change" => {
                if let Some(task) = Task::read(v) {
                    self.change(task)?;
                }
                self.once = true;
            }
            "song" => {
                self.scene.song(&song(v));
                self.once = true;
            }
            "design" => {
                let had = std::mem::take(&mut self.troubles) > 0;
                self.scene.design(v.as_str().unwrap_or(""));
                self.tell_troubles();
                if had && self.troubles == 0 {
                    say("fixed", json!(true));
                }
                self.once = true;
            }
            "picture" => {
                let done = self.snapshot(v).unwrap_or_default();
                say("picture", json!([done.0, done.1]));
            }
            _ => {}
        }
        Ok(())
    }

    fn change(&mut self, task: Task) -> Result<()> {
        let old = std::mem::replace(&mut self.task, task);
        for (key, v) in &self.task.values {
            if old.values.get(key) != Some(v) {
                self.scene.set(key, v.clone());
            }
        }
        let look = self.task.look;
        if look != old.look {
            self.pace = Pace::new(look.auto);
            self.size = look.size;
        }
        if look != old.look || self.task.fit != old.fit {
            self.resize()?;
        }
        Ok(())
    }

    /// Takes over the size, the smooth edges and how the picture covers the screen.
    fn resize(&mut self) -> Result<()> {
        let display = self.task.size;
        let size = match self.out {
            Out::Screen { .. } => {
                let look = Look {
                    size: self.size,
                    ..self.task.look
                };
                look.pixels(display)
            }
            Out::Memory { .. } => display,
        };
        let old = self.scene.view.size;
        self.scene
            .resize(size, self.task.look.smooth, self.task.fit);
        let Out::Screen { chain, back, .. } = &mut self.out else {
            return Ok(());
        };
        if size == old {
            return Ok(());
        }
        *back = None;
        let gpu = &self.scene.gpu;
        // SAFETY: Nothing refers to the old pictures of the chain any more once the card forgot them.
        unsafe {
            gpu.context.ClearState();
            gpu.context.Flush();
            let flags = DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT;
            chain.ResizeBuffers(0, size.0, size.1, DXGI_FORMAT_UNKNOWN, flags)?;
        }
        stretch(chain, display, size)?;
        let new = gpu.back(chain)?;
        self.scene.studio.plan.borrow_mut().renew(&new.view);
        *back = Some(Rc::new(new));
        Ok(())
    }

    /// Writes the picture of this moment where the parent wants it, and gives its size.
    fn snapshot(&mut self, v: &Value) -> Result<(u32, u32)> {
        let room = given(&v[0]).ok_or(ERROR_INVALID_DATA)?;
        let room = Shared::open(room, v[1].as_u64().unwrap_or(0) as usize, true)?;
        let px = self.scene.snapshot()?;
        if px.len() / 4 > room.numbers().len() {
            return Err(ERROR_INVALID_DATA.into());
        }
        write(room.numbers(), &px);
        Ok(self.scene.view.size)
    }

    fn draw(&mut self) -> Result<()> {
        let now = Instant::now();
        let step = if self.playing {
            // After a sleep of the PC it goes on where it was.
            (now - self.last).as_secs_f64().min(1.)
        } else {
            0.
        };
        self.once = false;
        self.last = now;
        self.time += step;
        self.next = now.max(self.next + self.period());

        let all = self.live.numbers();
        let number = |i: usize| f32::from_bits(all[i].load(Relaxed));
        let levels = std::array::from_fn(number);
        let (day, date) = today();
        let input = Input {
            time: self.time,
            step,
            day,
            date,
            levels: &levels,
            mouse: [number(128), number(129)],
            down: all[130].load(Relaxed) != 0,
        };
        let Some(to) = self.out.target() else {
            return Ok(());
        };
        let scene = &mut self.scene;
        if !self.shown {
            scene.again();
        }
        let new = self.timer.measure(|| scene.frame(&input, &to))?;
        drop(to);
        let ready = self.shown || !scene.waits() || self.begun.elapsed() > LONGEST_WARM_UP;
        if new && ready {
            self.put_out()?;
        }
        if ready && !self.shown {
            self.shown = true;
            say("shown", json!(true));
        }
        let mut smaller = None;
        while let Some(card) = self.timer.next() {
            smaller = self.pace.drawn(card, self.period()).or(smaller);
        }
        if let Some(size) = smaller {
            self.size = size;
            self.resize()?;
            say("size", json!(size));
        }
        self.tell();
        Ok(())
    }

    /// Shows the picture that was just drawn.
    fn put_out(&mut self) -> Result<()> {
        match &mut self.out {
            Out::Screen { chain, back, .. } => {
                // In step with the display only when it comes as often as the display.
                let step = u32::from(self.task.look.fps == 0);
                // SAFETY: Our own chain, and nobody else draws with this device.
                unsafe { chain.Present(step, DXGI_PRESENT(0)).ok()? };
                self.asked = false;
                if let Some(back) = back {
                    // What is in it now is an older picture.
                    self.scene.studio.plan.borrow_mut().renew(&back.view);
                }
            }
            Out::Memory { room, to, count } => {
                let px = self.scene.gpu.read(&to.texture)?;
                let start = PICTURES + *count as usize % 2 * (px.len() / 4);
                write(&room.numbers()[start..], &px);
                *count += 1;
                room.numbers()[0].store(*count, Release);
            }
        }
        Ok(())
    }

    fn tell_troubles(&mut self) {
        let all = self.scene.troubles();
        for t in all.iter().skip(self.troubles) {
            say_trouble(t);
        }
        self.troubles = all.len();
    }

    /// Tells the parent what is new.
    fn tell(&mut self) {
        let wants = self.scene.wants();
        if self.wants.replace(wants) != Some(wants) {
            say("wants", json!([wants.sound, wants.mouse, wants.song]));
        }
        self.tell_troubles();
        if matches!(self.out, Out::Memory { .. }) {
            let boxes = self.scene.boxes();
            if boxes != self.boxes {
                let one =
                    |(name, b): &(String, [f32; 5])| json!([name, b[0], b[1], b[2], b[3], b[4]]);
                say("boxes", boxes.iter().map(one).collect());
                self.boxes = boxes;
            }
        }
        if self.said.elapsed() >= Duration::from_secs(1) {
            self.said = Instant::now();
            say("alive", json!(self.time));
        }
    }
}

fn play() -> Result<()> {
    // SAFETY: Both are for as long as this thread and the process live.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET)?;
    }
    let (orders, files) = listen()?;
    let first = loop {
        match orders.all.recv() {
            Ok((what, v)) if what == "start" => break v,
            Ok(_) => {}
            Err(_) => return Ok(()),
        }
    };
    let mut show = Show::new(&first, files)?;
    loop {
        let due = show.wait(raw(&orders.bell));
        for (what, v) in orders.all.try_iter() {
            show.obey(&what, &v)?;
        }
        if due {
            show.draw()?;
        }
    }
}

/// Plays until the parent ends this process.
pub fn run() {
    if let Err(e) = play() {
        say("failed", json!(e.code().0));
    }
    // The parent ends it. Until then it can still read why.
    std::thread::park();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_task_arrives_as_it_was_sent() {
        let mut values = super::super::setting::User::new();
        values.insert("màu".into(), json!("1 0.5 0"));
        let mut task = Task {
            main: "scene.json".into(),
            values,
            colors: vec!["màu".into()],
            back: Some("C:\\Nền #1 100% đẹp\\a.mp4".into()),
            fit: Fit::Contain,
            look: Look {
                fps: 0,
                size: 75,
                smooth: 4,
                auto: true,
            },
            size: (1920, 1200),
            refresh: 165,
            at: 12.5,
            lang: Lang::En,
            card: Some((u32::MAX, -1)),
        };
        assert_eq!(Task::read(&task.json()), Some(task.clone()));
        (task.back, task.card, task.lang) = (None, None, Lang::Vi);
        assert_eq!(Task::read(&task.json()), Some(task));
        assert_eq!(Task::read(&json!({ "main": "scene.json" })), None);
    }
}
