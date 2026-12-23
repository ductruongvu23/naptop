#![allow(unsafe_code)]

use crate::coverage::Rect;
use crate::look::{Fit, cover_crop};
use crate::player::WM_PLAYER;
use crate::still::Still;
use std::collections::VecDeque;
use std::ffi::c_void;
use std::mem::{ManuallyDrop, size_of};
use std::ptr::{copy_nonoverlapping, null_mut};
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows_core::{GUID, HSTRING, IUnknown, Interface, Result};

pub(crate) const EV_SHOWN: u32 = 1;
pub(crate) const EV_CLOSED: u32 = 2;
pub(crate) const EV_FAILED: u32 = 3;

pub(crate) const CMD_PLAY: u8 = 0;
pub(crate) const CMD_PAUSE: u8 = 1;
pub(crate) const CMD_CLOSE: u8 = 2;
pub(crate) const CMD_STOP: u8 = 3;

const VIDEO_STREAM: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
const QUEUE_DEPTH: usize = 3;
const MAX_SEEK_FORWARD: Duration = Duration::from_millis(400);
/// Frames that are asked for sooner than this after one another are a burst.
const BURST: Duration = Duration::from_millis(5);

#[cfg(test)]
pub(crate) static LIVE_WORKERS: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

// SAFETY: DXGI swap chains are free-threaded COM objects safe to hand to DirectComposition.
struct SendUnknown(IUnknown);
unsafe impl Send for SendUnknown {}

struct OwnedHandle(HANDLE);
// SAFETY: Win32 Event and WaitableTimer handles are thread-safe kernel objects.
unsafe impl Send for OwnedHandle {}
unsafe impl Sync for OwnedHandle {}
impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: Closing our owned kernel handle.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}

struct Shared {
    cmd: AtomicU8,
    wake: OwnedHandle,
    pos_bits: AtomicU64,
    handoff: Mutex<(Option<SendUnknown>, Option<Still>)>,
}

impl Shared {
    fn cmd(&self) -> u8 {
        self.cmd.load(Ordering::Acquire)
    }
}

pub(crate) struct Worker {
    pub(crate) token: usize,
    shared: Arc<Shared>,
}

impl Worker {
    pub(crate) fn spawn(
        token: usize,
        notify: HWND,
        monitor: HMONITOR,
        screen: (u32, u32),
        path: String,
        fit: Fit,
        start_at: f64,
    ) -> Result<Self> {
        // SAFETY: Creating an unnamed auto-reset event for waking the worker thread.
        let wake = OwnedHandle(unsafe { CreateEventW(None, false, false, None)? });
        let shared = Arc::new(Shared {
            cmd: AtomicU8::new(CMD_PLAY),
            wake,
            pos_bits: AtomicU64::new(start_at.to_bits()),
            handoff: Mutex::new((None, None)),
        });
        let (ws, notify_raw, monitor_raw) =
            (Arc::clone(&shared), notify.0 as usize, monitor.0 as isize);
        #[cfg(test)]
        LIVE_WORKERS.fetch_add(1, Ordering::SeqCst);
        if thread::Builder::new()
            .name(format!("naptop-video-{token}"))
            .spawn(move || {
                let monitor = HMONITOR(monitor_raw as *mut c_void);
                let to = (monitor, screen, fit);
                worker_main(token, notify_raw, to, &path, start_at, &ws);
            })
            .is_err()
        {
            #[cfg(test)]
            LIVE_WORKERS.fetch_sub(1, Ordering::SeqCst);
            return Err(windows_core::Error::from_thread());
        }
        Ok(Self { token, shared })
    }

    pub(crate) fn send(&self, next: u8) {
        let mut cur = self.shared.cmd.load(Ordering::Relaxed);
        loop {
            if cur == CMD_STOP || (cur == CMD_CLOSE && next != CMD_STOP) {
                return;
            }
            match self.shared.cmd.compare_exchange_weak(
                cur,
                next,
                Ordering::SeqCst,
                Ordering::Relaxed,
            ) {
                Ok(_) => break,
                Err(v) => cur = v,
            }
        }
        // SAFETY: Signaling our owned event wakes the worker immediately.
        let _ = unsafe { SetEvent(self.shared.wake.0) };
    }

    pub(crate) fn position(&self) -> f64 {
        f64::from_bits(self.shared.pos_bits.load(Ordering::Relaxed))
    }
    pub(crate) fn take_swapchain(&self) -> Option<IUnknown> {
        self.shared.handoff.lock().ok()?.0.take().map(|s| s.0)
    }
    pub(crate) fn take_still(&self) -> Option<Still> {
        self.shared.handoff.lock().ok()?.1.take()
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.send(CMD_STOP);
    }
}

/// Which part of the video is seen, and where on the display it lies. The rest stays black.
fn place(ap: Rect, rotation: u32, screen: (u32, u32), fit: Fit) -> (Rect, Rect) {
    let whole = Rect::new(0, 0, screen.0 as i32, screen.1 as i32);
    let (w, h) = match rotation % 180 {
        90 => (ap.size().1, ap.size().0),
        _ => ap.size(),
    };
    match fit {
        Fit::Cover => (source_crop_rect(ap, rotation, screen), whole),
        Fit::Contain if w > 0 && h > 0 => {
            let (sw, sh) = (f64::from(screen.0), f64::from(screen.1));
            let scale = (sw / f64::from(w)).min(sh / f64::from(h));
            let size = |x: u32| ((f64::from(x) * scale).round() as i32).max(1);
            let (w, h) = (size(w).min(whole.right), size(h).min(whole.bottom));
            let (x, y) = ((whole.right - w) / 2, (whole.bottom - h) / 2);
            (ap, Rect::new(x, y, x + w, y + h))
        }
        _ => (ap, whole),
    }
}

fn source_crop_rect(ap: Rect, rotation: u32, screen: (u32, u32)) -> Rect {
    let (aw, ah) = ap.size();
    if aw == 0 || ah == 0 || screen.0 == 0 || screen.1 == 0 {
        return ap;
    }
    let rot = rotation % 360;
    let [l, t, r, b] = cover_crop(
        if rot == 90 || rot == 270 {
            (ah, aw)
        } else {
            (aw, ah)
        },
        screen,
    );
    let [sl, st, sr, sb] = match rot {
        90 => [t, 1.0 - r, b, 1.0 - l],
        180 => [1.0 - r, 1.0 - b, 1.0 - l, 1.0 - t],
        270 => [1.0 - b, l, 1.0 - t, r],
        _ => [l, t, r, b],
    };
    let left = ap.left + (sl * aw as f32).round() as i32;
    let top = ap.top + (st * ah as f32).round() as i32;
    let right = (ap.left + (sr * aw as f32).round() as i32)
        .max(left + 1)
        .min(ap.right);
    let bottom = (ap.top + (sb * ah as f32).round() as i32)
        .max(top + 1)
        .min(ap.bottom);
    Rect::new(
        left.clamp(ap.left, right - 1),
        top.clamp(ap.top, bottom - 1),
        right,
        bottom,
    )
}

pub(crate) fn post(notify: usize, token: usize, event: u32, code: i32) {
    let lp = ((u64::from(code as u32) << 32) | u64::from(event)) as isize;
    // SAFETY: Posting WM_PLAYER to the window thread is thread-safe and never blocks.
    let _ = unsafe {
        PostMessageW(
            Some(HWND(notify as *mut c_void)),
            WM_PLAYER,
            WPARAM(token),
            LPARAM(lp),
        )
    };
}

pub(crate) struct ComMf;
impl Drop for ComMf {
    fn drop(&mut self) {
        // SAFETY: Matches successful MFStartup and CoInitializeEx on this thread.
        unsafe {
            let _ = MFShutdown();
            CoUninitialize();
        }
    }
}
impl ComMf {
    pub(crate) fn init() -> Result<Self> {
        // SAFETY: Initializing MTA COM and Media Foundation for this worker thread.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            if let Err(e) = MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET) {
                CoUninitialize();
                return Err(e);
            }
        }
        Ok(Self)
    }
}

fn worker_main(
    token: usize,
    notify: usize,
    to: (HMONITOR, (u32, u32), Fit),
    path: &str,
    at: f64,
    shared: &Shared,
) {
    #[cfg(test)]
    struct ExitGuard;
    #[cfg(test)]
    impl Drop for ExitGuard {
        fn drop(&mut self) {
            LIVE_WORKERS.fetch_sub(1, Ordering::SeqCst);
        }
    }
    #[cfg(test)]
    let _exit = ExitGuard;

    if shared.cmd() == CMD_STOP {
        return;
    }
    let res = ComMf::init().and_then(|_g| run_session(token, notify, to, path, at, shared));
    match res {
        Ok(Some(bmp)) => {
            if let Ok(mut h) = shared.handoff.lock() {
                h.1 = bmp;
            }
            post(notify, token, EV_CLOSED, 0);
        }
        Ok(None) => {}
        Err(err) => match shared.cmd() {
            CMD_STOP => {}
            CMD_CLOSE => post(notify, token, EV_CLOSED, 0),
            _ => post(notify, token, EV_FAILED, err.code().0),
        },
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct VideoFormat {
    dxgi: DXGI_FORMAT,
    coded: (u32, u32),
    aperture: Rect,
    rotation: u32,
    yuv_matrix: u32,
    nominal_range: u32,
    fps_num: u32,
    fps_den: u32,
    default_stride: Option<i32>,
}

impl VideoFormat {
    /// Width and height as they are seen.
    pub(crate) fn size(self) -> (u32, u32) {
        let (w, h) = self.aperture.size();
        if self.rotation % 180 == 90 {
            (h, w)
        } else {
            (w, h)
        }
    }

    pub(crate) fn frame_hns(self) -> i64 {
        if self.fps_num > 0 && self.fps_den > 0 {
            ((10_000_000u128 * u128::from(self.fps_den)) / u128::from(self.fps_num)) as i64
        } else {
            333_333
        }
    }

    fn color_space(self) -> DXGI_COLOR_SPACE_TYPE {
        let full = self.nominal_range == MFNominalRange_0_255.0 as u32;
        let (w, h) = self.aperture.size();
        let mat = match self.yuv_matrix {
            x if x == MFVideoTransferMatrix_BT709.0 as u32 => 709,
            x if x == MFVideoTransferMatrix_BT601.0 as u32 => 601,
            x if x == MFVideoTransferMatrix_BT2020_10.0 as u32
                || x == MFVideoTransferMatrix_BT2020_12.0 as u32 =>
            {
                2020
            }
            // shortcut: HDR (PQ, HLG) is shown without tone mapping and looks pale, map it if people use HDR videos
            _ if w >= 1280 || h >= 720 => 709,
            _ => 601,
        };
        match (mat, full) {
            (709, true) => DXGI_COLOR_SPACE_YCBCR_FULL_G22_LEFT_P709,
            (709, false) => DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709,
            (2020, true) => DXGI_COLOR_SPACE_YCBCR_FULL_G22_LEFT_P2020,
            (2020, false) => DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P2020,
            (_, true) => DXGI_COLOR_SPACE_YCBCR_FULL_G22_LEFT_P601,
            (_, false) => DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P601,
        }
    }
}

pub(crate) struct Frame {
    _sample: Option<IMFSample>,
    tex: ID3D11Texture2D,
    sub: u32,
    pub(crate) timeline_hns: i64,
    pub(crate) file_hns: i64,
    pub(crate) fmt: VideoFormat,
}

fn tex_desc(
    w: u32,
    h: u32,
    format: DXGI_FORMAT,
    usage: D3D11_USAGE,
    bind_flags: u32,
    cpu_access: u32,
) -> D3D11_TEXTURE2D_DESC {
    D3D11_TEXTURE2D_DESC {
        Width: w.max(1),
        Height: h.max(1),
        MipLevels: 1,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: usage,
        BindFlags: bind_flags,
        CPUAccessFlags: cpu_access,
        MiscFlags: 0,
    }
}

fn create_d3d11(monitor: HMONITOR) -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    // SAFETY: Enumerating DXGI adapters to find the monitor's GPU, then creating a video-capable D3D11 device.
    unsafe {
        let mut adapter: Option<IDXGIAdapter> = None;
        if !monitor.is_invalid()
            && let Ok(fac) = CreateDXGIFactory1::<IDXGIFactory1>()
        {
            'outer: for ai in 0u32.. {
                let Ok(a) = fac.EnumAdapters1(ai) else { break };
                for oi in 0u32.. {
                    let Ok(o) = a.EnumOutputs(oi) else { break };
                    if o.GetDesc().is_ok_and(|d| d.Monitor == monitor) {
                        adapter = a.cast().ok();
                        break 'outer;
                    }
                }
            }
        }
        let drv = if adapter.is_some() {
            D3D_DRIVER_TYPE_UNKNOWN
        } else {
            D3D_DRIVER_TYPE_HARDWARE
        };
        let lvls = [
            D3D_FEATURE_LEVEL_11_1,
            D3D_FEATURE_LEVEL_11_0,
            D3D_FEATURE_LEVEL_10_1,
            D3D_FEATURE_LEVEL_10_0,
        ];
        let (mut dev, mut ctx) = (None, None);
        D3D11CreateDevice(
            adapter.as_ref(),
            drv,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
            Some(&lvls),
            D3D11_SDK_VERSION,
            Some(&mut dev),
            None,
            Some(&mut ctx),
        )?;
        let dev = dev.ok_or_else(windows_core::Error::from_thread)?;
        let ctx = ctx.ok_or_else(windows_core::Error::from_thread)?;
        if let Ok(mt) = dev.cast::<ID3D11Multithread>() {
            let _ = mt.SetMultithreadProtected(true);
        }
        Ok((dev, ctx))
    }
}

fn read_format(reader: &IMFSourceReader) -> Result<VideoFormat> {
    let aperture_of = |mt: &IMFMediaType| -> Option<Rect> {
        let mut buf = [0u8; size_of::<MFVideoArea>()];
        // SAFETY: Reading the 16-byte MFVideoArea blob when present.
        unsafe {
            mt.GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, &mut buf, None)
                .ok()?
        };
        // SAFETY: `buf` is exactly `size_of::<MFVideoArea>()` bytes and read unaligned.
        let a: MFVideoArea = unsafe { std::ptr::read_unaligned(buf.as_ptr().cast()) };
        (a.Area.cx > 0 && a.Area.cy > 0).then(|| {
            let (l, t) = (i32::from(a.OffsetX.value), i32::from(a.OffsetY.value));
            Rect::new(l, t, l + a.Area.cx, t + a.Area.cy)
        })
    };
    // SAFETY: Querying decoded and native stream media types for size, aperture, rotation, and color tags.
    unsafe {
        let cur = reader.GetCurrentMediaType(VIDEO_STREAM)?;
        let nat = reader.GetNativeMediaType(VIDEO_STREAM, 0).ok();
        let sub = cur.GetGUID(&MF_MT_SUBTYPE)?;
        let dxgi = if sub == MFVideoFormat_NV12 {
            DXGI_FORMAT_NV12
        } else if sub == MFVideoFormat_P010 {
            DXGI_FORMAT_P010
        } else {
            DXGI_FORMAT_YUY2
        };
        let sz = cur.GetUINT64(&MF_MT_FRAME_SIZE)?;
        let (cw, ch) = ((sz >> 32) as u32, sz as u32);
        let ap = aperture_of(&cur)
            .or_else(|| nat.as_ref().and_then(aperture_of))
            .map(|a| {
                Rect::new(
                    a.left.clamp(0, cw as i32),
                    a.top.clamp(0, ch as i32),
                    a.right.clamp(0, cw as i32),
                    a.bottom.clamp(0, ch as i32),
                )
            })
            .filter(|a| a.right > a.left && a.bottom > a.top)
            .unwrap_or_else(|| Rect::new(0, 0, cw as i32, ch as i32));
        let u32a = |k: &GUID| {
            cur.GetUINT32(k)
                .ok()
                .or_else(|| nat.as_ref().and_then(|n| n.GetUINT32(k).ok()))
                .unwrap_or(0)
        };
        let fps = cur
            .GetUINT64(&MF_MT_FRAME_RATE)
            .ok()
            .or_else(|| {
                nat.as_ref()
                    .and_then(|n| n.GetUINT64(&MF_MT_FRAME_RATE).ok())
            })
            .unwrap_or(0);
        Ok(VideoFormat {
            dxgi,
            coded: (cw, ch),
            aperture: ap,
            rotation: u32a(&MF_MT_VIDEO_ROTATION) % 360,
            yuv_matrix: u32a(&MF_MT_YUV_MATRIX),
            nominal_range: u32a(&MF_MT_VIDEO_NOMINAL_RANGE),
            fps_num: (fps >> 32) as u32,
            fps_den: fps as u32,
            default_stride: cur.GetUINT32(&MF_MT_DEFAULT_STRIDE).ok().map(|v| v as i32),
        })
    }
}

pub(crate) struct Processor {
    vdev: ID3D11VideoDevice,
    vctx: ID3D11VideoContext,
    vctx1: ID3D11VideoContext1,
    enm: ID3D11VideoProcessorEnumerator,
    vp: ID3D11VideoProcessor,
    coded: (u32, u32),
    dst: (u32, u32),
    fit: Fit,
    configured: Option<VideoFormat>,
}

impl Processor {
    pub(crate) fn new(
        dev: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
        fmt: VideoFormat,
        dst: (u32, u32),
        fit: Fit,
    ) -> Result<Self> {
        Self::build(dev.cast()?, ctx.cast()?, ctx.cast()?, fmt, dst, fit)
    }

    fn build(
        vdev: ID3D11VideoDevice,
        vctx: ID3D11VideoContext,
        vctx1: ID3D11VideoContext1,
        fmt: VideoFormat,
        dst: (u32, u32),
        fit: Fit,
    ) -> Result<Self> {
        let rate = DXGI_RATIONAL {
            Numerator: fmt.fps_num.max(30),
            Denominator: fmt.fps_den.max(1),
        };
        let desc = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputFrameRate: rate,
            InputWidth: fmt.coded.0.max(1),
            InputHeight: fmt.coded.1.max(1),
            OutputFrameRate: rate,
            OutputWidth: dst.0.max(1),
            OutputHeight: dst.1.max(1),
            Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
        };
        // SAFETY: Creating video processor enumerator and instance from valid content descriptor.
        let (enm, vp) = unsafe {
            let e = vdev.CreateVideoProcessorEnumerator(&desc)?;
            let v = vdev.CreateVideoProcessor(&e, 0)?;
            (e, v)
        };
        Ok(Self {
            vdev,
            vctx,
            vctx1,
            enm,
            vp,
            coded: fmt.coded,
            dst,
            fit,
            configured: None,
        })
    }

    pub(crate) fn output_view(
        &self,
        target: &ID3D11Texture2D,
    ) -> Result<ID3D11VideoProcessorOutputView> {
        let d = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
            ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 {
                Texture2D: D3D11_TEX2D_VPOV { MipSlice: 0 },
            },
        };
        let mut out = None;
        // SAFETY: Creating a 2D video processor output view on `target`.
        unsafe {
            self.vdev
                .CreateVideoProcessorOutputView(target, &self.enm, &d, Some(&mut out))?
        };
        out.ok_or_else(windows_core::Error::from_thread)
    }

    pub(crate) fn blt(
        &mut self,
        f: &Frame,
        out_view: &ID3D11VideoProcessorOutputView,
    ) -> Result<()> {
        if self.coded != f.fmt.coded {
            *self = Self::build(
                self.vdev.clone(),
                self.vctx.clone(),
                self.vctx1.clone(),
                f.fmt,
                self.dst,
                self.fit,
            )?;
        }
        if self.configured != Some(f.fmt) {
            let native = |r: Rect| RECT {
                left: r.left,
                top: r.top,
                right: r.right,
                bottom: r.bottom,
            };
            let (src, dst) = place(f.fmt.aperture, f.fmt.rotation, self.dst, self.fit);
            let (src, dst) = (native(src), native(dst));
            let all = native(Rect::new(0, 0, self.dst.0 as i32, self.dst.1 as i32));
            let rot = match f.fmt.rotation % 360 {
                90 => D3D11_VIDEO_PROCESSOR_ROTATION_90,
                180 => D3D11_VIDEO_PROCESSOR_ROTATION_180,
                270 => D3D11_VIDEO_PROCESSOR_ROTATION_270,
                _ => D3D11_VIDEO_PROCESSOR_ROTATION_IDENTITY,
            };
            // SAFETY: Configuring crop, rotation, color space, opaque alpha, and disabling auto-processing.
            unsafe {
                self.vctx
                    .VideoProcessorSetStreamAutoProcessingMode(&self.vp, 0, false);
                self.vctx.VideoProcessorSetStreamFrameFormat(
                    &self.vp,
                    0,
                    D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
                );
                self.vctx
                    .VideoProcessorSetStreamSourceRect(&self.vp, 0, true, Some(&src));
                self.vctx
                    .VideoProcessorSetStreamDestRect(&self.vp, 0, true, Some(&dst));
                self.vctx
                    .VideoProcessorSetOutputTargetRect(&self.vp, true, Some(&all));
                self.vctx.VideoProcessorSetStreamRotation(
                    &self.vp,
                    0,
                    rot != D3D11_VIDEO_PROCESSOR_ROTATION_IDENTITY,
                    rot,
                );
                self.vctx.VideoProcessorSetOutputAlphaFillMode(
                    &self.vp,
                    D3D11_VIDEO_PROCESSOR_ALPHA_FILL_MODE_OPAQUE,
                    0,
                );
                self.vctx1
                    .VideoProcessorSetStreamColorSpace1(&self.vp, 0, f.fmt.color_space());
                self.vctx1.VideoProcessorSetOutputColorSpace1(
                    &self.vp,
                    DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709,
                );
            }
            self.configured = Some(f.fmt);
        }
        let d = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
            FourCC: 0,
            ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
                Texture2D: D3D11_TEX2D_VPIV {
                    MipSlice: 0,
                    ArraySlice: f.sub,
                },
            },
        };
        let mut iv = None;
        // SAFETY: Creating input view, running VideoProcessorBlt, and releasing the ManuallyDrop COM ref.
        unsafe {
            self.vdev
                .CreateVideoProcessorInputView(&f.tex, &self.enm, &d, Some(&mut iv))?;
            let mut s = [D3D11_VIDEO_PROCESSOR_STREAM {
                Enable: true.into(),
                pInputSurface: ManuallyDrop::new(iv),
                ..Default::default()
            }];
            let r = self.vctx.VideoProcessorBlt(&self.vp, out_view, 0, &s);
            ManuallyDrop::drop(&mut s[0].pInputSurface);
            r
        }
    }
}

/// Bytes a frame in system memory takes up, or None when pitch and size cannot belong together.
fn frame_bytes(format: DXGI_FORMAT, (w, h): (u32, u32), pitch: i32) -> Option<usize> {
    let row = match format {
        DXGI_FORMAT_P010 | DXGI_FORMAT_YUY2 => w.checked_mul(2)?,
        _ => w,
    };
    let rows = match format {
        DXGI_FORMAT_YUY2 => h,
        _ => h.checked_add(h.div_ceil(2))?, // the chroma rows follow the luma rows
    };
    let pitch = u32::try_from(pitch).ok().filter(|&p| p >= row)?;
    (pitch as usize)
        .checked_mul(rows.checked_sub(1)? as usize)?
        .checked_add(row as usize)
}

pub(crate) struct Decoder {
    dev: ID3D11Device,
    ctx: ID3D11DeviceContext,
    _mgr: IMFDXGIDeviceManager,
    reader: IMFSourceReader,
    fmt: VideoFormat,
    loop_base: i64,
    round_start: Option<i64>,
    last_end: i64,
    asked: Instant,
    /// Where the card is decoding, a small picture that waits for it, and the event after that.
    last: Option<(ID3D11Texture2D, u32)>,
    corner: Option<ID3D11Texture2D>,
    done: OwnedHandle,
}

impl Decoder {
    pub(crate) fn open(monitor: HMONITOR, path: &str) -> Result<Self> {
        let (dev, ctx) = create_d3d11(monitor)?;
        // SAFETY: Opening an existing file for reading.
        let stream = unsafe {
            MFCreateFile(
                MF_ACCESSMODE_READ,
                MF_OPENMODE_FAIL_IF_NOT_EXIST,
                MF_FILEFLAGS_NONE,
                &HSTRING::from(path),
            )?
        };
        Self::read(dev, ctx, &stream)
    }

    /// Decodes on a card that is open already and lets several threads use it.
    pub(crate) fn read(
        dev: ID3D11Device,
        ctx: ID3D11DeviceContext,
        stream: &IMFByteStream,
    ) -> Result<Self> {
        let (mut tok, mut mgr, mut attrs) = (0u32, None, None);
        // SAFETY: Binding the DXGI manager, selecting only the first video stream, and negotiating YUV output.
        let (mgr, reader) = unsafe {
            MFCreateDXGIDeviceManager(&mut tok, &mut mgr)?;
            let mgr = mgr.ok_or_else(windows_core::Error::from_thread)?;
            mgr.ResetDevice(&dev, tok)?;
            MFCreateAttributes(&mut attrs, 4)?;
            let attrs = attrs.ok_or_else(windows_core::Error::from_thread)?;
            attrs.SetUnknown(&MF_SOURCE_READER_D3D_MANAGER, &mgr)?;
            attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
            let reader = MFCreateSourceReaderFromByteStream(stream, Some(&attrs))?;
            reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
            reader.SetStreamSelection(VIDEO_STREAM, true)?;
            let mut ok = Err(windows_core::Error::empty());
            for sub in [MFVideoFormat_NV12, MFVideoFormat_P010, MFVideoFormat_YUY2] {
                let mt = MFCreateMediaType()?;
                mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                mt.SetGUID(&MF_MT_SUBTYPE, &sub)?;
                ok = reader.SetCurrentMediaType(VIDEO_STREAM, None, &mt);
                if ok.is_ok() {
                    break;
                }
            }
            ok?;
            // A decoder that holds nothing back needs up to 50 MB less for a 4K video.
            // shortcut: only H.264, whose pictures were compared, add the others when their decoders are at hand
            let lean = reader
                .GetNativeMediaType(VIDEO_STREAM, 0)
                .and_then(|t| t.GetGUID(&MF_MT_SUBTYPE))
                .is_ok_and(|codec| codec == MFVideoFormat_H264);
            // Raise decoder surface pool so 3 queued frames + 1 last_shown never stall it.
            if let Ok(ex) = reader.cast::<IMFSourceReaderEx>() {
                for i in 0u32.. {
                    let mut mft = None;
                    if ex
                        .GetTransformForStream(VIDEO_STREAM, i, None, &mut mft)
                        .is_err()
                    {
                        break;
                    }
                    let Some(t) = mft else { continue };
                    if lean && let Ok(a) = t.GetAttributes() {
                        let _ = a.SetUINT32(&MF_LOW_LATENCY, 1);
                    }
                    if let Ok(a) = t.GetOutputStreamAttributes(0) {
                        let _ = a.SetUINT32(&MF_SA_MINIMUM_OUTPUT_SAMPLE_COUNT, 8);
                    }
                }
            }
            (mgr, reader)
        };
        let fmt = read_format(&reader)?;
        Ok(Self {
            dev,
            ctx,
            _mgr: mgr,
            reader,
            fmt,
            loop_base: 0,
            round_start: None,
            last_end: 0,
            asked: Instant::now(),
            last: None,
            corner: None,
            // SAFETY: Creating an unnamed auto-reset event.
            done: OwnedHandle(unsafe { CreateEventW(None, false, false, None)? }),
        })
    }

    /// Waits until the card is done with the last frame. Every frame on its way holds a buffer of the
    /// driver, 12 MB for a 4K video, and the driver keeps as many as there ever were at the same time.
    fn settle(&mut self) -> Result<()> {
        let Some((tex, sub)) = self.last.take() else {
            return Ok(());
        };
        // SAFETY: Copying a corner that lies inside both pictures, and waiting for our own event.
        unsafe {
            if self.corner.is_none() {
                let desc = tex_desc(2, 2, self.fmt.dxgi, D3D11_USAGE_DEFAULT, 0, 0);
                self.dev
                    .CreateTexture2D(&desc, None, Some(&mut self.corner))?;
            }
            let to = self.corner.as_ref();
            let to = to.ok_or_else(windows_core::Error::from_thread)?;
            let part = D3D11_BOX {
                right: 2,
                bottom: 2,
                back: 1,
                ..Default::default()
            };
            self.ctx
                .CopySubresourceRegion(to, 0, 0, 0, 0, &tex, sub, Some(&part));
            self.dev
                .cast::<IDXGIDevice2>()?
                .EnqueueSetEvent(self.done.0)?;
            let _ = WaitForSingleObject(self.done.0, 1000);
        }
        Ok(())
    }

    fn seek(&mut self, hns: i64) -> Result<()> {
        let pos = PROPVARIANT::from(hns.max(0));
        // SAFETY: Seeking SourceReader in 100-ns units.
        unsafe { self.reader.SetCurrentPosition(&GUID::zeroed(), &pos) }
    }

    pub(crate) fn read_frame(&mut self, allow_loop: bool) -> Result<Option<Frame>> {
        let mut eofs = 0u32;
        if self.asked.elapsed() < BURST {
            // It only saves memory, so a card that cannot do it plays all the same.
            let _ = self.settle();
        }
        self.asked = Instant::now();
        loop {
            let (mut flags, mut pts, mut sample) = (0u32, 0i64, None);
            // SAFETY: Synchronous video sample read from IMFSourceReader.
            unsafe {
                self.reader.ReadSample(
                    VIDEO_STREAM,
                    0,
                    None,
                    Some(&mut flags),
                    Some(&mut pts),
                    Some(&mut sample),
                )?;
            }
            if (flags & MF_SOURCE_READERF_ERROR.0 as u32) != 0 {
                return Err(windows_core::Error::from_thread());
            }
            if (flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32) != 0 {
                self.fmt = read_format(&self.reader)?;
            }
            if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                if !allow_loop || eofs >= 1 {
                    return Ok(None);
                }
                eofs += 1;
                self.seek(0)?;
                self.loop_base = self.last_end;
                self.round_start = None;
                continue;
            }
            let Some(sample) = sample else { continue };
            // SAFETY: Extracting zero-copy IMFDXGIBuffer texture, or uploading CPU buffer from software decoders.
            let (dur, tex, sub, keep) = unsafe {
                let dur = sample
                    .GetSampleDuration()
                    .ok()
                    .filter(|&d| d > 0)
                    .unwrap_or_else(|| self.fmt.frame_hns());
                let buf = sample.GetBufferByIndex(0)?;
                if let Ok(dxgi) = buf.cast::<IMFDXGIBuffer>() {
                    let mut raw: *mut c_void = null_mut();
                    dxgi.GetResource(&ID3D11Texture2D::IID, &mut raw)?;
                    let tex = ID3D11Texture2D::from_raw(raw);
                    let sub = dxgi.GetSubresourceIndex()?;
                    self.last = Some((tex.clone(), sub));
                    (dur, tex, sub, Some(sample))
                } else {
                    let (w, h) = (self.fmt.coded.0.max(1), self.fmt.coded.1.max(1));
                    let desc = tex_desc(w, h, self.fmt.dxgi, D3D11_USAGE_DEFAULT, 0, 0);
                    let mut t = None;
                    self.dev.CreateTexture2D(&desc, None, Some(&mut t))?;
                    let t = t.ok_or_else(windows_core::Error::from_thread)?;
                    // The size comes from the file's header, the memory from the decoder. A broken
                    // file can make them disagree, and Direct3D would read past the end.
                    let upload = |p: *const u8, pitch: i32, len: usize| -> Result<()> {
                        let need = frame_bytes(self.fmt.dxgi, (w, h), pitch);
                        if p.is_null() || need.is_none_or(|n| n > len) {
                            return Err(MF_E_BUFFERTOOSMALL.into());
                        }
                        self.ctx
                            .UpdateSubresource(&t, 0, None, p.cast(), pitch as u32, 0);
                        Ok(())
                    };
                    let cbuf = sample.ConvertToContiguousBuffer()?;
                    if let Ok(b2d) = cbuf.cast::<IMF2DBuffer2>() {
                        let (mut p, mut pitch) = (null_mut(), 0i32);
                        let (mut start, mut len) = (null_mut(), 0u32);
                        b2d.Lock2DSize(
                            MF2DBuffer_LockFlags_Read,
                            &mut p,
                            &mut pitch,
                            &mut start,
                            &mut len,
                        )?;
                        let before = (p as usize).saturating_sub(start as usize);
                        let done = upload(p, pitch, (len as usize).saturating_sub(before));
                        let _ = b2d.Unlock2D();
                        done?;
                    } else {
                        let (mut p, mut len) = (null_mut(), 0u32);
                        let tight = match self.fmt.dxgi {
                            DXGI_FORMAT_P010 | DXGI_FORMAT_YUY2 => w.saturating_mul(2),
                            _ => w,
                        };
                        let pitch = self.fmt.default_stride.filter(|&s| s > 0);
                        cbuf.Lock(&mut p, None, Some(&mut len))?;
                        let done = upload(p, pitch.unwrap_or(tight as i32), len as usize);
                        let _ = cbuf.Unlock();
                        done?;
                    }
                    (dur, t, 0, None)
                }
            };
            let start = *self.round_start.get_or_insert(pts);
            let timeline_hns = self.loop_base + (pts - start).max(0);
            self.last_end = timeline_hns + dur;
            return Ok(Some(Frame {
                _sample: keep,
                tex,
                sub,
                timeline_hns,
                file_hns: pts.max(0),
                fmt: self.fmt,
            }));
        }
    }
}

fn copy_blt_bgra(
    dev: &ID3D11Device,
    ctx: &ID3D11DeviceContext,
    proc: &mut Processor,
    f: &Frame,
    size: (u32, u32),
    dst: &mut [u8],
) -> Result<()> {
    let (w, h) = (size.0.max(1), size.1.max(1));
    if dst.len() < w as usize * h as usize * 4 {
        return Err(E_INVALIDARG.into());
    }
    let rt_d = tex_desc(
        w,
        h,
        DXGI_FORMAT_B8G8R8A8_UNORM,
        D3D11_USAGE_DEFAULT,
        D3D11_BIND_RENDER_TARGET.0 as u32,
        0,
    );
    let st_d = tex_desc(
        w,
        h,
        DXGI_FORMAT_B8G8R8A8_UNORM,
        D3D11_USAGE_STAGING,
        0,
        D3D11_CPU_ACCESS_READ.0 as u32,
    );
    let (mut rt, mut st) = (None, None);
    // SAFETY: Blitting frame to BGRA render target, staging to CPU, and copying rows into `dst`.
    unsafe {
        dev.CreateTexture2D(&rt_d, None, Some(&mut rt))?;
        dev.CreateTexture2D(&st_d, None, Some(&mut st))?;
        let (rt, st) = (
            rt.ok_or_else(windows_core::Error::from_thread)?,
            st.ok_or_else(windows_core::Error::from_thread)?,
        );
        let view = proc.output_view(&rt)?;
        proc.blt(f, &view)?;
        ctx.CopyResource(&st, &rt);
        let mut m = D3D11_MAPPED_SUBRESOURCE::default();
        ctx.Map(&st, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
        let (ds, ss) = ((w as usize) * 4, m.RowPitch as usize);
        for row in 0..(h as usize) {
            let to = dst.as_mut_ptr().add(row * ds);
            copy_nonoverlapping((m.pData as *const u8).add(row * ss), to, ds);
        }
        ctx.Unmap(&st, 0);
    }
    Ok(())
}

fn last_picture(
    dev: &ID3D11Device,
    ctx: &ID3D11DeviceContext,
    proc: &mut Processor,
    f: &Frame,
    size: (u32, u32),
) -> Result<Still> {
    let mut still = Still::new(size)?;
    copy_blt_bgra(dev, ctx, proc, f, size, still.pixels())?;
    Ok(still)
}

fn run_session(
    token: usize,
    notify: usize,
    (monitor, screen, fit): (HMONITOR, (u32, u32), Fit),
    path: &str,
    at: f64,
    sh: &Shared,
) -> Result<Option<Option<Still>>> {
    if sh.cmd() == CMD_STOP {
        return Ok(None);
    }
    let mut dec = Decoder::open(monitor, path)?;
    if sh.cmd() >= CMD_CLOSE {
        return Ok((sh.cmd() == CMD_CLOSE).then_some(None));
    }

    let sc_desc = DXGI_SWAP_CHAIN_DESC1 {
        Width: screen.0.max(1),
        Height: screen.1.max(1),
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
        BufferCount: 2,
        Scaling: DXGI_SCALING_STRETCH,
        SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
        AlphaMode: DXGI_ALPHA_MODE_IGNORE,
        ..Default::default()
    };
    // SAFETY: Creating flip-model composition swap chain, back buffer 0, and high-res waitable timer.
    let (sc, back_buf, timer): (IDXGISwapChain1, ID3D11Texture2D, OwnedHandle) = unsafe {
        let fac: IDXGIFactory2 = dec.dev.cast::<IDXGIDevice>()?.GetAdapter()?.GetParent()?;
        let sc = fac.CreateSwapChainForComposition(&dec.dev, &sc_desc, None)?;
        let bb = sc.GetBuffer(0)?;
        let t = CreateWaitableTimerExW(
            None,
            None,
            CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
            TIMER_ALL_ACCESS.0,
        )
        .or_else(|_| CreateWaitableTimerExW(None, None, 0, TIMER_ALL_ACCESS.0))?;
        (sc, bb, OwnedHandle(t))
    };
    let mut proc = Processor::new(&dec.dev, &dec.ctx, dec.fmt, screen, fit)?;
    let out_view = proc.output_view(&back_buf)?;

    let target_hns = (at.max(0.0) * 10_000_000.0) as i64;
    let first = if target_hns > 0 {
        let _ = dec.seek(target_hns);
        let deadline = Instant::now() + MAX_SEEK_FORWARD;
        let mut best = None;
        loop {
            if sh.cmd() >= CMD_CLOSE {
                return Ok((sh.cmd() == CMD_CLOSE).then_some(None));
            }
            match dec.read_frame(false)? {
                Some(f) => {
                    let hit = f.file_hns + 5_000 >= target_hns;
                    best = Some(f);
                    if hit || Instant::now() >= deadline {
                        break;
                    }
                }
                None => {
                    let _ = dec.seek(0);
                    dec.round_start = None;
                    if best.is_some() {
                        dec.loop_base = dec.last_end;
                        break;
                    }
                    best = dec.read_frame(true)?;
                    break;
                }
            }
        }
        best
    } else {
        dec.read_frame(true)?
    };
    let Some(first) = first else {
        return Err(windows_core::Error::from_thread());
    };
    if sh.cmd() >= CMD_CLOSE {
        return Ok((sh.cmd() == CMD_CLOSE).then_some(None));
    }

    proc.blt(&first, &out_view)?;
    // SAFETY: Presenting first frame immediately and handing the swap chain to the window thread.
    unsafe { sc.Present(0, DXGI_PRESENT(0)).ok()? };
    if let Ok(mut h) = sh.handoff.lock() {
        h.0 = Some(SendUnknown(sc.cast()?));
    }
    post(notify, token, EV_SHOWN, 0);

    sh.pos_bits.store(
        (first.file_hns as f64 / 10_000_000.0).to_bits(),
        Ordering::Relaxed,
    );
    let (mut origin, mut base, mut last_shown) = (Instant::now(), first.timeline_hns, first);
    let mut queue = VecDeque::with_capacity(QUEUE_DEPTH);
    while queue.len() < QUEUE_DEPTH && sh.cmd() < CMD_CLOSE {
        let Some(f) = dec.read_frame(true)? else {
            break;
        };
        queue.push_back(f);
    }

    // One frame only: the next one is the same again, so there is nothing to do but wait.
    let still = queue
        .front()
        .is_some_and(|next| next.file_hns == last_shown.file_hns);

    loop {
        match sh.cmd() {
            CMD_STOP => return Ok(None),
            CMD_CLOSE => {
                return Ok(Some(
                    last_picture(&dec.dev, &dec.ctx, &mut proc, &last_shown, screen).ok(),
                ));
            }
            cmd if still || cmd == CMD_PAUSE => {
                while sh.cmd() == cmd {
                    // SAFETY: Blocking on wake event uses 0% CPU while paused.
                    unsafe {
                        let _ = WaitForSingleObject(sh.wake.0, INFINITE);
                    }
                }
                if let Some(n) = queue.front() {
                    origin = Instant::now();
                    base = n.timeline_hns;
                }
                continue;
            }
            _ => {}
        }
        let due_of = |f: &Frame, o: Instant, b: i64| {
            o + Duration::from_nanos(((f.timeline_hns - b).max(0) as u64) * 100)
        };
        // After sleep or a long stall, go on from here instead of decoding everything that was missed.
        if let Some(f) = queue.front()
            && Instant::now().saturating_duration_since(due_of(f, origin, base))
                > Duration::from_secs(1)
        {
            origin = Instant::now();
            base = f.timeline_hns;
        }
        while queue.len() > 1 && Instant::now() >= due_of(&queue[1], origin, base) {
            let _ = queue.pop_front();
            if let Some(f) = dec.read_frame(true)? {
                queue.push_back(f);
            }
        }
        let Some(frame) = queue.pop_front() else {
            let Some(f) = dec.read_frame(true)? else {
                return Err(windows_core::Error::from_thread());
            };
            queue.push_back(f);
            continue;
        };
        let due = due_of(&frame, origin, base);
        if let Some(rem) = due.checked_duration_since(Instant::now()) {
            let hns = -((rem.as_nanos() / 100).max(1) as i64);
            // SAFETY: Waiting on both high-res timer and command wake event.
            unsafe {
                if SetWaitableTimerEx(timer.0, &hns, 0, None, None, None, 0).is_ok() {
                    let _ = WaitForMultipleObjects(&[sh.wake.0, timer.0], false, INFINITE);
                }
            }
            if sh.cmd() != CMD_PLAY {
                queue.push_front(frame);
                continue;
            }
        }
        proc.blt(&frame, &out_view)?;
        // SAFETY: Presenting to the composition swap chain; DWM composes tear-free on VSync.
        unsafe { sc.Present(0, DXGI_PRESENT(0)).ok()? };
        sh.pos_bits.store(
            (frame.file_hns as f64 / 10_000_000.0).to_bits(),
            Ordering::Relaxed,
        );
        last_shown = frame;
        while queue.len() < QUEUE_DEPTH && sh.cmd() < CMD_CLOSE {
            let Some(f) = dec.read_frame(true)? else {
                break;
            };
            queue.push_back(f);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    fn render_frame_bgra(path: &str, at: f64, size: (u32, u32)) -> Result<Vec<u8>> {
        let _g = ComMf::init()?;
        let mut dec = Decoder::open(HMONITOR::default(), path)?;
        // Anchor to first sample PTS so MP4 B-frame edit-list offsets match ffmpeg's -ss timeline.
        let first = dec
            .read_frame(false)?
            .ok_or_else(windows_core::Error::from_thread)?;
        let target = first.file_hns + (at.max(0.0) * 10_000_000.0) as i64;
        let frame = if target <= first.file_hns + 5_000 {
            first
        } else {
            let _ = dec.seek(target);
            let mut best = Some(first);
            while let Some(f) = dec.read_frame(false)? {
                let hit = f.file_hns + 5_000 >= target;
                best = Some(f);
                if hit {
                    break;
                }
            }
            best.ok_or_else(windows_core::Error::from_thread)?
        };
        let mut proc = Processor::new(&dec.dev, &dec.ctx, frame.fmt, size, Fit::Cover)?;
        let mut out = vec![0u8; (size.0 as usize) * (size.1 as usize) * 4];
        copy_blt_bgra(&dec.dev, &dec.ctx, &mut proc, &frame, size, &mut out)?;
        Ok(out)
    }

    #[test]
    fn frame_size_in_memory_counts_the_chroma_rows() {
        let hd = (1920, 1080);
        // 1080 luma and 540 chroma rows; the last one may end without padding.
        assert_eq!(
            frame_bytes(DXGI_FORMAT_NV12, hd, 2048),
            Some(2048 * 1619 + 1920)
        );
        assert_eq!(
            frame_bytes(DXGI_FORMAT_P010, hd, 3840),
            Some(3840 * 1619 + 3840)
        );
        assert_eq!(
            frame_bytes(DXGI_FORMAT_YUY2, hd, 3840),
            Some(3840 * 1079 + 3840)
        );
        for pitch in [1919, 0, -2048] {
            assert_eq!(frame_bytes(DXGI_FORMAT_NV12, hd, pitch), None);
        }
        assert_eq!(frame_bytes(DXGI_FORMAT_P010, hd, 1920), None);
        assert_eq!(frame_bytes(DXGI_FORMAT_NV12, (0, 0), 16), None);
        assert_eq!(
            frame_bytes(DXGI_FORMAT_P010, (u32::MAX, u32::MAX), i32::MAX),
            None
        );
    }

    #[test]
    #[ignore = "needs a graphics card and target/samples"]
    fn a_single_frame_costs_nothing_and_stays() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/samples/still.mp4");
        let cpu = || {
            let (mut a, mut b, mut kernel, mut user) = Default::default();
            // SAFETY: Reading the CPU time of this process into four local values.
            unsafe { GetProcessTimes(GetCurrentProcess(), &mut a, &mut b, &mut kernel, &mut user) }
                .unwrap();
            let hns = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
            Duration::from_nanos((hns(kernel) + hns(user)) * 100)
        };
        let worker = Worker::spawn(
            1,
            HWND::default(),
            HMONITOR::default(),
            (640, 400),
            path.to_str().unwrap().into(),
            Fit::Cover,
            0.0,
        )
        .unwrap();
        thread::sleep(Duration::from_millis(1500));
        assert!(worker.take_swapchain().is_some(), "nothing shown");
        let before = cpu();
        thread::sleep(Duration::from_secs(3));
        let used = cpu() - before;
        eprintln!("CPU time in 3 s: {used:?}");
        // Seeking and decoding it again and again took 530 ms. The clock has steps of 16 ms, and
        // drivers that earlier tests loaded into this process use a little as well.
        assert!(used < Duration::from_millis(60), "{used:?}");

        worker.send(CMD_CLOSE);
        let end = Instant::now() + Duration::from_secs(2);
        while worker.take_still().is_none() {
            assert!(Instant::now() < end, "no last frame handed over");
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    #[ignore = "needs a graphics card and target/samples"]
    fn a_burst_of_frames_leaves_no_buffers_behind() {
        use windows::Win32::System::ProcessStatus::*;
        let memory = || {
            let mut m = PROCESS_MEMORY_COUNTERS::default();
            let size = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
            // SAFETY: Reading the memory use of this process into a local value.
            unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut m, size) }.unwrap();
            m.PagefileUsage >> 20
        };
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/samples/60.mp4");
        let _g = ComMf::init().unwrap();
        let mut dec = Decoder::open(HMONITOR::default(), path.to_str().unwrap()).unwrap();
        dec.read_frame(true).unwrap();
        let before = memory();
        for _ in 0..100 {
            dec.read_frame(true).unwrap();
        }
        let more = memory().saturating_sub(before);
        eprintln!("{more} MB more after a burst");
        // It was 62 MB without waiting for the card.
        assert!(more < 30, "{more} MB");
    }

    #[test]
    fn crop_rect_handles_all_four_rotations() {
        let land = Rect::new(0, 0, 1920, 1080);
        assert_eq!(
            source_crop_rect(land, 0, (1920, 1200)),
            Rect::new(96, 0, 1824, 1080)
        );
        assert_eq!(
            source_crop_rect(land, 180, (1920, 1200)),
            Rect::new(96, 0, 1824, 1080)
        );
        assert_eq!(
            source_crop_rect(land, 90, (1920, 1080)),
            Rect::new(656, 0, 1264, 1080)
        );
        assert_eq!(
            source_crop_rect(land, 270, (1920, 1080)),
            Rect::new(656, 0, 1264, 1080)
        );
        let port = Rect::new(0, 0, 1080, 1920);
        assert_eq!(
            source_crop_rect(port, 90, (1920, 1200)),
            Rect::new(0, 96, 1080, 1824)
        );
        assert_eq!(
            source_crop_rect(port, 270, (1920, 1200)),
            Rect::new(0, 96, 1080, 1824)
        );
        let shifted = Rect::new(16, 8, 1936, 1088);
        assert_eq!(
            source_crop_rect(shifted, 0, (1920, 1200)),
            Rect::new(112, 8, 1840, 1088)
        );
        assert_eq!(
            source_crop_rect(shifted, 90, (1920, 1080)),
            Rect::new(672, 8, 1280, 1088)
        );
    }

    #[test]
    fn a_video_can_also_be_shown_whole_or_stretched() {
        let (land, screen) = (Rect::new(16, 8, 1936, 1088), (1920, 1200));
        let all = Rect::new(0, 0, 1920, 1200);
        let bars = Rect::new(0, 60, 1920, 1140);
        assert_eq!(place(land, 0, screen, Fit::Contain), (land, bars));
        assert_eq!(place(land, 0, screen, Fit::Stretch), (land, all));
        let cut = Rect::new(112, 8, 1840, 1088);
        assert_eq!(place(land, 0, screen, Fit::Cover), (cut, all));
        // Filmed with a phone held upright: 1080 wide and 1920 high on the screen.
        let upright = Rect::new(622, 0, 1297, 1200);
        assert_eq!(place(land, 90, screen, Fit::Contain), (land, upright));
        let none = Rect::new(0, 0, 0, 0);
        assert_eq!(place(none, 0, screen, Fit::Contain), (none, all));
    }

    #[test]
    #[ignore]
    fn picture_matches_ffmpeg() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/samples");
        for (sample, ref_name) in [
            ("Cảnh biển #1 100%.mp4", "sea.bgra"),
            ("dọc.mp4", "portrait.bgra"),
            ("xoay.mp4", "rotated.bgra"),
            ("mpeg4.mp4", "mpeg4.bgra"),
        ] {
            let reference = fs::read(root.join("refs").join(ref_name)).unwrap();
            let actual =
                render_frame_bgra(root.join(sample).to_str().unwrap(), 1.0, (640, 400)).unwrap();
            assert_eq!(actual.len(), reference.len(), "{sample} byte length");
            let mut sum = [0u64; 3];
            for (a, r) in actual
                .as_chunks::<4>()
                .0
                .iter()
                .zip(reference.as_chunks::<4>().0.iter())
            {
                for c in 0..3 {
                    sum[c] += a[c].abs_diff(r[c]) as u64;
                }
            }
            let means = sum.map(|s| s as f64 / (actual.len() / 4) as f64);
            eprintln!(
                "{sample}: mean diff B={:.2} G={:.2} R={:.2}",
                means[0], means[1], means[2]
            );
            assert!(
                means.into_iter().fold(0.0_f64, f64::max) < 6.0,
                "{sample}: {means:?}"
            );
        }
    }
}
