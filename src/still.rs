//! The picture that stays behind the icons while nothing plays.
#![allow(unsafe_code)]

use std::ffi::c_void;
use std::path::Path;
use std::ptr::{null, null_mut};
use windows::Win32::Foundation::GENERIC_WRITE;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateDIBSection, DIB_RGB_COLORS, DeleteObject, HBITMAP,
    HGDIOBJ,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatJpeg, GUID_WICPixelFormat24bppBGR,
    GUID_WICPixelFormat32bppBGR, GUID_WICPixelFormat32bppPBGRA, IWICBitmapSource,
    IWICImagingFactory, WICBitmapDitherTypeNone, WICBitmapEncoderNoCache,
    WICBitmapInterpolationModeLinear, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows_core::{Error, HSTRING, Result};

/// Black at first.
pub struct Still {
    bitmap: HBITMAP,
    pixels: *mut u8,
    size: (u32, u32),
}

// SAFETY: It is the only owner of its bitmap, and any thread may use one.
unsafe impl Send for Still {}

impl Drop for Still {
    fn drop(&mut self) {
        // SAFETY: Our own bitmap. Nobody can still have its pixels, `pixels` borrows from `self`.
        let _ = unsafe { DeleteObject(HGDIOBJ(self.bitmap.0)) };
    }
}

impl Still {
    pub fn new((w, h): (u32, u32)) -> Result<Still> {
        let size = (w.max(1), h.max(1));
        let about = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size.0 as i32,
                biHeight: -(size.1 as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels: *mut c_void = null_mut();
        // SAFETY: Both the description and the result are locals.
        let bitmap =
            unsafe { CreateDIBSection(None, &about, DIB_RGB_COLORS, &mut pixels, None, 0)? };
        if bitmap.is_invalid() || pixels.is_null() {
            return Err(Error::from_thread());
        }
        let pixels = pixels.cast();
        Ok(Still {
            bitmap,
            pixels,
            size,
        })
    }

    pub fn handle(&self) -> HBITMAP {
        self.bitmap
    }

    /// Rows from the top. A pixel is blue, green, red and a byte without meaning.
    pub fn pixels(&mut self) -> &mut [u8] {
        let len = self.size.0 as usize * self.size.1 as usize * 4;
        // SAFETY: Windows made the bitmap with room for exactly this, for as long as it lives.
        unsafe { std::slice::from_raw_parts_mut(self.pixels, len) }
    }

    /// Lays a picture file with transparent parts over it, stretched to its size.
    pub fn cover(&mut self, png: &[u8]) -> Result<()> {
        // SAFETY: Every thread that calls this has COM.
        let wic: IWICImagingFactory =
            unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
        // SAFETY: The stream reads from `png`, which outlives everything made from it here.
        let from: IWICBitmapSource = unsafe {
            let stream = wic.CreateStream()?;
            stream.InitializeFromMemory(png)?;
            let frame = wic
                .CreateDecoderFromStream(&stream, null(), WICDecodeMetadataCacheOnDemand)?
                .GetFrame(0)?;
            let multiplied = wic.CreateFormatConverter()?;
            multiplied.Initialize(
                &frame,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.,
                WICBitmapPaletteTypeCustom,
            )?;
            multiplied.into()
        };
        let (w, h) = self.size;
        let mut over = vec![0; self.pixels().len()];
        // SAFETY: Windows gets the length of `over` and checks it.
        unsafe {
            let larger = wic.CreateBitmapScaler()?;
            // The same way that Windows enlarges the page while it plays.
            larger.Initialize(&from, w, h, WICBitmapInterpolationModeLinear)?;
            larger.CopyPixels(null(), w * 4, &mut over)?;
        }
        let under = self.pixels().as_chunks_mut::<4>().0;
        for (to, from) in under.iter_mut().zip(over.as_chunks::<4>().0) {
            let rest = 255 - u32::from(from[3]);
            for (t, f) in to.iter_mut().zip(from) {
                *t = (u32::from(*f) + (u32::from(*t) * rest + 127) / 255).min(255) as u8;
            }
        }
        Ok(())
    }
}

/// Writes a picture into a `.jpg` file. A pixel is blue, green, red and a byte without meaning.
pub fn save_jpeg(path: &Path, (w, h): (u32, u32), pixels: &[u8]) -> Result<()> {
    // SAFETY: Every thread that calls this has COM. Windows gets the length of `pixels` and checks
    // it, and every other pointer is to a local.
    unsafe {
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let from = wic.CreateBitmapFromMemory(w, h, &GUID_WICPixelFormat32bppBGR, w * 4, pixels)?;
        let file = wic.CreateStream()?;
        file.InitializeFromFilename(&HSTRING::from(path), GENERIC_WRITE.0)?;
        let to = wic.CreateEncoder(&GUID_ContainerFormatJpeg, null())?;
        to.Initialize(&file, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        to.CreateNewFrame(&mut frame, null_mut())?;
        let frame = frame.ok_or_else(Error::from_thread)?;
        frame.Initialize(None)?;
        frame.SetSize(w, h)?;
        frame.SetPixelFormat(&mut GUID_WICPixelFormat24bppBGR.clone())?;
        frame.WriteSource(&from, null())?;
        frame.Commit()?;
        to.Commit()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::probe::ComScope;

    #[test]
    fn transparent_parts_of_a_page_show_the_video_behind_it() {
        let _com = ComScope::init_sta().unwrap();
        // 2 × 1 pixels: half transparent red (not multiplied), then nothing at all.
        let png = [
            0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48,
            0x44, 0x52, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00,
            0x00, 0xf4, 0x22, 0x7f, 0x8a, 0x00, 0x00, 0x00, 0x11, 0x49, 0x44, 0x41, 0x54, 0x78,
            0xda, 0x63, 0xf8, 0xcf, 0xc0, 0xd0, 0xc0, 0xc0, 0xc0, 0xc0, 0x00, 0x00, 0x0a, 0x81,
            0x01, 0x80, 0xf2, 0x47, 0x0a, 0x4c, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44,
            0xae, 0x42, 0x60, 0x82,
        ];
        let mut still = Still::new((4, 2)).unwrap();
        for px in still.pixels().as_chunks_mut::<4>().0 {
            *px = [200, 100, 50, 0];
        }
        still.cover(&png).unwrap();
        let px = still.pixels().as_chunks::<4>().0.to_vec();
        for (got, want) in px[0].iter().zip([100, 50, 153]) {
            assert!(got.abs_diff(want) <= 2, "{px:?}");
        }
        assert_eq!(px[3][..3], [200, 100, 50]);
        assert!(still.cover(b"no picture").is_err());
    }

    #[test]
    fn a_picture_for_the_library_can_be_read_again() {
        let _com = ComScope::init_sta().unwrap();
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-files");
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("ảnh thử #1.jpg");
        // Blue on the left, yellow on the right.
        let row = |x: usize| {
            if x < 32 {
                [250, 0, 0, 7]
            } else {
                [0, 250, 250, 7]
            }
        };
        let pixels: Vec<u8> = (0..64 * 32).flat_map(|i| row(i % 64)).collect();
        save_jpeg(&file, (64, 32), &pixels).unwrap();
        save_jpeg(&file, (64, 32), &pixels).unwrap(); // Also over an older one.
        let read = crate::probe::thumbnail(&file.to_string_lossy()).unwrap();
        let at = |x: f32| {
            let i =
                read.height as usize / 2 * read.width as usize + (x * read.width as f32) as usize;
            [0, 1, 2].map(|k| read.rgb[i * 3 + k] > 128)
        };
        assert_eq!(read.width, 2 * read.height);
        assert_eq!(
            (at(0.2), at(0.8)),
            ([false, false, true], [true, true, false])
        );
        assert!(save_jpeg(&folder.join("no/such/folder.jpg"), (64, 32), &pixels).is_err());
        assert!(save_jpeg(&file, (64, 64), &pixels).is_err());
    }
}
