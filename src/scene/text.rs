//! Draws a text into a picture of its own.
#![allow(unsafe_code)]

use super::files::Files;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::LOGFONTW;
use windows::Win32::Graphics::Imaging::*;
use windows_core::{BOOL, HSTRING, Interface, Result, w};
use windows_numerics::Vector2;

/// Empty pixels around a text, so that its edge is smooth when it is turned.
const EDGE: f32 = 2.;
/// No side is larger than this.
const MOST: f32 = 4096.;
/// Characters of one text.
const LONGEST: usize = 20_000;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// A text and how it should look. Sizes in the units of the wallpaper.
#[derive(Clone, PartialEq, Debug)]
pub struct Text {
    pub text: String,
    /// A file of the wallpaper, or the name of a font in Windows.
    pub font: String,
    pub height: f32,
    pub align: Align,
    /// Breaks into rows here.
    pub width: Option<f32>,
    pub rows: Option<u32>,
    /// Ends with dots where it was cut.
    pub dots: bool,
    /// Pixels for one unit.
    pub scale: f32,
}

pub struct Drawn {
    /// How much of each pixel is covered.
    pub alpha: Vec<u8>,
    pub w: u32,
    pub h: u32,
    /// In the units of the wallpaper, with the empty edge.
    pub size: [f32; 2],
}

/// A family as DirectWrite counts them, and which of its fonts is meant.
#[derive(Clone)]
struct Family {
    fonts: Option<IDWriteFontCollection>,
    name: HSTRING,
    weight: DWRITE_FONT_WEIGHT,
    style: DWRITE_FONT_STYLE,
    stretch: DWRITE_FONT_STRETCH,
}

impl Family {
    fn plain(fonts: Option<IDWriteFontCollection>, name: impl Into<HSTRING>) -> Family {
        Family {
            fonts,
            name: name.into(),
            weight: DWRITE_FONT_WEIGHT_NORMAL,
            style: DWRITE_FONT_STYLE_NORMAL,
            stretch: DWRITE_FONT_STRETCH_NORMAL,
        }
    }
}

/// The English name out of several, or else the first one.
fn name_in(names: &IDWriteLocalizedStrings) -> Result<HSTRING> {
    let (mut at, mut there) = (0, BOOL::default());
    // SAFETY: Plain calls with pointers to locals. The buffer has room for the zero.
    unsafe {
        names.FindLocaleName(w!("en-us"), &mut at, &mut there)?;
        let at = if there.as_bool() { at } else { 0 };
        let mut name = vec![0; names.GetStringLength(at)? as usize + 1];
        names.GetString(at, &mut name)?;
        name.pop();
        Ok(HSTRING::from_wide(&name))
    }
}

/// The fonts on this PC that have letters and digits, under the names that most programs show. Takes
/// a moment.
pub fn families() -> Vec<String> {
    let mut found = BTreeMap::new();
    let mut look = || -> Result<()> {
        // SAFETY: Plain calls with pointers to locals.
        unsafe {
            let write: IDWriteFactory5 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let mut all = None;
            write.GetSystemFontCollection(false, &mut all, false)?;
            let Some(all) = all else { return Ok(()) };
            for family in (0..all.GetFontFamilyCount()).filter_map(|i| all.GetFontFamily(i).ok()) {
                for font in (0..family.GetFontCount()).filter_map(|i| family.GetFont(i).ok()) {
                    let has = |c: char| font.HasCharacter(c.into()).as_bool();
                    if font.IsSymbolFont().as_bool() || !has('0') || !has('a') {
                        continue;
                    }
                    let (mut names, mut there) = (None, BOOL::default());
                    let what = DWRITE_INFORMATIONAL_STRING_WIN32_FAMILY_NAMES;
                    let _ = font.GetInformationalStrings(what, &mut names, &mut there);
                    if let Some(Ok(name)) = names.as_ref().map(name_in) {
                        let name = name.to_string_lossy();
                        found.insert(name.to_lowercase(), name);
                    }
                }
            }
        }
        Ok(())
    };
    let _ = look(); // Those found until then are better than none.
    found.into_values().collect()
}

pub struct Fonts {
    write: IDWriteFactory5,
    paint: ID2D1Factory,
    loader: IDWriteInMemoryFontFileLoader,
    known: RefCell<HashMap<String, Family>>,
}

impl Fonts {
    pub fn new() -> Result<Fonts> {
        // SAFETY: Plain factory calls. `drop` takes the loader out again.
        unsafe {
            let write: IDWriteFactory5 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let loader = write.CreateInMemoryFontFileLoader()?;
            write.RegisterFontFileLoader(&loader)?;
            Ok(Fonts {
                write,
                paint: D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?,
                loader,
                known: RefCell::default(),
            })
        }
    }

    fn open(&self, bytes: &[u8]) -> Result<Family> {
        // SAFETY: Without an owner the call copies the bytes. The name buffer has room for the zero.
        unsafe {
            let file = self.loader.CreateInMemoryFontFileReference(
                &self.write,
                bytes.as_ptr().cast(),
                bytes.len() as u32,
                None,
            )?;
            let set = self.write.CreateFontSetBuilder()?;
            set.AddFontFile(&file)?;
            let set = set.CreateFontSet()?;
            let fonts = self.write.CreateFontCollectionFromFontSet(&set)?;
            let name = name_in(&fonts.GetFontFamily(0)?.GetFamilyNames()?)?;
            Ok(Family::plain(Some(fonts.cast()?), name))
        }
    }

    /// One that is installed. Most programs call "Segoe UI Light" a family of its own, for DirectWrite
    /// it is the light font of "Segoe UI".
    fn installed(&self, name: &str) -> Result<Family> {
        let family = Family::plain(None, name);
        // SAFETY: Plain calls with pointers to locals. The name buffers have room for the zero.
        unsafe {
            let mut all = None;
            self.write.GetSystemFontCollection(false, &mut all, false)?;
            let (mut place, mut there) = (0, BOOL::default());
            if let Some(all) = all {
                all.FindFamilyName(&family.name, &mut place, &mut there)?;
            }
            if there.as_bool() {
                return Ok(family);
            }
            let mut wanted = LOGFONTW::default();
            let room = wanted.lfFaceName.len() - 1;
            for (to, from) in wanted.lfFaceName[..room]
                .iter_mut()
                .zip(name.encode_utf16())
            {
                *to = from;
            }
            let font = self.write.GetGdiInterop()?.CreateFontFromLOGFONT(&wanted)?;
            let name = name_in(&font.GetFontFamily()?.GetFamilyNames()?)?;
            Ok(Family {
                weight: font.GetWeight(),
                style: font.GetStyle(),
                stretch: font.GetStretch(),
                ..Family::plain(None, name)
            })
        }
    }

    fn family(&self, font: &str, files: &Files) -> Family {
        if let Some(f) = self.known.borrow().get(font) {
            return f.clone();
        }
        let usual = || Family::plain(None, "Segoe UI");
        let installed = |name: &str| self.installed(name).unwrap_or_else(|_| usual());
        let family = if let Some(name) = font.strip_prefix("systemfont_") {
            installed(&name.replace('_', " "))
        } else if font.contains('.') {
            let file = files.read(font);
            file.and_then(|b| self.open(&b).ok()).unwrap_or_else(usual)
        } else if font.is_empty() {
            usual()
        } else {
            installed(font)
        };
        self.known.borrow_mut().insert(font.into(), family.clone());
        family
    }

    pub fn draw(&self, wic: &IWICImagingFactory, files: &Files, t: &Text) -> Result<Drawn> {
        let scale = t.scale.clamp(0.01, 100.);
        let family = self.family(&t.font, files);
        let text: Vec<u16> = t.text.encode_utf16().take(LONGEST).collect();
        let edge = EDGE * scale.max(1.);
        // SAFETY: Every pointer is to a local that outlives its call, and the pixels are copied into a
        // vector of exactly the size that is given.
        unsafe {
            let format = self.write.CreateTextFormat(
                &family.name,
                family.fonts.as_ref(),
                family.weight,
                family.style,
                family.stretch,
                (t.height * scale).clamp(1., 2000.),
                w!("en-us"),
            )?;
            format.SetTextAlignment(match t.align {
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            })?;
            let width = t.width.map_or(0., |w| (w * scale).clamp(1., MOST));
            if t.width.is_none() {
                format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            }
            let layout = self.write.CreateTextLayout(&text, &format, width, 0.)?;
            let mut m = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut m)?;
            let mut height = m.height;
            if let Some(rows) = t.rows.filter(|&n| n < m.lineCount) {
                height = m.height / m.lineCount as f32 * rows.max(1) as f32;
                if t.dots {
                    let dots = self.write.CreateEllipsisTrimmingSign(&format)?;
                    let cut = DWRITE_TRIMMING {
                        granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                        ..Default::default()
                    };
                    layout.SetTrimming(&cut, &dots)?;
                }
            }
            let width = m.widthIncludingTrailingWhitespace.clamp(1., MOST);
            let height = height.clamp(1., MOST);
            layout.SetMaxWidth(width)?;
            layout.SetMaxHeight(height)?;
            let (w, h) = (
                (width + edge * 2.).ceil() as u32,
                (height + edge * 2.).ceil() as u32,
            );
            let bitmap =
                wic.CreateBitmap(w, h, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
            let how = D2D1_RENDER_TARGET_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.,
                dpiY: 96.,
                ..Default::default()
            };
            let to = self.paint.CreateWicBitmapRenderTarget(&bitmap, &how)?;
            to.BeginDraw();
            to.Clear(None);
            to.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let white = D2D1_COLOR_F {
                r: 1.,
                g: 1.,
                b: 1.,
                a: 1.,
            };
            let white = to.CreateSolidColorBrush(&white, None)?;
            let mut options = D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT;
            if t.rows.is_some() {
                options |= D2D1_DRAW_TEXT_OPTIONS_CLIP;
            }
            let at = Vector2 { x: edge, y: edge };
            to.DrawTextLayout(at, &layout, &white, options);
            to.EndDraw(None, None)?;
            let mut px = vec![0; w as usize * h as usize * 4];
            bitmap.CopyPixels(std::ptr::null(), w * 4, &mut px)?;
            Ok(Drawn {
                alpha: px.as_chunks::<4>().0.iter().map(|p| p[3]).collect(),
                w,
                h,
                size: [w as f32 / scale, h as f32 / scale],
            })
        }
    }
}

impl Drop for Fonts {
    fn drop(&mut self) {
        // SAFETY: It was registered in `new`. Failing leaves a little memory to the factory.
        let _ = unsafe { self.write.UnregisterFontFileLoader(&self.loader) };
    }
}

#[cfg(test)]
mod tests {
    use super::super::tex::factory;
    use super::*;
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

    #[test]
    fn lists_the_fonts_that_can_show_a_clock() {
        let all = families();
        let has = |name: &str| all.iter().any(|f| f == name);
        assert!(has("Segoe UI") && has("Segoe UI Light") && has("Arial"));
        assert!(!has("Segoe MDL2 Assets") && !has("Wingdings"));
        assert!(all.is_sorted_by_key(|f| f.to_lowercase()));
        // Each name means a font that is there, and not the usual one in its place.
        let fonts = Fonts::new().unwrap();
        let light = fonts.installed("Segoe UI Light").unwrap();
        assert_eq!(
            (light.name.to_string_lossy().as_str(), light.weight.0),
            ("Segoe UI", 300)
        );
        assert!(all.iter().all(|f| fonts.installed(f).is_ok()));
    }

    #[test]
    fn rows_scale_and_cut() {
        // SAFETY: A test thread of its own.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let (fonts, wic) = (Fonts::new().unwrap(), factory().unwrap());
        let files = Files::new(Box::new(|_| None));
        let one = Text {
            text: "12:45".into(),
            font: "systemfont_arial".into(),
            height: 40.,
            align: Align::Center,
            width: None,
            rows: None,
            dots: false,
            scale: 1.,
        };
        let draw = |t: &Text| fonts.draw(&wic, &files, t).unwrap();
        let a = draw(&one);
        assert_eq!(a.alpha.len(), (a.w * a.h) as usize);
        assert!(a.alpha.contains(&255) && a.w > a.h);
        let row = |y: u32| &a.alpha[(y * a.w) as usize..][..a.w as usize];
        assert!(row(0).iter().chain(row(a.h - 1)).all(|&x| x == 0));

        let large = draw(&Text {
            scale: 3.,
            ..one.clone()
        });
        assert!(large.w > a.w * 5 / 2 && (large.size[0] - a.size[0]).abs() < 3.);

        let long = Text {
            text: "một hai ba bốn năm sáu bảy tám".into(),
            width: Some(150.),
            ..one.clone()
        };
        let all = draw(&long);
        assert!(all.size[0] < 160. && all.size[1] > a.size[1] * 2.);
        let two = draw(&Text {
            rows: Some(2),
            ..long.clone()
        });
        assert!(two.h < all.h && two.h > a.h);
        let dots = draw(&Text {
            rows: Some(2),
            dots: true,
            ..long
        });
        assert_eq!((dots.w, dots.h), (two.w, two.h));
        assert_ne!(dots.alpha, two.alpha);
        // A font that is not there falls back to one that is.
        assert!(
            draw(&Text {
                font: "fonts/no.ttf".into(),
                ..one
            })
            .alpha
            .contains(&255)
        );
    }
}
