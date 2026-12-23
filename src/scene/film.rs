//! A video inside a wallpaper: read straight from its place in the file, decoded on the graphics
//! card, with only the picture of this moment kept.
#![allow(unsafe_code)]

use super::gpu::{Gpu, picture_desc};
use crate::look::Fit;
use crate::video::{ComMf, Decoder, Frame, Processor};
use std::cell::Cell;
use std::ffi::c_void;
use std::fs::File;
use std::os::windows::fs::FileExt;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::*;
use windows_core::*;

/// A part of a file as a stream. Windows reads it from threads of its own.
#[implement(IStream)]
struct Part {
    file: File,
    start: u64,
    len: u64,
    at: AtomicU64,
}

impl ISequentialStream_Impl for Part_Impl {
    fn Read(&self, to: *mut c_void, size: u32, got: *mut u32) -> HRESULT {
        let at = self.at.load(Relaxed);
        let n = u64::from(size).min(self.len.saturating_sub(at)) as usize;
        // SAFETY: The caller owns `size` bytes at `to`, and `n` is not more.
        let to = unsafe { std::slice::from_raw_parts_mut(to.cast::<u8>(), n) };
        // Says where to read each time: others use the same open file at the same moment.
        match self.file.seek_read(to, self.start + at) {
            Ok(n) => {
                self.at.store(at + n as u64, Relaxed);
                if !got.is_null() {
                    // SAFETY: Not null, so it is the caller's number.
                    unsafe { *got = n as u32 };
                }
                if n as u32 == size { S_OK } else { S_FALSE }
            }
            Err(_) => STG_E_READFAULT,
        }
    }

    fn Write(&self, _: *const c_void, _: u32, _: *mut u32) -> HRESULT {
        STG_E_ACCESSDENIED
    }
}

impl IStream_Impl for Part_Impl {
    fn Seek(&self, by: i64, from: STREAM_SEEK, to: *mut u64) -> Result<()> {
        let base = match from {
            STREAM_SEEK_SET => 0,
            STREAM_SEEK_CUR => self.at.load(Relaxed),
            _ => self.len,
        };
        let at = base.saturating_add_signed(by);
        self.at.store(at, Relaxed);
        if !to.is_null() {
            // SAFETY: Not null, so it is the caller's number.
            unsafe { *to = at };
        }
        Ok(())
    }

    fn SetSize(&self, _: u64) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn CopyTo(&self, _: Ref<IStream>, _: u64, _: *mut u64, _: *mut u64) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn Commit(&self, _: &STGC) -> Result<()> {
        Ok(())
    }

    fn Revert(&self) -> Result<()> {
        Ok(())
    }

    fn LockRegion(&self, _: u64, _: u64, _: &LOCKTYPE) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn UnlockRegion(&self, _: u64, _: u64, _: u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn Stat(&self, to: *mut STATSTG, _: &STATFLAG) -> Result<()> {
        // SAFETY: The caller passes room for the answer.
        unsafe {
            *to = STATSTG {
                r#type: STGTY_STREAM.0 as u32,
                cbSize: self.len,
                ..Default::default()
            };
        }
        Ok(())
    }

    fn Clone(&self) -> Result<IStream> {
        Err(E_NOTIMPL.into())
    }
}

/// How many pictures wait for their moment, besides the next one and one that is just being made.
// shortcut: a video with more than four pictures in the time of one of the wallpaper plays too slowly
// (120 and 24 a second), let the decoder leave some out when somebody has one
const AHEAD: usize = 2;

/// Something that goes to another thread.
struct Sent<T>(T);

// SAFETY: `Film::open` tells the card to expect several threads, and the pictures of Media Foundation
// belong to no thread.
unsafe impl<T> Send for Sent<T> {}

impl<T> Sent<T> {
    fn take(self) -> T {
        self.0
    }
}

pub struct Film {
    pictures: Receiver<Sent<Result<Frame>>>,
    next: Option<Frame>,
    /// Brings the pictures to the colours and the size of `view`.
    out: Option<(Processor, ID3D11VideoProcessorOutputView)>,
    pub view: ID3D11ShaderResourceView,
    /// It has shown a picture.
    pub started: bool,
    pub playing: Cell<bool>,
    /// Its own width and height. Those of the display as long as they are not known.
    pub full: [f32; 2],
    known: bool,
    display: (u32, u32),
    /// How far it has played and how far it has been decoded, in steps of 100 ns.
    at: i64,
    end: i64,
}

/// As large as the display needs it to be covered, but no larger than it is.
fn covering([w, h]: [f32; 2], display: (u32, u32)) -> (u32, u32) {
    let (dw, dh) = (display.0 as f32, display.1 as f32);
    let part = (dw / w).max(dh / h).min(1.);
    let [w, h] = [w, h].map(|x| (x * part).round().max(2.) as u32);
    (w, h)
}

/// Decodes a file over and over, as long as somebody takes the pictures.
fn decode(device: ID3D11Device, part: Part, to: &SyncSender<Sent<Result<Frame>>>) -> Result<()> {
    let _com = ComMf::init()?;
    // SAFETY: Plain calls on living objects.
    let (context, stream) = unsafe {
        let stream: IStream = part.into();
        let stream = MFCreateMFByteStreamOnStreamEx(&stream)?;
        (device.GetImmediateContext()?, stream)
    };
    let mut decoder = Decoder::read(device, context, &stream)?;
    let mut last = None;
    while let Some(f) = decoder.read_frame(true)? {
        // A video of a single picture has nothing more to show.
        if last.replace(f.file_hns) == Some(f.file_hns) || to.send(Sent(Ok(f))).is_err() {
            break;
        }
    }
    Ok(())
}

impl Film {
    /// Plays `len` bytes from `start` of a file in a loop, without sound, as large as the display
    /// needs it. Finds out its size by itself when it is not given.
    pub fn open(
        gpu: &Gpu,
        (file, start, len): (File, u64, u64),
        size: Option<[f32; 2]>,
        display: (u32, u32),
    ) -> Result<Film> {
        let part = Part {
            file,
            start,
            len,
            at: AtomicU64::new(0),
        };
        // SAFETY: Plain calls on living objects. Media Foundation stays open for as long as the
        // process runs, because the pictures can outlive the thread that made them.
        unsafe {
            MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET)?;
            let shared = gpu.device.cast::<ID3D11Multithread>()?;
            let _ = shared.SetMultithreadProtected(true);
        }
        let (to, pictures) = sync_channel(AHEAD);
        let device = Sent(gpu.device.clone());
        let work = move || {
            if let Err(e) = decode(device.take(), part, &to) {
                let _ = to.send(Sent(Err(e)));
            }
        };
        let thread = std::thread::Builder::new().name("naptop-film".into());
        thread.spawn(work).map_err(|_| Error::from_thread())?;
        let empty = picture_desc((1, 1), DXGI_FORMAT_B8G8R8A8_UNORM, 1);
        Ok(Film {
            pictures,
            next: None,
            out: None,
            view: gpu.texture(&empty, None)?.1,
            started: false,
            playing: Cell::new(true),
            full: size.unwrap_or([display.0 as f32, display.1 as f32]),
            known: size.is_some(),
            display,
            at: 0,
            end: 0,
        })
    }

    /// Lets `step` seconds pass. False when the picture is still the last one.
    pub fn step(&mut self, gpu: &Gpu, step: f32) -> Result<bool> {
        if self.started && self.playing.get() {
            self.at += (f64::from(step) * 1e7) as i64;
        }
        let mut new = None;
        loop {
            let f = match self.next.take() {
                Some(f) => f,
                None => match self.pictures.try_recv() {
                    Ok(f) => f.take()?,
                    Err(_) => {
                        // It waits for a slow decoder, or it would have to catch up in leaps.
                        self.at = self.at.min(self.end);
                        break;
                    }
                },
            };
            if self.started && f.timeline_hns > self.at {
                self.next = Some(f);
                break;
            }
            self.started = true;
            self.end = f.timeline_hns + f.fmt.frame_hns();
            new = Some(f);
        }
        let Some(f) = new else { return Ok(false) };
        let (processor, view) = match &mut self.out {
            Some(out) => out,
            None => {
                if !self.known {
                    let (w, h) = f.fmt.size();
                    self.full = [w as f32, h as f32];
                }
                let room = covering(self.full, self.display);
                let desc = picture_desc(room, DXGI_FORMAT_B8G8R8A8_UNORM, 1);
                let (texture, view) = gpu.texture(&desc, None)?;
                self.view = view;
                let size = (desc.Width, desc.Height);
                let (device, context) = (&gpu.device, &gpu.context);
                let p = Processor::new(device, context, f.fmt, size, Fit::Stretch)?;
                let view = p.output_view(&texture)?;
                self.out.insert((p, view))
            }
        };
        processor.blt(&f, view)?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::super::gpu::Card;
    use super::*;
    use std::path::Path;
    use std::time::{Duration, Instant};

    fn open(gpu: &Gpu, name: &str, start: u64) -> Film {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
        let mut path = root.join("samples").join(name);
        if start > 0 {
            // As in the files of a wallpaper, where a video lies between other things.
            let mut all = vec![7; start as usize];
            all.extend(std::fs::read(&path).unwrap());
            all.extend([7; 100]);
            path = root.join("test-files").join("inside.bin");
            std::fs::create_dir_all(root.join("test-files")).unwrap();
            std::fs::write(&path, all).unwrap();
        }
        let file = File::open(path).unwrap();
        let len = file.metadata().unwrap().len() - start - if start > 0 { 100 } else { 0 };
        Film::open(gpu, (file, start, len), None, (640, 360)).unwrap()
    }

    /// Lets time pass until there is a new picture.
    fn wait(film: &mut Film, gpu: &Gpu, step: f32) -> Result<()> {
        let begun = Instant::now();
        while !film.step(gpu, step)? {
            assert!(begun.elapsed() < Duration::from_secs(10), "no picture");
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(())
    }

    #[test]
    #[ignore = "needs a graphics card and target/samples"]
    fn a_video_follows_the_time_of_its_wallpaper() {
        let gpu = Gpu::new(Card::Usual).unwrap();
        let mut film = open(&gpu, "60.mp4", 1000);
        assert_eq!(film.full, [640., 360.]);
        wait(&mut film, &gpu, 0.).unwrap();
        assert!(film.started && film.full[0] > 640., "{:?}", film.full);
        // It is longer than the file, so it also begins again.
        let begun = film.at;
        for _ in 0..400 {
            film.step(&gpu, 1. / 30.).unwrap();
            std::thread::sleep(Duration::from_millis(12));
        }
        let played = (film.at - begun) as f64 / 1e7;
        assert!((12.0..13.4).contains(&played), "{played}");
        assert!((film.at - film.end).abs() < 400_000);
        // Paused it keeps its picture and its place.
        film.playing.set(false);
        let at = film.at;
        for _ in 0..20 {
            assert!(!film.step(&gpu, 0.1).unwrap());
            std::thread::sleep(Duration::from_millis(5));
        }
        film.playing.set(true);
        assert!(film.at == at && film.step(&gpu, 0.05).unwrap());
    }

    #[test]
    #[ignore = "needs a graphics card and target/samples"]
    fn a_video_can_be_turned_or_still_or_broken() {
        let gpu = Gpu::new(Card::Usual).unwrap();
        let mut film = open(&gpu, "xoay.mp4", 0);
        wait(&mut film, &gpu, 0.).unwrap();
        assert!(film.full[1] > film.full[0], "{:?}", film.full);
        let mut film = open(&gpu, "still.mp4", 0);
        wait(&mut film, &gpu, 0.).unwrap();
        std::thread::sleep(Duration::from_millis(200));
        assert!(!film.step(&gpu, 0.1).unwrap() && !film.step(&gpu, 0.1).unwrap());
        let mut film = open(&gpu, "hỏng.mp4", 0);
        assert!(wait(&mut film, &gpu, 0.).is_err());
        assert!(!film.step(&gpu, 0.1).unwrap() && !film.started);
    }
}
