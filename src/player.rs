#![allow(unsafe_code)]

use crate::desktop::Monitor;
use std::ffi::c_void;
use std::mem::size_of;
use std::path::Path;
use std::ptr::{copy_nonoverlapping, null_mut};
use std::sync::Once;
use std::sync::atomic::{AtomicUsize, Ordering};
use windows::Win32::Foundation::{
    COLORREF, CloseHandle, ERROR_CLASS_ALREADY_EXISTS, HANDLE, HINSTANCE, HMODULE, HWND, LPARAM,
    LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_10_0,
    D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
    D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING, D3D11CreateDevice,
    ID3D11Device, ID3D11Multithread, ID3D11Texture2D,
};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice2, IDCompositionDesktopDevice, IDCompositionTarget,
    IDCompositionVisual2,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter, IDXGIFactory1};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, BitBlt, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, EndPaint, HBITMAP, HGDIOBJ, HMONITOR, InvalidateRect,
    MapWindowPoints, PAINTSTRUCT, SRCCOPY, SelectObject, UpdateWindow,
};
use windows::Win32::Media::MediaFoundation::{
    CLSID_MFMediaEngineClassFactory, IMFByteStream, IMFDXGIDeviceManager,
    IMFMediaEngineClassFactory, IMFMediaEngineEx, IMFMediaEngineNotify, IMFMediaEngineNotify_Impl,
    MF_ACCESSMODE_READ, MF_FILEFLAGS_NONE, MF_MEDIA_ENGINE_CALLBACK, MF_MEDIA_ENGINE_DXGI_MANAGER,
    MF_MEDIA_ENGINE_EVENT_ERROR, MF_MEDIA_ENGINE_EVENT_FIRSTFRAMEREADY,
    MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA, MF_MEDIA_ENGINE_FORCEMUTE,
    MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, MF_MT_MAJOR_TYPE, MF_OPENMODE_FAIL_IF_NOT_EXIST, MFARGB,
    MFCreateAttributes, MFCreateDXGIDeviceManager, MFCreateFile, MFMediaType_Audio,
    MFVideoNormalizedRect,
};
use windows::Win32::System::Com::StructuredStorage::PropVariantToGUID;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, FindWindowExW, GA_PARENT, GWL_STYLE,
    GWLP_USERDATA, GetAncestor, GetWindowLongPtrW, LWA_ALPHA, PostMessageW, RegisterClassW,
    SW_HIDE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
    SWP_SHOWWINDOW, SetLayeredWindowAttributes, SetParent, SetWindowLongPtrW, SetWindowLongW,
    SetWindowPos, ShowWindow, WINDOW_EX_STYLE, WM_APP, WM_ERASEBKGND, WM_PAINT, WNDCLASSW,
    WS_CHILD, WS_CLIPSIBLINGS, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP,
    WS_POPUP, WS_VISIBLE,
};
use windows_core::{BSTR, HSTRING, IUnknown, Interface, Result, implement, w};

pub const WM_PLAYER: u32 = WM_APP + 1;

// Unique across all Player instances so a shared notify HWND can fan out WM_PLAYER safely.
static NEXT_TOKEN: AtomicUsize = AtomicUsize::new(1);

fn next_token() -> usize {
    NEXT_TOKEN.fetch_add(1, Ordering::Relaxed)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signal {
    Shown,
    Failed(i32),
}

pub fn cover_crop(video: (u32, u32), screen: (u32, u32)) -> [f32; 4] {
    if video.0 == 0 || video.1 == 0 || screen.0 == 0 || screen.1 == 0 {
        return [0.0, 0.0, 1.0, 1.0];
    }
    let lhs = u64::from(video.0) * u64::from(screen.1);
    let rhs = u64::from(screen.0) * u64::from(video.1);
    if lhs == rhs {
        return [0.0, 0.0, 1.0, 1.0];
    }
    if lhs > rhs {
        let keep = rhs as f64 / lhs as f64;
        let margin = (1.0 - keep) * 0.5;
        [margin as f32, 0.0, (1.0 - margin) as f32, 1.0]
    } else {
        let keep = lhs as f64 / rhs as f64;
        let margin = (1.0 - keep) * 0.5;
        [0.0, margin as f32, 1.0, (1.0 - margin) as f32]
    }
}

#[implement(IMFMediaEngineNotify)]
struct EngineNotify {
    notify: usize,
    token: usize,
}

impl IMFMediaEngineNotify_Impl for EngineNotify_Impl {
    fn EventNotify(&self, event: u32, param1: usize, param2: u32) -> Result<()> {
        let forward = event == MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA.0 as u32
            || event == MF_MEDIA_ENGINE_EVENT_FIRSTFRAMEREADY.0 as u32
            || event == MF_MEDIA_ENGINE_EVENT_ERROR.0 as u32;
        if forward {
            let code = if event == MF_MEDIA_ENGINE_EVENT_ERROR.0 as u32 && param2 == 0 {
                param1 as u32
            } else {
                param2
            };
            let packed = ((u64::from(code) << 32) | u64::from(event)) as isize;
            let hwnd = HWND(self.notify as *mut c_void);
            // SAFETY: Posting an app message to the owning window handle is thread-safe and never blocks.
            let _ =
                unsafe { PostMessageW(Some(hwnd), WM_PLAYER, WPARAM(self.token), LPARAM(packed)) };
        }
        Ok(())
    }
}

struct ActiveEngine {
    engine: IMFMediaEngineEx,
    _dxgi_manager: IMFDXGIDeviceManager,
    device: ID3D11Device,
    _stream: IMFByteStream,
    start_at: f64,
    src_crop: MFVideoNormalizedRect,
}

impl Drop for ActiveEngine {
    fn drop(&mut self) {
        // SAFETY: Shutting down the Media Engine releases its decoder and worker threads before dropping D3D11.
        let _ = unsafe { self.engine.Shutdown() };
    }
}

pub struct Player {
    hwnd: HWND,
    backdrop: HWND,
    backdrop_after: HWND,
    backdrop_bmp: Option<HBITMAP>,
    notify: HWND,
    monitor_handle: HMONITOR,
    screen_size: (u32, u32),
    dcomp: IDCompositionDesktopDevice,
    _target: IDCompositionTarget,
    root: IDCompositionVisual2,
    current_surface: Option<IUnknown>,
    active: Option<ActiveEngine>,
    token: usize,
    paused: bool,
    last_position: f64,
}

impl Drop for Player {
    fn drop(&mut self) {
        self.active = None;
        self.current_surface = None;
        self.clear_backdrop();
        // SAFETY: `self.hwnd` and `self.backdrop` were created by `Player::new` and are owned exclusively by this `Player`.
        unsafe {
            let _ = DestroyWindow(self.hwnd);
            let _ = DestroyWindow(self.backdrop);
        }
    }
}

unsafe extern "system" fn wallpaper_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: Forwarding all messages to the default window procedure.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

unsafe extern "system" fn backdrop_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_ERASEBKGND {
        return LRESULT(1);
    }
    if msg == WM_PAINT {
        let mut ps = PAINTSTRUCT::default();
        // SAFETY: Standard Win32 WM_PAINT handling for our GDI backdrop window.
        let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
        // SAFETY: Reading the HBITMAP stored in GWLP_USERDATA by `Player::set_backdrop`.
        let raw_bmp = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) };
        if raw_bmp != 0 {
            let hbmp = HBITMAP(raw_bmp as *mut c_void);
            // SAFETY: Creating a temporary memory DC compatible with the paint DC and blitting the DIB.
            let mem_dc = unsafe { CreateCompatibleDC(Some(hdc)) };
            if !mem_dc.is_invalid() {
                // SAFETY: Selecting `hbmp` into `mem_dc`, blitting the damaged region, and restoring the prior object.
                unsafe {
                    let prev = SelectObject(mem_dc, HGDIOBJ(hbmp.0));
                    let x = ps.rcPaint.left;
                    let y = ps.rcPaint.top;
                    let w = ps.rcPaint.right - ps.rcPaint.left;
                    let h = ps.rcPaint.bottom - ps.rcPaint.top;
                    let _ = BitBlt(hdc, x, y, w, h, Some(mem_dc), x, y, SRCCOPY);
                    SelectObject(mem_dc, prev);
                    let _ = DeleteDC(mem_dc);
                }
            }
        }
        // SAFETY: Matching `BeginPaint`.
        let _ = unsafe { EndPaint(hwnd, &ps) };
        return LRESULT(0);
    }
    // SAFETY: Forwarding all other messages to the default window procedure.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn register_window_classes(hinstance: HINSTANCE) -> Result<()> {
    static REGISTER: Once = Once::new();
    let mut err: Option<windows_core::Error> = None;
    REGISTER.call_once(|| {
        for (name, proc) in [
            (
                w!("NaptopWallpaper"),
                wallpaper_wnd_proc
                    as unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
            ),
            (
                w!("NaptopBackdrop"),
                backdrop_wnd_proc
                    as unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
            ),
        ] {
            let wc = WNDCLASSW {
                lpfnWndProc: Some(proc),
                hInstance: hinstance,
                lpszClassName: name,
                ..Default::default()
            };
            // SAFETY: `wc` contains valid static pointers and a valid module handle.
            let atom = unsafe { RegisterClassW(&wc) };
            if atom == 0 {
                let last = windows_core::Error::from_thread();
                if last.code() != ERROR_CLASS_ALREADY_EXISTS.to_hresult() {
                    err = Some(last);
                    break;
                }
            }
        }
    });
    match err {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

fn map_monitor_rect(parent: HWND, monitor: &Monitor) -> (i32, i32, i32, i32) {
    let mut pts = [
        POINT {
            x: monitor.rect.left,
            y: monitor.rect.top,
        },
        POINT {
            x: monitor.rect.right,
            y: monitor.rect.bottom,
        },
    ];
    // SAFETY: `pts` is a valid 2-point slice mapped from screen coordinates into `parent` client space.
    unsafe {
        MapWindowPoints(None, Some(parent), &mut pts);
    }
    let x = pts[0].x;
    let y = pts[0].y;
    let w = (pts[1].x - pts[0].x).max(1);
    let h = (pts[1].y - pts[0].y).max(1);
    (x, y, w, h)
}

fn create_child_window(
    parent: HWND,
    class: windows_core::PCWSTR,
    ex_style: WINDOW_EX_STYLE,
    visible: bool,
    bounds: (i32, i32, i32, i32),
    hinstance: HINSTANCE,
) -> Result<HWND> {
    let (x, y, w, h) = bounds;
    let vis = if visible {
        WS_VISIBLE
    } else {
        Default::default()
    };
    // SAFETY: Creating a child window inside `parent`.
    let direct = unsafe {
        CreateWindowExW(
            ex_style,
            class,
            w!(""),
            WS_CHILD | WS_CLIPSIBLINGS | vis,
            x,
            y,
            w,
            h,
            Some(parent),
            None,
            Some(hinstance),
            None,
        )
    };
    if let Ok(hwnd) = direct
        && !hwnd.is_invalid()
    {
        return Ok(hwnd);
    }

    // Fallback when Windows rejects cross-process WS_CHILD creation directly.
    // SAFETY: Creating a hidden popup window before reparenting it into `parent`.
    let hwnd = unsafe {
        CreateWindowExW(
            ex_style,
            class,
            w!(""),
            WS_POPUP | WS_CLIPSIBLINGS,
            x,
            y,
            w,
            h,
            None,
            None,
            Some(hinstance),
            None,
        )?
    };
    let show_flag = if visible {
        SWP_SHOWWINDOW
    } else {
        Default::default()
    };
    // SAFETY: `hwnd` was just created by this process and `parent` is the target desktop window.
    unsafe {
        let _ = SetParent(hwnd, Some(parent));
        SetWindowLongW(hwnd, GWL_STYLE, (WS_CHILD | WS_CLIPSIBLINGS | vis).0 as i32);
        let _ = SetWindowPos(
            hwnd,
            None,
            x,
            y,
            w,
            h,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED | show_flag,
        );
    }
    Ok(hwnd)
}

fn create_wallpaper_windows(layer: HWND, monitor: &Monitor) -> Result<(HWND, HWND, HWND)> {
    // SAFETY: Retrieving the current executable module handle.
    let module = unsafe { GetModuleHandleW(None)? };
    let hinstance: HINSTANCE = module.into();
    register_window_classes(hinstance)?;

    let vbounds = map_monitor_rect(layer, monitor);
    let video_hwnd = create_child_window(
        layer,
        w!("NaptopWallpaper"),
        WS_EX_NOREDIRECTIONBITMAP | WS_EX_NOACTIVATE,
        true,
        vbounds,
        hinstance,
    )?;

    // On Windows 11 24H2, WorkerW is a child of Progman (which has WS_EX_NOREDIRECTIONBITMAP),
    // so GDI children inside WorkerW are not composited. Hosting the layered rest-frame backdrop
    // directly under Progman's SHELLDLL_DefView sibling keeps it behind icons and above WorkerW.
    // SAFETY: Querying `layer`'s parent and looking for its `SHELLDLL_DefView` child.
    let progman_defview = unsafe {
        let parent = GetAncestor(layer, GA_PARENT);
        if !parent.is_invalid() {
            FindWindowExW(Some(parent), None, w!("SHELLDLL_DefView"), None)
                .ok()
                .filter(|h| !h.is_invalid())
                .map(|defview| (parent, defview))
        } else {
            None
        }
    };

    let (backdrop_parent, backdrop_after, backdrop_ex) = match progman_defview {
        Some((progman, defview)) => (progman, defview, WS_EX_LAYERED | WS_EX_NOACTIVATE),
        None => (layer, video_hwnd, WS_EX_NOACTIVATE),
    };
    let bbounds = map_monitor_rect(backdrop_parent, monitor);
    let (bx, by, bw, bh) = bbounds;
    let backdrop_hwnd = create_child_window(
        backdrop_parent,
        w!("NaptopBackdrop"),
        backdrop_ex,
        false,
        bbounds,
        hinstance,
    )?;
    // SAFETY: Configuring opaque layered alpha (when layered) and initial Z-order below `backdrop_after`.
    unsafe {
        if (backdrop_ex.0 & WS_EX_LAYERED.0) != 0 {
            let _ = SetLayeredWindowAttributes(backdrop_hwnd, COLORREF(0), 255, LWA_ALPHA);
        }
        let _ = SetWindowPos(
            backdrop_hwnd,
            Some(backdrop_after),
            bx,
            by,
            bw,
            bh,
            SWP_NOACTIVATE,
        );
    }
    Ok((video_hwnd, backdrop_hwnd, backdrop_after))
}

fn find_adapter_for_monitor(monitor: HMONITOR) -> Option<IDXGIAdapter> {
    // SAFETY: Standard DXGI factory creation.
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1().ok()? };
    let mut adapter_idx = 0u32;
    while let Ok(adapter) = unsafe { factory.EnumAdapters1(adapter_idx) } {
        let mut output_idx = 0u32;
        while let Ok(output) = unsafe { adapter.EnumOutputs(output_idx) } {
            // SAFETY: `output` is a valid DXGI output returned by `EnumOutputs`.
            if let Ok(desc) = unsafe { output.GetDesc() }
                && desc.Monitor == monitor
            {
                return adapter.cast::<IDXGIAdapter>().ok();
            }
            output_idx += 1;
        }
        adapter_idx += 1;
    }
    None
}

fn create_d3d11_device(monitor: HMONITOR) -> Result<ID3D11Device> {
    let adapter = find_adapter_for_monitor(monitor);
    let driver_type = if adapter.is_some() {
        D3D_DRIVER_TYPE_UNKNOWN
    } else {
        D3D_DRIVER_TYPE_HARDWARE
    };
    let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT;
    let levels = [
        D3D_FEATURE_LEVEL_11_1,
        D3D_FEATURE_LEVEL_11_0,
        D3D_FEATURE_LEVEL_10_1,
        D3D_FEATURE_LEVEL_10_0,
    ];
    let mut device: Option<ID3D11Device> = None;
    // SAFETY: All pointers and slice arguments are valid; `device` receives the created COM interface.
    unsafe {
        D3D11CreateDevice(
            adapter.as_ref(),
            driver_type,
            HMODULE::default(),
            flags,
            Some(&levels),
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            None,
        )?;
    }
    let device = device.ok_or_else(windows_core::Error::from_thread)?;
    if let Ok(mt) = device.cast::<ID3D11Multithread>() {
        // SAFETY: Media Foundation decodes on worker threads so the device must be multithread-protected.
        let _ = unsafe { mt.SetMultithreadProtected(true) };
    }
    Ok(device)
}

fn synthetic_url(path: &str) -> String {
    let ext = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .filter(|e| !e.is_empty() && e.bytes().all(|b| b.is_ascii_alphanumeric()))
        .unwrap_or("mp4");
    format!("video.{ext}")
}

fn disable_audio_streams(engine: &IMFMediaEngineEx) -> Result<()> {
    // SAFETY: Called after LOADEDMETADATA when stream descriptors are populated.
    let count = unsafe { engine.GetNumberOfStreams()? };
    let mut changed = false;
    for idx in 0..count {
        // SAFETY: `idx` is within `0..count`; `PropVariantToGUID` safely inspects the attribute.
        if let Ok(pv) = unsafe { engine.GetStreamAttribute(idx, &MF_MT_MAJOR_TYPE) }
            && unsafe { PropVariantToGUID(&pv) }.is_ok_and(|g| g == MFMediaType_Audio)
        {
            // SAFETY: Deselecting audio prevents Media Foundation from playing or keeping audio streams selected.
            unsafe { engine.SetStreamSelection(idx, false)? };
            changed = true;
        }
    }
    if changed {
        // SAFETY: Committing stream selection changes.
        unsafe { engine.ApplyStreamSelections()? };
    }
    Ok(())
}

fn grab_frame_dib(active: &ActiveEngine, screen_size: (u32, u32)) -> Result<HBITMAP> {
    let (w, h) = (screen_size.0.max(1), screen_size.1.max(1));
    let rt_desc = D3D11_TEXTURE2D_DESC {
        Width: w,
        Height: h,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let mut rt_tex: Option<ID3D11Texture2D> = None;
    // SAFETY: Valid D3D11 texture description and output slot.
    unsafe {
        active
            .device
            .CreateTexture2D(&rt_desc, None, Some(&mut rt_tex))?;
    }
    let rt_tex = rt_tex.ok_or_else(windows_core::Error::from_thread)?;

    let dst = RECT {
        left: 0,
        top: 0,
        right: w as i32,
        bottom: h as i32,
    };
    let border = MFARGB {
        rgbBlue: 0,
        rgbGreen: 0,
        rgbRed: 0,
        rgbAlpha: 255,
    };

    // SAFETY: Transferring the current video frame into our BGRA render target texture.
    let transfer = unsafe {
        active
            .engine
            .TransferVideoFrame(&rt_tex, Some(&active.src_crop), &dst, Some(&border))
    };
    if transfer.is_err() {
        // SAFETY: Switching out of windowless swapchain mode if required for TransferVideoFrame.
        unsafe {
            let _ = active.engine.EnableWindowlessSwapchainMode(false);
            active.engine.TransferVideoFrame(
                &rt_tex,
                Some(&active.src_crop),
                &dst,
                Some(&border),
            )?;
        }
    }

    let staging_desc = D3D11_TEXTURE2D_DESC {
        Usage: D3D11_USAGE_STAGING,
        BindFlags: 0,
        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
        ..rt_desc
    };
    let mut staging: Option<ID3D11Texture2D> = None;
    // SAFETY: Valid staging texture description.
    unsafe {
        active
            .device
            .CreateTexture2D(&staging_desc, None, Some(&mut staging))?;
    }
    let staging = staging.ok_or_else(windows_core::Error::from_thread)?;

    // SAFETY: Obtaining the immediate D3D11 context and copying GPU texture to CPU-readable staging texture.
    let ctx = unsafe { active.device.GetImmediateContext()? };
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    // SAFETY: `rt_tex` and `staging` have identical dimensions and format.
    unsafe {
        ctx.CopyResource(&staging, &rt_tex);
        ctx.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
    }

    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            // Negative height creates a top-down DIB matching DXGI row order.
            biHeight: -(h as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut c_void = null_mut();
    // SAFETY: Creating a top-down 32-bit BGRA DIB section; `bits` receives the pixel buffer pointer.
    let dib_res = unsafe { CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) };
    let result = match dib_res {
        Ok(hbmp) if !hbmp.is_invalid() && !bits.is_null() => {
            let dst_stride = (w as usize) * 4;
            let src_stride = mapped.RowPitch as usize;
            let src_base = mapped.pData as *const u8;
            let dst_base = bits as *mut u8;
            for row in 0..(h as usize) {
                // SAFETY: Each row fits inside both the mapped staging texture and the DIB section buffer.
                unsafe {
                    copy_nonoverlapping(
                        src_base.add(row * src_stride),
                        dst_base.add(row * dst_stride),
                        dst_stride,
                    );
                }
            }
            Ok(hbmp)
        }
        Ok(_) => Err(windows_core::Error::from_thread()),
        Err(e) => Err(e),
    };

    // SAFETY: Matching `ctx.Map`.
    unsafe {
        ctx.Unmap(&staging, 0);
    }
    result
}

impl Player {
    pub fn new(layer: HWND, monitor: &Monitor, notify: HWND) -> Result<Player> {
        let (hwnd, backdrop, backdrop_after) = create_wallpaper_windows(layer, monitor)?;
        // SAFETY: Device-independent DirectComposition device stays alive while engines are closed during rest.
        let dcomp: IDCompositionDesktopDevice = unsafe { DCompositionCreateDevice2(None)? };
        // SAFETY: Binding DirectComposition target to the wallpaper HWND.
        let target = unsafe { dcomp.CreateTargetForHwnd(hwnd, true)? };
        // SAFETY: Creating root visual on the DirectComposition device.
        let root = unsafe { dcomp.CreateVisual()? };
        // SAFETY: Attaching root visual and committing the initial composition tree.
        unsafe {
            target.SetRoot(&root)?;
            dcomp.Commit()?;
        }

        Ok(Player {
            hwnd,
            backdrop,
            backdrop_after,
            backdrop_bmp: None,
            notify,
            monitor_handle: monitor.handle,
            screen_size: monitor.rect.size(),
            dcomp,
            _target: target,
            root,
            current_surface: None,
            active: None,
            token: 0,
            paused: false,
            last_position: 0.0,
        })
    }

    fn set_backdrop(&mut self, bmp: HBITMAP) {
        let old = self.backdrop_bmp.replace(bmp);
        // SAFETY: Storing the DIB handle, showing `backdrop` directly below `backdrop_after`, and painting immediately.
        unsafe {
            SetWindowLongPtrW(self.backdrop, GWLP_USERDATA, bmp.0 as isize);
            let _ = SetWindowPos(
                self.backdrop,
                Some(self.backdrop_after),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            let _ = InvalidateRect(Some(self.backdrop), None, false);
            let _ = UpdateWindow(self.backdrop);
        }
        if let Some(old_bmp) = old {
            // SAFETY: Deleting the replaced GDI bitmap no longer referenced by `backdrop`.
            let _ = unsafe { DeleteObject(HGDIOBJ(old_bmp.0)) };
        }
    }

    fn clear_backdrop(&mut self) {
        if let Some(old_bmp) = self.backdrop_bmp.take() {
            // SAFETY: Hiding `backdrop` and clearing GWLP_USERDATA before deleting the bitmap.
            unsafe {
                let _ = ShowWindow(self.backdrop, SW_HIDE);
                SetWindowLongPtrW(self.backdrop, GWLP_USERDATA, 0);
                let _ = DeleteObject(HGDIOBJ(old_bmp.0));
            }
        }
    }

    pub fn open(&mut self, path: &str, at: f64) -> Result<()> {
        self.token = next_token();
        self.paused = false;
        self.last_position = at.max(0.0);
        // Drop any previous engine before creating the new one.
        self.active = None;

        let device = create_d3d11_device(self.monitor_handle)?;
        let mut reset_token = 0u32;
        let mut dxgi_manager: Option<IMFDXGIDeviceManager> = None;
        // SAFETY: Output pointers are valid stack locals.
        unsafe {
            MFCreateDXGIDeviceManager(&mut reset_token, &mut dxgi_manager)?;
        }
        let dxgi_manager = dxgi_manager.ok_or_else(windows_core::Error::from_thread)?;
        // SAFETY: Associating the D3D11 device with the DXGI device manager using its reset token.
        unsafe {
            dxgi_manager.ResetDevice(&device, reset_token)?;
        }

        let callback: IMFMediaEngineNotify = EngineNotify {
            notify: self.notify.0 as usize,
            token: self.token,
        }
        .into();

        let mut attrs = None;
        // SAFETY: Allocating Media Foundation attribute store.
        unsafe {
            MFCreateAttributes(&mut attrs, 4)?;
        }
        let attrs = attrs.ok_or_else(windows_core::Error::from_thread)?;
        // SAFETY: Populating valid Media Engine attributes.
        unsafe {
            attrs.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &callback)?;
            attrs.SetUnknown(&MF_MEDIA_ENGINE_DXGI_MANAGER, &dxgi_manager)?;
            attrs.SetUINT32(
                &MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT,
                DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32,
            )?;
        }

        // SAFETY: Creating the in-process Media Engine factory COM object.
        let factory: IMFMediaEngineClassFactory = unsafe {
            CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER)?
        };
        // SAFETY: Creating a muted Media Engine configured with our DXGI manager and callback.
        let base_engine =
            unsafe { factory.CreateInstance(MF_MEDIA_ENGINE_FORCEMUTE.0 as u32, &attrs)? };
        let engine: IMFMediaEngineEx = base_engine.cast()?;

        let wide_path = HSTRING::from(path);
        // SAFETY: Opening the video directly by filesystem path avoids URL parsing issues with `#`, `%`, or spaces.
        let stream = unsafe {
            MFCreateFile(
                MF_ACCESSMODE_READ,
                MF_OPENMODE_FAIL_IF_NOT_EXIST,
                MF_FILEFLAGS_NONE,
                &wide_path,
            )?
        };
        let url = BSTR::from(synthetic_url(path));

        // SAFETY: Configuring silent looping playback and attaching the local byte stream.
        unsafe {
            engine.SetLoop(true)?;
            engine.SetMuted(true)?;
            engine.SetAutoPlay(false)?;
            engine.SetSourceFromByteStream(&stream, &url)?;
        }

        self.active = Some(ActiveEngine {
            engine,
            _dxgi_manager: dxgi_manager,
            device,
            _stream: stream,
            start_at: self.last_position,
            src_crop: MFVideoNormalizedRect {
                left: 0.0,
                top: 0.0,
                right: 1.0,
                bottom: 1.0,
            },
        });
        Ok(())
    }

    #[allow(dead_code)] // Used by background loop in Task 6.
    pub fn play(&mut self) {
        self.paused = false;
        if let Some(active) = &self.active {
            // SAFETY: Resuming playback on an active Media Engine.
            let _ = unsafe { active.engine.Play() };
        }
    }

    #[allow(dead_code)] // Used by background loop in Task 6.
    pub fn pause(&mut self) {
        self.paused = true;
        self.last_position = self.position();
        if let Some(active) = &self.active {
            // SAFETY: Pausing playback on an active Media Engine.
            let _ = unsafe { active.engine.Pause() };
        }
    }

    pub fn close(&mut self) {
        self.last_position = self.position();
        self.token = next_token();

        if let Some(active) = &self.active
            && let Ok(bmp) = grab_frame_dib(active, self.screen_size)
        {
            self.set_backdrop(bmp);
        }

        // Unbind the DComp swapchain surface so shutting down the Media Engine frees its GPU memory.
        // SAFETY: Clearing the visual content and committing leaves the GDI backdrop visible during rest.
        unsafe {
            let _ = self.root.SetContent(None);
            let _ = self.dcomp.Commit();
        }
        self.current_surface = None;
        self.active = None;
    }

    pub fn position(&self) -> f64 {
        if let Some(active) = &self.active {
            // SAFETY: Querying current playback position from the active Media Engine.
            let pos = unsafe { active.engine.GetCurrentTime() };
            if pos.is_finite() && pos >= 0.0 {
                return pos;
            }
        }
        self.last_position
    }

    pub fn on_message(&mut self, token: usize, lparam: isize) -> Option<Signal> {
        if token != self.token {
            return None;
        }
        let raw = lparam as u64;
        let event = (raw & 0xFFFF_FFFF) as u32;
        let code = (raw >> 32) as u32 as i32;

        if event == MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA.0 as u32 {
            if let Err(err) = self.on_loaded_metadata() {
                return Some(Signal::Failed(err.code().0));
            }
            return None;
        }
        if event == MF_MEDIA_ENGINE_EVENT_FIRSTFRAMEREADY.0 as u32 {
            return match self.on_first_frame_ready() {
                Ok(()) => Some(Signal::Shown),
                Err(err) => Some(Signal::Failed(err.code().0)),
            };
        }
        if event == MF_MEDIA_ENGINE_EVENT_ERROR.0 as u32 {
            return Some(Signal::Failed(code));
        }
        None
    }

    fn on_loaded_metadata(&mut self) -> Result<()> {
        let Some(active) = self.active.as_mut() else {
            return Ok(());
        };
        let _ = disable_audio_streams(&active.engine);

        // SAFETY: Enabling DirectComposition swapchain presentation mode.
        unsafe {
            active.engine.EnableWindowlessSwapchainMode(true)?;
        }

        let mut vw = 0u32;
        let mut vh = 0u32;
        // SAFETY: Output pointers are valid locals.
        let _ = unsafe {
            active
                .engine
                .GetNativeVideoSize(Some(&mut vw), Some(&mut vh))
        };
        let [l, t, r, b] = cover_crop((vw, vh), self.screen_size);
        let src = MFVideoNormalizedRect {
            left: l,
            top: t,
            right: r,
            bottom: b,
        };
        active.src_crop = src;
        let dst = RECT {
            left: 0,
            top: 0,
            right: self.screen_size.0 as i32,
            bottom: self.screen_size.1 as i32,
        };
        let border = MFARGB {
            rgbBlue: 0,
            rgbGreen: 0,
            rgbRed: 0,
            rgbAlpha: 255,
        };
        // SAFETY: Updating destination size and normalized cover-crop rect on the Media Engine.
        unsafe {
            active
                .engine
                .UpdateVideoStream(Some(&src), Some(&dst), Some(&border))?;
        }

        if active.start_at > 0.0 {
            // SAFETY: Seeking to the saved playback position before starting playback.
            let _ = unsafe { active.engine.SetCurrentTime(active.start_at) };
        }
        if !self.paused {
            // SAFETY: Starting video playback.
            unsafe {
                active.engine.Play()?;
            }
        }
        Ok(())
    }

    fn on_first_frame_ready(&mut self) -> Result<()> {
        let Some(active) = &self.active else {
            return Ok(());
        };
        // SAFETY: Obtaining the Media Engine's shared swapchain surface handle.
        let handle: HANDLE = unsafe { active.engine.GetVideoSwapchainHandle()? };
        // SAFETY: Wrapping the swapchain handle as a DirectComposition surface before closing our handle copy.
        let surface = unsafe { self.dcomp.CreateSurfaceFromHandle(handle) };
        // SAFETY: `GetVideoSwapchainHandle` transfers ownership of a handle that must be closed after use.
        let _ = unsafe { CloseHandle(handle) };
        let surface = surface?;

        // SAFETY: Swapping the visual content and committing atomically before hiding the rest backdrop.
        unsafe {
            self.root.SetContent(&surface)?;
            self.dcomp.Commit()?;
        }
        self.current_surface = Some(surface);
        self.clear_backdrop();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::cover_crop;

    #[test]
    fn same_shape_is_not_cropped() {
        assert_eq!(cover_crop((1920, 1080), (1920, 1080)), [0.0, 0.0, 1.0, 1.0]);
    }

    #[test]
    fn wide_video_loses_equal_left_and_right() {
        let [l, t, r, b] = cover_crop((1920, 1080), (1920, 1200));
        assert!((l - 0.05).abs() < 1e-6 && (r - 0.95).abs() < 1e-6 && t == 0.0 && b == 1.0);
    }

    #[test]
    fn portrait_video_loses_equal_top_and_bottom() {
        let [l, t, r, b] = cover_crop((1080, 1920), (1920, 1080));
        assert!(
            (t - 0.341_796_88).abs() < 1e-6
                && (b - 0.658_203_1).abs() < 1e-6
                && l == 0.0
                && r == 1.0
        );
    }

    #[test]
    fn unknown_size_is_shown_whole() {
        assert_eq!(cover_crop((0, 0), (1920, 1080)), [0.0, 0.0, 1.0, 1.0]);
    }
}
