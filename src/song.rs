//! The song that any player on this PC reports to Windows.
#![allow(unsafe_code)]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    CurrentSessionChangedEventArgs, GlobalSystemMediaTransportControlsSession,
    GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionMediaProperties,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus, MediaPropertiesChangedEventArgs,
    PlaybackInfoChangedEventArgs,
};
use windows::Storage::Streams::{DataReader, IInputStream, IRandomAccessStreamWithContentType};
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows_core::{Error, Interface, Result};

const MAX_COVER: usize = 8 * 1024 * 1024;
const DEBOUNCE: Duration = Duration::from_millis(100);
const COVER_RETRY: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Playback {
    #[default]
    Stopped,
    Playing,
    Paused,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Song {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub state: Playback,
    /// The picture file as the player gave it, empty when there is none.
    pub cover: Vec<u8>,
}

enum Wake {
    Changed,
    Stop,
}

/// Tells about every change until it is dropped.
pub struct Songs {
    tx: mpsc::Sender<Wake>,
    stopped: Arc<AtomicBool>,
}

impl Drop for Songs {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Relaxed);
        let _ = self.tx.send(Wake::Stop);
        // Do not join the thread: a media player can hang while answering GSMTC.
    }
}

impl Songs {
    pub fn start(tell: impl Fn(Song) + Send + 'static) -> Result<Songs> {
        let (tx, rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel();
        let stopped = Arc::new(AtomicBool::new(false));
        let worker_tx = tx.clone();
        let worker_stopped = Arc::clone(&stopped);

        std::thread::Builder::new()
            .name("naptop-song".into())
            .spawn(move || {
                let _com = match ComGuard::init_mta() {
                    Ok(g) => g,
                    Err(e) => {
                        let _ = ready_tx.send(Err(e));
                        return;
                    }
                };
                let manager = match GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
                    .and_then(|op| op.join())
                {
                    Ok(m) => m,
                    Err(e) => {
                        let _ = ready_tx.send(Err(e));
                        return;
                    }
                };
                let ev_tx = worker_tx.clone();
                let token =
                    match manager.CurrentSessionChanged(&TypedEventHandler::<
                        GlobalSystemMediaTransportControlsSessionManager,
                        CurrentSessionChangedEventArgs,
                    >::new(move |_, _| {
                        let _ = ev_tx.send(Wake::Changed);
                        Ok(())
                    })) {
                        Ok(tok) => tok,
                        Err(e) => {
                            let _ = ready_tx.send(Err(e));
                            return;
                        }
                    };
                let _manager_sub = ManagerSub {
                    manager: manager.clone(),
                    token,
                };
                let _ = ready_tx.send(Ok(()));

                run_loop(&manager, &worker_tx, &rx, &worker_stopped, tell);
            })
            .map_err(|_| Error::from(E_FAIL))?;

        match ready_rx.recv() {
            Ok(Ok(())) => Ok(Songs { tx, stopped }),
            Ok(Err(e)) => Err(e),
            Err(_) => Err(Error::from(E_FAIL)),
        }
    }
}

struct ComGuard;

impl ComGuard {
    fn init_mta() -> Result<Self> {
        // SAFETY: Initializes MTA COM for this dedicated background thread.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
        Ok(Self)
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        // SAFETY: Matches CoInitializeEx on the same thread.
        unsafe { CoUninitialize() };
    }
}

struct ManagerSub {
    manager: GlobalSystemMediaTransportControlsSessionManager,
    token: i64,
}

impl Drop for ManagerSub {
    fn drop(&mut self) {
        let _ = self.manager.RemoveCurrentSessionChanged(self.token);
    }
}

struct SessionSub {
    session: GlobalSystemMediaTransportControlsSession,
    media_token: Option<i64>,
    playback_token: Option<i64>,
}

impl SessionSub {
    fn attach(session: GlobalSystemMediaTransportControlsSession, tx: &mpsc::Sender<Wake>) -> Self {
        let tx_m = tx.clone();
        let media_token = session
            .MediaPropertiesChanged(&TypedEventHandler::<
                GlobalSystemMediaTransportControlsSession,
                MediaPropertiesChangedEventArgs,
            >::new(move |_, _| {
                let _ = tx_m.send(Wake::Changed);
                Ok(())
            }))
            .ok();
        let tx_p = tx.clone();
        let playback_token = session
            .PlaybackInfoChanged(&TypedEventHandler::<
                GlobalSystemMediaTransportControlsSession,
                PlaybackInfoChangedEventArgs,
            >::new(move |_, _| {
                let _ = tx_p.send(Wake::Changed);
                Ok(())
            }))
            .ok();
        Self {
            session,
            media_token,
            playback_token,
        }
    }
}

impl Drop for SessionSub {
    fn drop(&mut self) {
        if let Some(tok) = self.media_token {
            let _ = self.session.RemoveMediaPropertiesChanged(tok);
        }
        if let Some(tok) = self.playback_token {
            let _ = self.session.RemovePlaybackInfoChanged(tok);
        }
    }
}

fn run_loop(
    manager: &GlobalSystemMediaTransportControlsSessionManager,
    tx: &mpsc::Sender<Wake>,
    rx: &mpsc::Receiver<Wake>,
    stopped: &AtomicBool,
    tell: impl Fn(Song),
) {
    let mut tracked: Option<SessionSub> = None;
    let mut tracker = Tracker::default();

    refresh(
        manager,
        tx,
        &mut tracked,
        &mut tracker,
        false,
        stopped,
        &tell,
    );

    loop {
        if stopped.load(Ordering::Relaxed) {
            break;
        }
        let woke_for_retry = match tracker.cover_retry {
            Some(deadline) => {
                let wait = deadline.saturating_duration_since(Instant::now());
                match rx.recv_timeout(wait) {
                    Ok(Wake::Changed) => false,
                    Ok(Wake::Stop) | Err(RecvTimeoutError::Disconnected) => break,
                    Err(RecvTimeoutError::Timeout) => true,
                }
            }
            None => match rx.recv() {
                Ok(Wake::Changed) => false,
                Ok(Wake::Stop) | Err(_) => break,
            },
        };

        if !woke_for_retry && !debounce_drain(rx, DEBOUNCE) {
            break;
        }
        if stopped.load(Ordering::Relaxed) {
            break;
        }
        refresh(
            manager,
            tx,
            &mut tracked,
            &mut tracker,
            woke_for_retry,
            stopped,
            &tell,
        );
    }
}

/// Waits `delay` while draining queued change wakes. Returns `false` if asked to stop.
fn debounce_drain(rx: &mpsc::Receiver<Wake>, delay: Duration) -> bool {
    let deadline = Instant::now() + delay;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        match rx.recv_timeout(left) {
            Ok(Wake::Changed) => {}
            Ok(Wake::Stop) | Err(RecvTimeoutError::Disconnected) => return false,
            Err(RecvTimeoutError::Timeout) => break,
        }
    }
    while let Ok(msg) = rx.try_recv() {
        if matches!(msg, Wake::Stop) {
            return false;
        }
    }
    true
}

fn refresh(
    manager: &GlobalSystemMediaTransportControlsSessionManager,
    tx: &mpsc::Sender<Wake>,
    tracked: &mut Option<SessionSub>,
    tracker: &mut Tracker,
    retrying_cover: bool,
    stopped: &AtomicBool,
    tell: &impl Fn(Song),
) {
    let current = manager.GetCurrentSession().ok();
    match (&current, tracked.as_ref()) {
        (Some(c), Some(t)) if c == &t.session => {}
        (Some(c), _) => {
            *tracked = None;
            *tracked = Some(SessionSub::attach(c.clone(), tx));
        }
        (None, _) => *tracked = None,
    }

    let now = Instant::now();
    let changed = match current {
        Some(session) => {
            let state = session
                .GetPlaybackInfo()
                .and_then(|info| info.PlaybackStatus())
                .map(map_playback)
                .unwrap_or(Playback::Stopped);
            let props = session
                .TryGetMediaPropertiesAsync()
                .ok()
                .and_then(|op| op.join().ok());
            let (title, artist, album) = match &props {
                Some(p) => (
                    p.Title().map(|s| s.to_string_lossy()).unwrap_or_default(),
                    p.Artist().map(|s| s.to_string_lossy()).unwrap_or_default(),
                    p.AlbumTitle()
                        .map(|s| s.to_string_lossy())
                        .unwrap_or_default(),
                ),
                None => (String::new(), String::new(), String::new()),
            };
            let snap = Snapshot {
                title,
                artist,
                album,
                state,
            };
            tracker.apply(Some(snap), retrying_cover, now, || {
                props.as_ref().map(read_cover).unwrap_or_default()
            })
        }
        None => tracker.apply(None, retrying_cover, now, Vec::new),
    };

    if let Some(song) = changed
        && !stopped.load(Ordering::Relaxed)
    {
        tell(song);
    }
}

fn map_playback(status: GlobalSystemMediaTransportControlsSessionPlaybackStatus) -> Playback {
    match status {
        GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing => Playback::Playing,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus::Paused => Playback::Paused,
        _ => Playback::Stopped,
    }
}

fn read_cover(props: &GlobalSystemMediaTransportControlsSessionMediaProperties) -> Vec<u8> {
    let Ok(thumb) = props.Thumbnail() else {
        return Vec::new();
    };
    let Ok(stream) = thumb.OpenReadAsync().and_then(|op| op.join()) else {
        return Vec::new();
    };
    let out = read_stream_capped(&stream, MAX_COVER);
    let _ = stream.Close();
    out
}

fn read_stream_capped(stream: &IRandomAccessStreamWithContentType, max_bytes: usize) -> Vec<u8> {
    if let Ok(size) = stream.Size()
        && size > max_bytes as u64
    {
        return Vec::new();
    }
    let Ok(input) = stream.cast::<IInputStream>() else {
        return Vec::new();
    };
    let Ok(reader) = DataReader::CreateDataReader(&input) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    loop {
        let remaining = max_bytes - out.len();
        // Ask for one byte past max_bytes when full so an oversized stream is rejected.
        let chunk = (remaining + 1).min(64 * 1024) as u32;
        let Ok(loaded) = reader.LoadAsync(chunk).and_then(|op| op.join()) else {
            let _ = reader.DetachStream();
            let _ = reader.Close();
            return Vec::new();
        };
        let n = loaded as usize;
        if n == 0 {
            break;
        }
        if out.len() + n > max_bytes {
            let _ = reader.DetachStream();
            let _ = reader.Close();
            return Vec::new();
        }
        let start = out.len();
        out.resize(start + n, 0);
        if reader.ReadBytes(&mut out[start..]).is_err() {
            let _ = reader.DetachStream();
            let _ = reader.Close();
            return Vec::new();
        }
    }
    let _ = reader.DetachStream();
    let _ = reader.Close();
    out
}

struct Snapshot {
    title: String,
    artist: String,
    album: String,
    state: Playback,
}

#[derive(Default)]
struct Tracker {
    started: bool,
    last: Song,
    last_key: (String, String, String),
    cover_retry: Option<Instant>,
}

impl Tracker {
    fn apply(
        &mut self,
        snap: Option<Snapshot>,
        retrying_cover: bool,
        now: Instant,
        read_cover: impl FnOnce() -> Vec<u8>,
    ) -> Option<Song> {
        let (song, key) = match snap {
            None => {
                self.cover_retry = None;
                (
                    Song::default(),
                    (String::new(), String::new(), String::new()),
                )
            }
            Some(s) => {
                let key = (s.title.clone(), s.artist.clone(), s.album.clone());
                let has_track = !s.title.is_empty() || !s.artist.is_empty() || !s.album.is_empty();
                let track_changed = !self.started || key != self.last_key;
                let cover = if !has_track {
                    self.cover_retry = None;
                    Vec::new()
                } else if track_changed {
                    let mut bytes = read_cover();
                    if bytes.len() > MAX_COVER {
                        bytes.clear();
                    }
                    self.cover_retry = if bytes.is_empty() {
                        Some(now + COVER_RETRY)
                    } else {
                        None
                    };
                    bytes
                } else if retrying_cover && self.last.cover.is_empty() {
                    self.cover_retry = None;
                    let mut bytes = read_cover();
                    if bytes.len() > MAX_COVER {
                        bytes.clear();
                    }
                    bytes
                } else {
                    self.last.cover.clone()
                };
                (
                    Song {
                        title: s.title,
                        artist: s.artist,
                        album: s.album,
                        state: s.state,
                        cover,
                    },
                    key,
                )
            }
        };

        let emit = !self.started || song != self.last;
        self.started = true;
        self.last_key = key;
        if emit {
            self.last = song.clone();
            Some(song)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn snap(title: &str, artist: &str, album: &str, state: Playback) -> Snapshot {
        Snapshot {
            title: title.into(),
            artist: artist.into(),
            album: album.into(),
            state,
        }
    }

    #[test]
    fn tells_default_once_at_start_when_nothing_plays() {
        let mut t = Tracker::default();
        let now = Instant::now();
        assert_eq!(
            t.apply(None, false, now, || panic!("no cover to read")),
            Some(Song::default())
        );
        assert_eq!(t.cover_retry, None);
        // Repeating empty does not notify again.
        assert_eq!(
            t.apply(None, false, now + Duration::from_secs(1), || panic!(
                "no cover to read"
            )),
            None
        );
    }

    #[test]
    fn reads_cover_only_on_track_change_and_retries_once_after_one_second() {
        let mut t = Tracker::default();
        let t0 = Instant::now();
        let mut reads = 0;

        // Track A starts with empty cover -> schedules one retry in 1 s.
        let s1 = t.apply(
            Some(snap("Track A", "Artist", "Album", Playback::Playing)),
            false,
            t0,
            || {
                reads += 1;
                Vec::new()
            },
        );
        assert_eq!(reads, 1);
        assert_eq!(s1.as_ref().map(|s| s.title.as_str()), Some("Track A"));
        assert_eq!(t.cover_retry, Some(t0 + COVER_RETRY));

        // Play -> Pause on same track does NOT re-read cover, keeps retry scheduled.
        let s2 = t.apply(
            Some(snap("Track A", "Artist", "Album", Playback::Paused)),
            false,
            t0 + Duration::from_millis(300),
            || {
                reads += 1;
                vec![1, 2, 3]
            },
        );
        assert_eq!(reads, 1);
        assert_eq!(s2.as_ref().map(|s| s.state), Some(Playback::Paused));
        assert_eq!(t.cover_retry, Some(t0 + COVER_RETRY));

        // 1 s retry fires -> reads cover once and delivers update.
        let s3 = t.apply(
            Some(snap("Track A", "Artist", "Album", Playback::Paused)),
            true,
            t0 + COVER_RETRY,
            || {
                reads += 1;
                vec![9, 8, 7]
            },
        );
        assert_eq!(reads, 2);
        assert_eq!(
            s3.as_ref().map(|s| s.cover.as_slice()),
            Some(&[9, 8, 7][..])
        );
        assert_eq!(t.cover_retry, None);

        // Same track again -> never re-reads cover, no duplicate notification.
        let s4 = t.apply(
            Some(snap("Track A", "Artist", "Album", Playback::Paused)),
            false,
            t0 + Duration::from_secs(2),
            || {
                reads += 1;
                vec![4]
            },
        );
        assert_eq!(reads, 2);
        assert_eq!(s4, None);

        // Track B with still-empty cover after retry -> does not retry a second time.
        let _ = t.apply(
            Some(snap("Track B", "Artist", "Album", Playback::Playing)),
            false,
            t0 + Duration::from_secs(3),
            || {
                reads += 1;
                Vec::new()
            },
        );
        assert_eq!(reads, 3);
        assert_eq!(t.cover_retry, Some(t0 + Duration::from_secs(4)));
        let retry_empty = t.apply(
            Some(snap("Track B", "Artist", "Album", Playback::Playing)),
            true,
            t0 + Duration::from_secs(4),
            || {
                reads += 1;
                Vec::new()
            },
        );
        assert_eq!(reads, 4);
        assert_eq!(retry_empty, None);
        assert_eq!(t.cover_retry, None);
    }

    #[test]
    fn rejects_cover_larger_than_8_mb() {
        let mut t = Tracker::default();
        let now = Instant::now();
        let song = t
            .apply(
                Some(snap("Big", "A", "B", Playback::Playing)),
                false,
                now,
                || vec![0u8; MAX_COVER + 1],
            )
            .unwrap();
        assert!(song.cover.is_empty());
    }

    #[test]
    fn playback_status_maps_all_variants() {
        use GlobalSystemMediaTransportControlsSessionPlaybackStatus as S;
        assert_eq!(map_playback(S::Playing), Playback::Playing);
        assert_eq!(map_playback(S::Paused), Playback::Paused);
        assert_eq!(map_playback(S::Stopped), Playback::Stopped);
        assert_eq!(map_playback(S::Closed), Playback::Stopped);
        assert_eq!(map_playback(S::Opened), Playback::Stopped);
        assert_eq!(map_playback(S::Changing), Playback::Stopped);
    }

    #[test]
    fn debounce_drains_burst_and_exits_immediately_on_stop() {
        let (tx, rx) = mpsc::channel();
        for _ in 0..10 {
            let _ = tx.send(Wake::Changed);
        }
        assert!(debounce_drain(&rx, Duration::from_millis(20)));
        assert!(rx.try_recv().is_err());

        let _ = tx.send(Wake::Changed);
        let _ = tx.send(Wake::Stop);
        let t0 = Instant::now();
        assert!(!debounce_drain(&rx, Duration::from_secs(5)));
        assert!(t0.elapsed() < Duration::from_millis(100));
    }

    #[test]
    #[ignore]
    fn live_starts_tells_once_and_drops_without_blocking() {
        let (tx, rx) = mpsc::channel();
        let first = Arc::new(Mutex::new(Some(tx)));
        let songs = Songs::start(move |song| {
            if let Some(tx) = first.lock().unwrap().take() {
                let _ = tx.send(song);
            }
        })
        .expect("Songs::start failed");

        let song = rx
            .recv_timeout(Duration::from_secs(3))
            .expect("did not receive initial song");
        println!(
            "initial state={:?} has_title={} cover_bytes={}",
            song.state,
            !song.title.is_empty(),
            song.cover.len()
        );
        assert!(song.cover.len() <= MAX_COVER);

        let t0 = Instant::now();
        drop(songs);
        assert!(
            t0.elapsed() < Duration::from_millis(100),
            "Drop waited on worker thread"
        );
    }
}
