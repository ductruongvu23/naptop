#![allow(unsafe_code)]
#![allow(dead_code)] // Used by ui in Task 8.

use crate::video;
use std::mem::size_of;
use std::path::Path;
use windows::Win32::Foundation::{HWND, RPC_E_CHANGED_MODE, SIZE};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GetDIBits, GetObjectW, HBITMAP, HDC, HGDIOBJ, HMONITOR,
};
use windows::Win32::Media::MediaFoundation::{
    MF_ACCESSMODE_READ, MF_E_TOPO_CODEC_NOT_FOUND, MF_FILEFLAGS_NONE, MF_MT_MAJOR_TYPE,
    MF_MT_SUBTYPE, MF_OPENMODE_FAIL_IF_NOT_EXIST, MF_SOURCE_READER_ALL_STREAMS,
    MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_VERSION, MFCreateFile, MFCreateMediaType,
    MFCreateSourceReaderFromByteStream, MFMediaType_Video, MFSTARTUP_NOSOCKET, MFShutdown,
    MFStartup, MFVideoFormat_AV1, MFVideoFormat_H264, MFVideoFormat_H264_ES, MFVideoFormat_HEVC,
    MFVideoFormat_HEVC_ES, MFVideoFormat_M4S2, MFVideoFormat_MJPG, MFVideoFormat_MP4S,
    MFVideoFormat_MP4V, MFVideoFormat_MP43, MFVideoFormat_MPEG2, MFVideoFormat_MPG1,
    MFVideoFormat_NV12, MFVideoFormat_P010, MFVideoFormat_VP80, MFVideoFormat_VP90,
    MFVideoFormat_WMV1, MFVideoFormat_WMV2, MFVideoFormat_WMV3, MFVideoFormat_WVC1,
    MFVideoFormat_YUY2,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, CLSCTX_INPROC_SERVER, COINIT, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
    COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    DesktopWallpaper, FOS_ALLOWMULTISELECT, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM,
    FOS_NOCHANGEDIR, FOS_PATHMUSTEXIST, FileOpenDialog, IDesktopWallpaper, IFileOpenDialog,
    IShellItemImageFactory, SHCreateItemFromParsingName, SIGDN_FILESYSPATH, SIIGBF_THUMBNAILONLY,
};
use windows_core::{GUID, HSTRING, PCWSTR, PWSTR, Result, w};

const VIDEO_STREAM: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
const THUMB_MAX: i32 = 384;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Playable,
    NeedsCodec(String),
    Unreadable,
}

pub struct Thumb {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

struct ComScope {
    uninit: bool,
}

impl ComScope {
    fn init_flexible(flags: COINIT) -> Result<Self> {
        // SAFETY: Initializing COM on the calling thread; RPC_E_CHANGED_MODE means COM is already active.
        let hr = unsafe { CoInitializeEx(None, flags) };
        if hr.is_ok() {
            Ok(Self { uninit: true })
        } else if hr == RPC_E_CHANGED_MODE {
            Ok(Self { uninit: false })
        } else {
            Err(hr.into())
        }
    }

    fn init_sta() -> Result<Self> {
        // SAFETY: Initializing STA COM on the file-dialog thread; fails if the thread is MTA.
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
        hr.ok()?;
        Ok(Self { uninit: true })
    }
}

impl Drop for ComScope {
    fn drop(&mut self) {
        if self.uninit {
            // SAFETY: Balances a successful CoInitializeEx on this thread.
            unsafe { CoUninitialize() };
        }
    }
}

struct MfScope;

impl MfScope {
    fn init() -> Result<Self> {
        // SAFETY: Starting Media Foundation without network sockets.
        unsafe { MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET)? };
        Ok(Self)
    }
}

impl Drop for MfScope {
    fn drop(&mut self) {
        // SAFETY: Balances a successful MFStartup on this thread.
        let _ = unsafe { MFShutdown() };
    }
}

struct OwnedBitmap(HBITMAP);

impl Drop for OwnedBitmap {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: Deleting the HBITMAP returned by IShellItemImageFactory::GetImage.
            let _ = unsafe { DeleteObject(HGDIOBJ(self.0.0)) };
        }
    }
}

struct OwnedDc(HDC);

impl Drop for OwnedDc {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: Deleting the memory DC created by CreateCompatibleDC.
            let _ = unsafe { DeleteDC(self.0) };
        }
    }
}

fn take_co_string(pwstr: PWSTR) -> Option<String> {
    if pwstr.is_null() {
        return None;
    }
    // SAFETY: `pwstr` is a non-null CoTaskMem-allocated null-terminated UTF-16 string.
    let s = unsafe { String::from_utf16_lossy(pwstr.as_wide()) };
    // SAFETY: Freeing the COM-allocated string returned by Windows Shell APIs.
    unsafe { CoTaskMemFree(Some(pwstr.0.cast())) };
    (!s.is_empty()).then_some(s)
}

fn is_mf_fourcc_guid(g: &GUID) -> bool {
    g.data2 == 0x0000
        && g.data3 == 0x0010
        && g.data4 == [0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71]
}

fn codec_name(subtype: &GUID) -> String {
    const KNOWN: &[(GUID, &str)] = &[
        (MFVideoFormat_H264, "H.264"),
        (MFVideoFormat_H264_ES, "H.264"),
        (MFVideoFormat_HEVC, "HEVC"),
        (MFVideoFormat_HEVC_ES, "HEVC"),
        (MFVideoFormat_AV1, "AV1"),
        (MFVideoFormat_VP90, "VP9"),
        (MFVideoFormat_VP80, "VP8"),
        (MFVideoFormat_MP4V, "MPEG-4"),
        (MFVideoFormat_M4S2, "MPEG-4"),
        (MFVideoFormat_MP4S, "MPEG-4"),
        (MFVideoFormat_MP43, "MPEG-4"),
        (MFVideoFormat_MPEG2, "MPEG-2"),
        (MFVideoFormat_MPG1, "MPEG-1"),
        (MFVideoFormat_WMV1, "WMV"),
        (MFVideoFormat_WMV2, "WMV"),
        (MFVideoFormat_WMV3, "WMV"),
        (MFVideoFormat_WVC1, "VC-1"),
        (MFVideoFormat_MJPG, "MJPEG"),
    ];
    if let Some((_, name)) = KNOWN.iter().find(|(g, _)| g == subtype) {
        return (*name).into();
    }
    if is_mf_fourcc_guid(subtype) {
        let bytes = subtype.data1.to_le_bytes();
        if bytes.iter().all(|&b| (0x20..=0x7E).contains(&b)) {
            let text = String::from_utf8_lossy(&bytes);
            let upper = text.trim().to_ascii_uppercase();
            return match upper.as_str() {
                "HVC1" | "HEV1" | "HEVC" | "H265" => "HEVC".into(),
                "AVC1" | "AVC3" | "H264" | "X264" => "H.264".into(),
                "AV01" => "AV1".into(),
                "VP09" | "VP90" => "VP9".into(),
                "VP08" | "VP80" => "VP8".into(),
                "MP4V" | "XVID" | "DIVX" | "DX50" => "MPEG-4".into(),
                "" => "unknown".into(),
                _ => upper,
            };
        }
    }
    "unknown".into()
}

fn try_player_decoder(path: &str) -> Result<bool> {
    let mut dec = video::Decoder::open(HMONITOR::default(), path)?;
    Ok(dec.read_frame(false)?.is_some())
}

fn classify_failure(path: &str, decoder_err: Option<&windows_core::Error>) -> Verdict {
    let wide = HSTRING::from(path);
    // SAFETY: Opening a plain source reader via MFCreateFile to distinguish a missing codec from an unreadable file.
    unsafe {
        let Ok(stream) = MFCreateFile(
            MF_ACCESSMODE_READ,
            MF_OPENMODE_FAIL_IF_NOT_EXIST,
            MF_FILEFLAGS_NONE,
            &wide,
        ) else {
            return Verdict::Unreadable;
        };
        let Ok(reader) = MFCreateSourceReaderFromByteStream(&stream, None) else {
            return Verdict::Unreadable;
        };
        let Ok(native) = reader.GetNativeMediaType(VIDEO_STREAM, 0) else {
            return Verdict::Unreadable;
        };
        if native.GetGUID(&MF_MT_MAJOR_TYPE).ok() != Some(MFMediaType_Video) {
            return Verdict::Unreadable;
        }
        let Ok(subtype) = native.GetGUID(&MF_MT_SUBTYPE) else {
            return Verdict::Unreadable;
        };
        if decoder_err.is_some_and(|e| e.code() == MF_E_TOPO_CODEC_NOT_FOUND) {
            return Verdict::NeedsCodec(codec_name(&subtype));
        }
        let _ = reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false);
        if reader.SetStreamSelection(VIDEO_STREAM, true).is_err() {
            return Verdict::Unreadable;
        }
        for target in [MFVideoFormat_NV12, MFVideoFormat_P010, MFVideoFormat_YUY2] {
            if let Ok(mt) = MFCreateMediaType()
                && mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).is_ok()
                && mt.SetGUID(&MF_MT_SUBTYPE, &target).is_ok()
                && reader.SetCurrentMediaType(VIDEO_STREAM, None, &mt).is_ok()
            {
                return Verdict::Unreadable;
            }
        }
        Verdict::NeedsCodec(codec_name(&subtype))
    }
}

pub fn check(path: &str) -> Verdict {
    if path.is_empty() {
        return Verdict::Unreadable;
    }
    let Ok(_com) = ComScope::init_flexible(COINIT_MULTITHREADED) else {
        return Verdict::Unreadable;
    };
    let Ok(_mf) = MfScope::init() else {
        return Verdict::Unreadable;
    };
    match try_player_decoder(path) {
        Ok(true) => Verdict::Playable,
        Ok(false) => classify_failure(path, None),
        Err(err) => classify_failure(path, Some(&err)),
    }
}

fn thumbnail_inner(wide: &HSTRING) -> Option<Thumb> {
    // SAFETY: Creating a Shell item for a filesystem path and extracting a thumbnail bitmap <= 384x384.
    let factory: IShellItemImageFactory =
        unsafe { SHCreateItemFromParsingName(wide, None) }.ok()?;
    let size = SIZE {
        cx: THUMB_MAX,
        cy: THUMB_MAX,
    };
    // SAFETY: Requesting thumbnail-only image fitted to `size` without enlarging beyond 384x384.
    let bmp = OwnedBitmap(unsafe { factory.GetImage(size, SIIGBF_THUMBNAILONLY) }.ok()?);
    if bmp.0.is_invalid() {
        return None;
    }

    let mut info = BITMAP::default();
    // SAFETY: Reading dimensions of our owned HBITMAP.
    let got = unsafe {
        GetObjectW(
            HGDIOBJ(bmp.0.0),
            size_of::<BITMAP>() as i32,
            Some((&mut info as *mut BITMAP).cast()),
        )
    };
    if got == 0 || info.bmWidth <= 0 || info.bmHeight == 0 {
        return None;
    }
    let width = info.bmWidth as u32;
    let height = info.bmHeight.unsigned_abs();
    let pixels = (width as usize).checked_mul(height as usize)?;
    let mut bgra = vec![0u8; pixels.checked_mul(4)?];

    let mut bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width as i32,
            biHeight: -(height as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: Creating a memory DC solely for GetDIBits; `bmp` is not selected into any DC.
    let dc = OwnedDc(unsafe { CreateCompatibleDC(None) });
    if dc.0.is_invalid() {
        return None;
    }
    // SAFETY: `bgra` has `width * height * 4` bytes matching the 32-bit top-down BI_RGB request.
    let lines = unsafe {
        GetDIBits(
            dc.0,
            bmp.0,
            0,
            height,
            Some(bgra.as_mut_ptr().cast()),
            &mut bmi,
            DIB_RGB_COLORS,
        )
    };
    if lines == 0 {
        return None;
    }

    let mut rgb = Vec::with_capacity(pixels * 3);
    for px in bgra.as_chunks::<4>().0 {
        rgb.push(px[2]);
        rgb.push(px[1]);
        rgb.push(px[0]);
    }
    Some(Thumb { width, height, rgb })
}

pub fn thumbnail(path: &str) -> Option<Thumb> {
    if path.is_empty() {
        return None;
    }
    let abs = std::path::absolute(Path::new(path)).ok()?;
    let wide = HSTRING::from(abs.as_os_str());
    let _com = ComScope::init_flexible(COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).ok()?;
    thumbnail_inner(&wide)
}

fn windows_wallpaper_inner(monitor_id: &str) -> Option<String> {
    // SAFETY: Creating the system DesktopWallpaper COM object.
    let dw: IDesktopWallpaper =
        unsafe { CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL) }.ok()?;
    let raw = if monitor_id.is_empty() {
        // SAFETY: Null monitor ID queries the wallpaper when shared across monitors.
        unsafe { dw.GetWallpaper(PCWSTR::null()) }
    } else {
        let wide = HSTRING::from(monitor_id);
        // SAFETY: Querying the wallpaper path for the specified monitor device interface path.
        unsafe { dw.GetWallpaper(&wide) }.or_else(|_| {
            // SAFETY: Fallback when `monitor_id` is not recognized by IDesktopWallpaper.
            unsafe { dw.GetWallpaper(PCWSTR::null()) }
        })
    };
    raw.ok().and_then(take_co_string)
}

pub fn windows_wallpaper(monitor_id: &str) -> Option<String> {
    let _com = ComScope::init_flexible(COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).ok()?;
    windows_wallpaper_inner(monitor_id)
}

fn pick_videos_inner(owner: HWND, filter_name: &str) -> Result<Vec<String>> {
    // SAFETY: Creating the standard Windows file open dialog on this STA thread.
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        let opts = dialog.GetOptions()?;
        dialog.SetOptions(
            opts | FOS_ALLOWMULTISELECT
                | FOS_FILEMUSTEXIST
                | FOS_PATHMUSTEXIST
                | FOS_FORCEFILESYSTEM
                | FOS_NOCHANGEDIR,
        )?;

        let name = HSTRING::from(filter_name);
        let spec = w!("*.mp4;*.m4v;*.mov;*.wmv;*.avi;*.mkv;*.webm");
        let filters = [COMDLG_FILTERSPEC {
            pszName: PCWSTR(name.as_ptr()),
            pszSpec: spec,
        }];
        dialog.SetFileTypes(&filters)?;
        dialog.SetFileTypeIndex(1)?;

        let owner_opt = (!owner.is_invalid()).then_some(owner);
        dialog.Show(owner_opt)?;

        let items = dialog.GetResults()?;
        let count = items.GetCount()?;
        let mut paths = Vec::with_capacity(count as usize);
        for i in 0..count {
            let item = items.GetItemAt(i)?;
            let pwstr = item.GetDisplayName(SIGDN_FILESYSPATH)?;
            if let Some(p) = take_co_string(pwstr) {
                paths.push(p);
            }
        }
        Ok(paths)
    }
}

pub fn pick_videos(owner: HWND, filter_name: &str) -> Vec<String> {
    let Ok(_com) = ComScope::init_sta() else {
        return Vec::new();
    };
    pick_videos_inner(owner, filter_name).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn sample(name: &str) -> String {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("samples")
            .join(name)
            .to_string_lossy()
            .into_owned()
    }

    fn fourcc_guid(cc: [u8; 4]) -> GUID {
        GUID::from_values(
            u32::from_le_bytes(cc),
            0x0000,
            0x0010,
            [0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71],
        )
    }

    #[test]
    #[ignore]
    fn tells_playable_from_unplayable() {
        assert_eq!(check(&sample("Cảnh biển #1 100%.mp4")), Verdict::Playable);
        assert_eq!(
            check(&sample("hevc.mp4")),
            Verdict::NeedsCodec("HEVC".into())
        );
        for f in ["hỏng.mp4", "chỉ có tiếng.mp4", "không tồn tại.mp4"] {
            assert_eq!(check(&sample(f)), Verdict::Unreadable, "{f}");
        }
    }

    #[test]
    #[ignore]
    fn thumbnail_fits_and_is_not_blank() {
        let t = thumbnail(&sample("Cảnh biển #1 100%.mp4")).unwrap();
        assert!(
            t.width.max(t.height) <= 384
                && t.rgb.len() == (t.width * t.height * 3) as usize
                && t.rgb.iter().any(|&b| b > 0)
        );
    }

    #[test]
    fn codec_names_are_the_ones_people_search_for() {
        assert_eq!(codec_name(&MFVideoFormat_AV1), "AV1");
        assert_eq!(codec_name(&MFVideoFormat_VP90), "VP9");
        assert_eq!(codec_name(&MFVideoFormat_H264), "H.264");
        assert_eq!(codec_name(&MFVideoFormat_HEVC), "HEVC");
        assert_eq!(codec_name(&MFVideoFormat_VP80), "VP8");
        assert_eq!(codec_name(&fourcc_guid(*b"hvc1")), "HEVC");
        assert_eq!(codec_name(&fourcc_guid(*b"av01")), "AV1");
        assert_eq!(codec_name(&fourcc_guid(*b"avc1")), "H.264");
        assert_eq!(codec_name(&fourcc_guid(*b"apch")), "APCH");
    }
}
