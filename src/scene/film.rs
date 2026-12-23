//! A video inside a wallpaper: read straight from its place in the file, decoded on the graphics
//! card, with only the picture of this moment kept.
#![allow(unsafe_code)]

use super::gpu::{Gpu, made, picture_desc};
use std::cell::Cell;
use std::ffi::c_void;
use std::fs::File;
use std::os::windows::fs::FileExt;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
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

/// The engine insists on someone to tell its news to. `step` asks it instead.
#[implement(IMFMediaEngineNotify)]
struct Nobody;

impl IMFMediaEngineNotify_Impl for Nobody_Impl {
    fn EventNotify(&self, _: u32, _: usize, _: u32) -> Result<()> {
        Ok(())
    }
}

pub struct Film {
    engine: IMFMediaEngine,
    texture: ID3D11Texture2D,
    pub view: ID3D11ShaderResourceView,
    /// It has shown a picture.
    pub started: Cell<bool>,
    w: u32,
    h: u32,
    /// Its own width and height, and whether they are known yet.
    pub full: [f32; 2],
    known: bool,
    display: (u32, u32),
}

/// As large as the display needs it to be covered, but no larger than it is.
fn covering([w, h]: [f32; 2], display: (u32, u32)) -> (u32, u32) {
    let (dw, dh) = (display.0 as f32, display.1 as f32);
    let part = (dw / w).max(dh / h).min(1.);
    let [w, h] = [w, h].map(|x| (x * part).round().max(2.) as u32);
    (w, h)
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
        let room = size.map_or((2, 2), |s| covering(s, display));
        let desc = picture_desc(room, DXGI_FORMAT_B8G8R8A8_UNORM, 1);
        let (texture, view) = gpu.texture(&desc, None)?;
        let stream: IStream = Part {
            file,
            start,
            len,
            at: AtomicU64::new(0),
        }
        .into();
        // SAFETY: The engine keeps what it needs of these objects, and all pointers are to locals.
        unsafe {
            MFStartup(MF_VERSION, MFSTARTUP_LITE)?;
            let locked = gpu.device.cast::<ID3D11Multithread>()?;
            let _ = locked.SetMultithreadProtected(true);
            let (mut token, mut manager) = (0, None);
            MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
            let manager = made(manager)?;
            manager.ResetDevice(&gpu.device, token)?;
            let mut options = None;
            MFCreateAttributes(&mut options, 3)?;
            let options = made(options)?;
            let nobody: IMFMediaEngineNotify = Nobody.into();
            options.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &nobody)?;
            options.SetUnknown(&MF_MEDIA_ENGINE_DXGI_MANAGER, &manager)?;
            options.SetUINT32(
                &MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT,
                DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32,
            )?;
            let factory: IMFMediaEngineClassFactory =
                CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER)?;
            let film = Film {
                engine: factory.CreateInstance(0, &options)?,
                texture,
                view,
                started: Cell::new(false),
                w: desc.Width,
                h: desc.Height,
                full: size.unwrap_or([display.0 as f32, display.1 as f32]),
                known: size.is_some(),
                display,
            };
            film.engine.SetMuted(true)?;
            film.engine.SetLoop(true)?;
            // The name only tells the engine what kind of file to expect.
            film.engine
                .cast::<IMFMediaEngineEx>()?
                .SetSourceFromByteStream(
                    &MFCreateMFByteStreamOnStreamEx(&stream)?,
                    &BSTR::from("video.mp4"),
                )?;
            film.engine.Play()?;
            Ok(film)
        }
    }

    pub fn play(&self, on: bool) -> Result<()> {
        // SAFETY: A plain call on a living object.
        unsafe {
            if on {
                self.engine.Play()
            } else {
                self.engine.Pause()
            }
        }
    }

    /// Makes room for its pictures as soon as it knows how large they are.
    fn measure(&mut self, gpu: &Gpu) -> Result<()> {
        let (mut w, mut h) = (0, 0);
        // SAFETY: Plain calls with pointers to locals.
        unsafe {
            if self.engine.GetReadyState() < 1 {
                return Ok(());
            }
            self.engine.GetNativeVideoSize(Some(&mut w), Some(&mut h))?;
        }
        if w == 0 || h == 0 {
            return Err(MF_E_INVALIDMEDIATYPE.into());
        }
        self.full = [w as f32, h as f32];
        let room = covering(self.full, self.display);
        let desc = picture_desc(room, DXGI_FORMAT_B8G8R8A8_UNORM, 1);
        (self.texture, self.view) = gpu.texture(&desc, None)?;
        (self.w, self.h) = (desc.Width, desc.Height);
        self.known = true;
        Ok(())
    }

    /// Takes over the picture of this moment. False when it is still the last one.
    pub fn step(&mut self, gpu: &Gpu) -> Result<bool> {
        if !self.known {
            self.measure(gpu)?;
        }
        let all = RECT {
            left: 0,
            top: 0,
            right: self.w as i32,
            bottom: self.h as i32,
        };
        let mut time = 0;
        // SAFETY: The texture belongs to the device that the engine draws with. "No new picture" is
        // not an error for `ok()`, so the raw code is compared.
        unsafe {
            if let Ok(e) = self.engine.GetError() {
                let why = e.GetExtendedErrorCode().err();
                return Err(why.unwrap_or(E_FAIL.into()));
            }
            let tick = Interface::vtable(&self.engine).OnVideoStreamTick;
            let new = tick(self.engine.as_raw(), &mut time) == S_OK;
            if !new || !self.known || self.engine.GetReadyState() < 2 {
                return Ok(false);
            }
            self.engine
                .TransferVideoFrame(&self.texture, None, &all, None)?;
        }
        self.started.set(true);
        Ok(true)
    }
}

impl Drop for Film {
    fn drop(&mut self) {
        // SAFETY: The engine was made in `open` and is not used afterwards.
        unsafe {
            let _ = self.engine.Shutdown();
        }
    }
}
