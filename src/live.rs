//! Brings sound, mouse and song to the wallpapers that want them. One thread does it for all of them,
//! and it sleeps when nobody wants anything.
#![allow(unsafe_code)]

use crate::cage;
use crate::coverage::Rect;
use crate::desktop;
use crate::scene::Wants;
use crate::song::{Song, Songs};
use crate::sound::{Ear, Levels};
use crate::video::post;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetSystemMetrics, SM_SWAPBUTTON};

/// Codes in the messages to the window thread, next to those of `video.rs`.
pub(crate) const EV_LIVE: u32 = 5;
pub(crate) const EV_SONG: u32 = 6;

/// A wallpaper that plays.
pub struct Listener {
    pub token: usize,
    pub wants: Wants,
    /// Its pictures in a second.
    pub rate: u32,
    /// The display it is on.
    pub area: Rect,
    pub way: Way,
}

/// How the numbers get to a wallpaper.
pub enum Way {
    /// Straight into the memory that the locked process reads.
    Scene(Arc<cage::Page>),
    /// Web pages belong to the window thread. It gets a message, and takes them from here.
    Web(Arc<Inbox>),
}

/// What a web page was not told yet.
#[derive(Default)]
pub struct Inbox(Mutex<News>);

#[derive(Default)]
pub struct News {
    pub levels: Option<Box<Levels>>,
    /// In pixels from the corner of the display, and whether the button is down.
    pub mouse: Option<(i32, i32, bool)>,
}

impl Inbox {
    pub fn take(&self) -> News {
        std::mem::take(&mut *lock(&self.0))
    }

    /// Whether the page has to be told that there is something.
    fn put(&self, news: News) -> bool {
        let mut all = lock(&self.0);
        let first = all.levels.is_none() && all.mouse.is_none();
        all.levels = news.levels.or(all.levels.take());
        all.mouse = news.mouse.or(all.mouse.take());
        first && (all.levels.is_some() || all.mouse.is_some())
    }
}

enum Order {
    Listen(Listener),
    Leave(usize),
    Sound(bool, f32),
    Song,
    Stop,
}

pub struct Live {
    to: Sender<Order>,
    song: Arc<Mutex<Option<Arc<Song>>>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Live {
    /// `notify` gets the messages.
    pub fn new(notify: HWND) -> Live {
        let (to, orders) = mpsc::channel();
        let song = Arc::default();
        let hub = Hub {
            to: to.clone(),
            song: Arc::clone(&song),
            notify: notify.0 as usize,
            all: Vec::new(),
            on: true,
            gain: 1.,
        };
        std::thread::spawn(move || hub.run(&orders));
        Live { to, song }
    }

    /// Takes the place of what it said before.
    pub fn listen(&self, who: Listener) {
        let _ = self.to.send(Order::Listen(who));
    }

    pub fn leave(&self, token: usize) {
        let _ = self.to.send(Order::Leave(token));
    }

    /// `sensitivity` in per cent.
    pub fn set_sound(&self, on: bool, sensitivity: u32) {
        let _ = self.to.send(Order::Sound(on, sensitivity as f32 / 100.));
    }

    /// The song that plays, after a message about it.
    pub fn song(&self) -> Option<Arc<Song>> {
        lock(&self.song).clone()
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        let _ = self.to.send(Order::Stop);
    }
}

struct Hub {
    to: Sender<Order>,
    song: Arc<Mutex<Option<Arc<Song>>>>,
    notify: usize,
    all: Vec<(Listener, Told)>,
    on: bool,
    gain: f32,
}

/// What a listener was told last.
#[derive(Default)]
struct Told {
    silent: bool,
    mouse: Option<(i32, i32, bool)>,
}

/// How often all of them together have to be told, 0 when nobody wants anything.
fn rate(all: &[(Listener, Told)], sound: bool) -> u32 {
    let wants = |w: &Wants| w.mouse || (w.sound && sound);
    let rates = all
        .iter()
        .filter(|(l, _)| wants(&l.wants))
        .map(|(l, _)| l.rate);
    rates.max().unwrap_or(0)
}

impl Hub {
    fn run(mut self, orders: &Receiver<Order>) {
        // SAFETY: For as long as this thread, which ends with the program.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let (mut ear, mut songs, mut button) = (None, None, None);
        let mut next = Instant::now();
        loop {
            if !self.all.iter().any(|(l, _)| l.wants.song) && songs.take().is_some() {
                *lock(&self.song) = None;
            }
            let hears = self.on && self.all.iter().any(|(l, _)| l.wants.sound);
            if !hears {
                ear = None;
            }
            let rate = rate(&self.all, self.on);
            let mut waiting = match rate {
                0 => orders.recv().ok().into_iter().collect(),
                _ => Vec::new(),
            };
            waiting.extend(orders.try_iter());
            if !waiting.is_empty() {
                for order in waiting {
                    if matches!(order, Order::Stop) {
                        return;
                    }
                    self.obey(order, &mut songs);
                }
                continue;
            }

            let now = Instant::now();
            let levels = hears.then(|| {
                let ear: &mut Ear = ear.get_or_insert_with(Ear::new);
                ear.hear(now).map(|x| (x * self.gain).min(1.))
            });
            let mut at = POINT::default();
            // SAFETY: The place is a local. It fails while the PC is locked.
            if unsafe { GetCursorPos(&mut at) }.is_ok() {
                let down = is_pressed(&mut button, at);
                for (l, told) in &mut self.all {
                    l.tell(told, levels.as_ref(), (at.x, at.y, down), self.notify);
                }
            }
            next = (next + Duration::from_secs(1) / rate).max(now);
            std::thread::sleep(next.saturating_duration_since(Instant::now()));
        }
    }

    fn obey(&mut self, order: Order, songs: &mut Option<Songs>) {
        match order {
            Order::Listen(l) => {
                let old = self.all.iter().position(|(old, _)| old.token == l.token);
                let (old, told) = old.map(|i| self.all.swap_remove(i)).unzip();
                if l.wants.song && !old.is_some_and(|old: Listener| old.wants.song) {
                    if songs.is_none() {
                        let (to, song) = (self.to.clone(), Arc::clone(&self.song));
                        *songs = Songs::start(move |s| {
                            *lock(&song) = Some(Arc::new(s));
                            let _ = to.send(Order::Song);
                        })
                        .ok();
                    } else if lock(&self.song).is_some() {
                        post(self.notify, l.token, EV_SONG, 0);
                    }
                }
                self.all.push((l, told.unwrap_or_default()));
            }
            Order::Leave(token) => self.all.retain(|(l, _)| l.token != token),
            Order::Sound(on, gain) => {
                (self.on, self.gain) = (on, gain);
                if !on {
                    for (l, told) in &mut self.all {
                        // What it heard last would stand still.
                        let mouse = told.mouse.unwrap_or((l.area.left, l.area.top, false));
                        l.tell(told, Some(&[0.; 128]), mouse, self.notify);
                    }
                }
            }
            Order::Song => {
                for (l, _) in self.all.iter().filter(|(l, _)| l.wants.song) {
                    post(self.notify, l.token, EV_SONG, 0);
                }
            }
            Order::Stop => {}
        }
    }
}

/// Whether the left button was pressed on the desktop, and not let go since. `began` remembers where.
fn is_pressed(began: &mut Option<bool>, at: POINT) -> bool {
    // SAFETY: Both calls only read a state.
    let down = unsafe {
        let swapped = GetSystemMetrics(SM_SWAPBUTTON) != 0;
        GetAsyncKeyState(i32::from(if swapped { VK_RBUTTON.0 } else { VK_LBUTTON.0 })) < 0
    };
    if !down {
        *began = None;
        return false;
    }
    *began.get_or_insert_with(|| desktop::is_desktop_at(at.x, at.y))
}

impl Listener {
    fn tell(
        &self,
        told: &mut Told,
        levels: Option<&Levels>,
        (x, y, down): (i32, i32, bool),
        notify: usize,
    ) {
        let a = self.area;
        let inside = (a.left..a.right).contains(&x) && (a.top..a.bottom).contains(&y);
        let levels = levels.filter(|_| self.wants.sound);
        match &self.way {
            Way::Scene(page) => {
                let part = |v: i32, from: i32, size: u32| {
                    ((v - from) as f32 / size.max(1) as f32).clamp(0., 1.)
                };
                let (w, h) = a.size();
                let mouse = ([part(x, a.left, w), part(y, a.top, h)], down && inside);
                page.write(levels, self.wants.mouse.then_some(mouse));
            }
            Way::Web(inbox) => {
                // A message costs more than a look at what has changed.
                let silent = levels.is_some_and(|l| l.iter().all(|x| *x == 0.));
                let levels = levels.filter(|_| !(silent && told.silent));
                told.silent = silent;
                let mouse = (x - a.left, y - a.top, down);
                let moved = self.wants.mouse && inside && told.mouse != Some(mouse);
                let news = News {
                    levels: levels.map(|l| Box::new(*l)),
                    mouse: moved.then_some(mouse),
                };
                if moved {
                    told.mouse = Some(mouse);
                }
                if inbox.put(news) {
                    post(notify, self.token, EV_LIVE, 0);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wants(sound: bool, mouse: bool) -> Wants {
        Wants {
            sound,
            mouse,
            song: false,
        }
    }

    fn page(token: usize, wants: Wants, rate: u32) -> (Listener, Arc<Inbox>) {
        let inbox = Arc::new(Inbox::default());
        let l = Listener {
            token,
            wants,
            rate,
            area: Rect::new(-1920, 0, 0, 1200),
            way: Way::Web(Arc::clone(&inbox)),
        };
        (l, inbox)
    }

    #[test]
    fn as_often_as_the_fastest_that_wants_something() {
        let all = |of: &[(Wants, u32)]| -> Vec<(Listener, Told)> {
            let one = |(w, rate): &(Wants, u32)| (page(0, *w, *rate).0, Told::default());
            of.iter().map(one).collect()
        };
        assert_eq!(rate(&[], true), 0);
        let nothing = wants(false, false);
        assert_eq!(rate(&all(&[(nothing, 165)]), true), 0);
        let some = all(&[
            (wants(true, false), 60),
            (wants(false, true), 30),
            (nothing, 165),
        ]);
        assert_eq!(rate(&some, true), 60);
        // Without sound, the one that only listens does not count.
        assert_eq!(rate(&some, false), 30);
        assert_eq!(rate(&all(&[(wants(true, false), 60)]), false), 0);
    }

    #[test]
    fn a_page_only_hears_what_is_new() {
        let (l, inbox) = page(7, wants(true, true), 30);
        let mut told = Told::default();
        let mut tell = |levels: Option<f32>, mouse| {
            let levels = levels.map(|x| [x; 128]);
            l.tell(&mut told, levels.as_ref(), mouse, 0);
            let news = inbox.take();
            (news.levels.map(|l| l[0]), news.mouse)
        };
        let at = (-1900, 50, false);
        assert_eq!(tell(Some(0.5), at), (Some(0.5), Some((20, 50, false))));
        assert_eq!(tell(Some(0.4), at), (Some(0.4), None));
        // One last time when it gets quiet.
        assert_eq!(tell(Some(0.), at), (Some(0.), None));
        assert_eq!(tell(Some(0.), at), (None, None));
        // The mouse is on another display.
        assert_eq!(tell(None, (10, 50, true)), (None, None));
        let down = (-1900, 50, true);
        assert_eq!(tell(None, down), (None, Some((20, 50, true))));
    }
}
