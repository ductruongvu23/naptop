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
use windows_numerics::{Matrix3x2, Vector2};

/// Empty pixels around a text, so that its edge is smooth when it is turned.
const EDGE: f32 = 2.;
/// No side is larger than this.
const MOST: f32 = 4096.;
/// Characters of one text.
const LONGEST: usize = 20_000;
const MOST_ROWS: usize = 1000;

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
    pub room: Room,
}

/// What a text takes up, in the units of the wallpaper.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Room {
    /// The picture, with the empty edge around the text.
    pub picture: [f32; 2],
    /// All rows, from the start of the first letter to the end of the last one.
    pub text: [f32; 2],
    /// A text in the middle is placed by its letters above the line, so its rows lie this much lower.
    pub low: f32,
}

/// A family as DirectWrite counts them, and which of its fonts is meant.
#[derive(Clone)]
struct Family {
    fonts: Option<IDWriteFontCollection>,
    name: HSTRING,
    weight: DWRITE_FONT_WEIGHT,
    style: DWRITE_FONT_STYLE,
    stretch: DWRITE_FONT_STRETCH,
    /// How far letters rise above their line, and from one row to the next, for letters of height 1.
    rise: f32,
    row: f32,
}

impl Family {
    fn of(fonts: Option<IDWriteFontCollection>, font: &IDWriteFont) -> Result<Family> {
        let (rise, row) = rows_of(font)?;
        // SAFETY: Plain calls.
        unsafe {
            Ok(Family {
                fonts,
                name: name_in(&font.GetFontFamily()?.GetFamilyNames()?)?,
                weight: font.GetWeight(),
                style: font.GetStyle(),
                stretch: font.GetStretch(),
                rise,
                row,
            })
        }
    }

    fn plain(fonts: Option<IDWriteFontCollection>, family: &IDWriteFontFamily) -> Result<Family> {
        // SAFETY: A plain call.
        let font = unsafe {
            family.GetFirstMatchingFont(
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
            )?
        };
        Family::of(fonts, &font)
    }
}

/// The rows of a font as FreeType counts them, and Wallpaper Engine with it. DirectWrite goes by other
/// numbers of the same file.
fn rows_of(font: &IDWriteFont) -> Result<(f32, f32)> {
    // SAFETY: Plain calls with pointers to locals. A table is copied before it is given back, and
    // Windows says how long it is.
    unsafe {
        let face = font.CreateFontFace()?;
        let table = |tag: &[u8; 4]| -> Vec<i16> {
            let (mut data, mut size) = (std::ptr::null_mut(), 0);
            let (mut context, mut there) = (std::ptr::null_mut(), BOOL::default());
            let tag = u32::from_le_bytes(*tag);
            let got = face.TryGetFontTable(tag, &mut data, &mut size, &mut context, &mut there);
            if got.is_err() || !there.as_bool() || data.is_null() {
                return Vec::new();
            }
            let bytes = std::slice::from_raw_parts(data.cast::<u8>(), size as usize);
            let pairs = bytes.as_chunks::<2>().0;
            let numbers = pairs.iter().map(|b| i16::from_be_bytes(*b)).collect();
            face.ReleaseFontTable(context);
            numbers
        };
        let (hhea, os2) = (table(b"hhea"), table(b"OS/2"));
        let mut m = DWRITE_FONT_METRICS::default();
        face.GetMetrics(&mut m);
        let three = |t: &[i16], at: usize| {
            let t = t.get(at..at + 3)?;
            (t[0] != 0 || t[1] != 0).then(|| [t[0], t[1], t[2]].map(f32::from))
        };
        let (usual, typo) = (three(&hhea, 2), three(&os2, 34));
        let own = match os2.get(31) {
            Some(flags) if flags & 128 != 0 => typo.or(usual),
            _ => usual.or(typo),
        };
        let windows = [m.ascent.into(), -f32::from(m.descent), m.lineGap.into()];
        let [up, down, gap] = own.unwrap_or(windows);
        let em = f32::from(m.designUnitsPerEm).max(1.);
        Ok((up / em, ((up - down + gap) / em).clamp(0.1, 10.)))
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
            let family = fonts.GetFontFamily(0)?.cast()?;
            Family::plain(Some(fonts.cast()?), &family)
        }
    }

    /// One that is installed. Most programs call "Segoe UI Light" a family of its own, for DirectWrite
    /// it is the light font of "Segoe UI".
    fn installed(&self, name: &str) -> Result<Family> {
        // SAFETY: Plain calls with pointers to locals. The name buffers have room for the zero.
        unsafe {
            let mut all = None;
            self.write.GetSystemFontCollection(false, &mut all, false)?;
            let (mut place, mut there) = (0, BOOL::default());
            if let Some(all) = all {
                all.FindFamilyName(&HSTRING::from(name), &mut place, &mut there)?;
                if there.as_bool() {
                    return Family::plain(None, &all.GetFontFamily(place)?.cast()?);
                }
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
            Family::of(None, &font)
        }
    }

    fn family(&self, font: &str, files: &Files) -> Result<Family> {
        if let Some(f) = self.known.borrow().get(font) {
            return Ok(f.clone());
        }
        let own = if let Some(name) = font.strip_prefix("systemfont_") {
            self.installed(&name.replace('_', " ")).ok()
        } else if font.contains('.') {
            files.read(font).and_then(|b| self.open(&b).ok())
        } else if font.is_empty() {
            None
        } else {
            self.installed(font).ok()
        };
        let family = own.map_or_else(|| self.installed("Segoe UI"), Ok)?;
        self.known.borrow_mut().insert(font.into(), family.clone());
        Ok(family)
    }

    /// The rows of a text, how far the ink of each begins before its first letter does, and how wide it
    /// is. A row ends where the ink of its last letter does, but spaces at the end count, except for
    /// the last one. Those at the start do not.
    fn rows(
        &self,
        t: &Text,
        format: &IDWriteTextFormat,
        scale: f32,
        high: f32,
    ) -> Result<Vec<(IDWriteTextLayout, f32, f32)>> {
        let text = t.text.strip_suffix('\n').unwrap_or(&t.text);
        let skipped = b"\t\r".map(u16::from);
        let text = text.encode_utf16().filter(|c| !skipped.contains(c));
        let text: Vec<u16> = text.take(LONGEST).collect();
        let most = t
            .rows
            .map_or(MOST_ROWS, |n| (n as usize).clamp(1, MOST_ROWS));
        let mut rows = Vec::new();
        // SAFETY: Plain calls with pointers to locals. The first call for the lines only counts them.
        unsafe {
            let wide = t.width.map_or(0., |w| (w * scale).max(1.));
            if t.width.is_none() {
                format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            }
            let all = self.write.CreateTextLayout(&text, format, wide, 0.)?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            let mut count = 0;
            let _ = all.GetLineMetrics(None, &mut count);
            let mut lines = vec![DWRITE_LINE_METRICS::default(); count as usize];
            all.GetLineMetrics(Some(&mut lines), &mut count)?;
            let mut start = 0;
            for (i, line) in lines.iter().take(most).enumerate() {
                let end = start + line.length as usize;
                let cut = t.dots && i + 1 == most && line.newlineLength == 0 && end < text.len();
                let own = if cut {
                    // All that is left of the paragraph, so that the dots come where it is cut.
                    let mut left = text[start..].split(|&c| c == u16::from(b'\n'));
                    left.next().unwrap_or_default()
                } else {
                    &text[start..end - line.newlineLength as usize]
                };
                start = end;
                let spaces = own.iter().take_while(|&&c| c == u16::from(b' ')).count();
                let own = &own[spaces..];
                let row = self.write.CreateTextLayout(own, format, wide, high)?;
                if cut {
                    let dots = self.write.CreateEllipsisTrimmingSign(format)?;
                    let trimming = DWRITE_TRIMMING {
                        granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                        ..Default::default()
                    };
                    row.SetTrimming(&trimming, &dots)?;
                }
                let blank = |&c: &u16| char::from_u32(c.into()).is_some_and(char::is_whitespace);
                let out = row.GetOverhangMetrics()?;
                let before = out.left.clamp(0., high);
                let width = match own.last() {
                    None => 0.,
                    Some(c) if blank(c) && !cut => {
                        let (mut x, mut y) = (0., 0.);
                        let mut hit = DWRITE_HIT_TEST_METRICS::default();
                        let last = own.len() as u32 - 1;
                        row.HitTestTextPosition(last, false, &mut x, &mut y, &mut hit)?;
                        before + x
                    }
                    Some(_) => before + wide + out.right,
                };
                rows.push((row, before, width));
            }
        }
        Ok(rows)
    }

    pub fn draw(&self, wic: &IWICImagingFactory, files: &Files, t: &Text) -> Result<Drawn> {
        let scale = t.scale.clamp(0.01, 100.);
        let family = self.family(&t.font, files)?;
        let letters = (t.height * scale).clamp(1., 2000.);
        let (rise, high) = (family.rise * letters, family.row * letters);
        // SAFETY: Every pointer is to a local that outlives its call, and the pixels are copied into a
        // vector of exactly the size that is given.
        unsafe {
            let format = self.write.CreateTextFormat(
                &family.name,
                family.fonts.as_ref(),
                family.weight,
                family.style,
                family.stretch,
                letters,
                w!("en-us"),
            )?;
            format.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, high, rise)?;
            let rows = self.rows(t, &format, scale, high)?;
            let width = rows.iter().fold(1_f32, |w, r| w.max(r.2));
            let height = high * rows.len().max(1) as f32;
            let start = |own: f32| match t.align {
                Align::Left => 0.,
                Align::Center => (width - own) / 2.,
                Align::Right => width - own,
            };
            // Letters may reach out of their row. The same on both sides, to keep the middle.
            let mut edge = [EDGE * scale.max(1.); 2];
            let smooth = edge[0];
            for (i, (row, before, own)) in rows.iter().enumerate().filter(|(_, r)| r.2 > 0.) {
                let (x, y) = (start(*own) + before, i as f32 * high);
                let out = row.GetOverhangMetrics()?;
                let beyond = [
                    (out.left - x).max(x + row.GetMaxWidth() + out.right - width),
                    (out.top - y).max(y + high + out.bottom - height),
                ];
                for (edge, beyond) in edge.iter_mut().zip(beyond) {
                    *edge = edge.max(beyond.min(letters * 2.) + smooth);
                }
            }
            let full = [width + edge[0] * 2., height + edge[1] * 2.];
            let less = (MOST / full[0].max(full[1])).min(1.);
            let [w, h] = full.map(|x| (x * less).ceil() as u32);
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
            let smaller = Matrix3x2 {
                m11: less,
                m22: less,
                ..Default::default()
            };
            to.SetTransform(&smaller);
            let white = D2D1_COLOR_F {
                r: 1.,
                g: 1.,
                b: 1.,
                a: 1.,
            };
            let white = to.CreateSolidColorBrush(&white, None)?;
            for (i, (row, before, own)) in rows.iter().enumerate() {
                let at = Vector2 {
                    x: edge[0] + start(*own) + before,
                    y: edge[1] + i as f32 * high,
                };
                let options = D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT;
                to.DrawTextLayout(at, row, &white, options);
            }
            to.EndDraw(None, None)?;
            let mut px = vec![0; w as usize * h as usize * 4];
            bitmap.CopyPixels(std::ptr::null(), w * 4, &mut px)?;
            Ok(Drawn {
                alpha: px.as_chunks::<4>().0.iter().map(|p| p[3]).collect(),
                w,
                h,
                room: Room {
                    picture: [w, h].map(|x| x as f32 / less / scale),
                    text: [width, height].map(|x| x / scale),
                    low: (high - rise) / 2. / scale,
                },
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
        assert!(large.w > a.w * 5 / 2 && (large.room.text[0] - a.room.text[0]).abs() < 1.);

        let long = Text {
            text: "một hai ba bốn năm sáu bảy tám".into(),
            width: Some(150.),
            ..one.clone()
        };
        let all = draw(&long);
        assert!(all.room.text[0] < 160. && all.room.text[1] > a.room.text[1] * 2.);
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
        assert_eq!(dots.room.text[1], two.room.text[1]);
        assert_ne!(dots.alpha, two.alpha);
        // A font that is not there falls back to one that is.
        assert!(
            draw(&Text {
                font: "fonts/no.ttf".into(),
                ..one.clone()
            })
            .alpha
            .contains(&255)
        );

        // As Wallpaper Engine does it: only spaces at the end count, but for the last one, and rows
        // are as high as the font says.
        let of = |text: &str| {
            let text = text.into();
            draw(&Text {
                text,
                ..one.clone()
            })
            .room
        };
        let [w, h] = of("HIH").text;
        assert_eq!(of("   HIH").text, [w, h]);
        assert_eq!(of("H\tIH\n").text, [w, h]);
        let space = of("HIH    ").text[0] - of("HIH   ").text[0];
        assert!((space - 40. * 0.278).abs() < 0.1, "{space}");
        let after = of("HIH   ").text[0] - w;
        assert!(after > space * 2. && after < space * 2.5);
        assert!((h - 40. * 1.149).abs() < 0.1 && (of("H\n\nH").text[1] - h * 3.).abs() < 0.1);
        assert!((of("H").low - 40. * (1.149 - 0.905) / 2.).abs() < 0.1);
        // Too long for a picture: smaller, not cut off.
        let line = draw(&Text {
            text: "HIH ".repeat(100) + "I",
            ..one
        });
        assert!(line.w == 4096 && line.room.text[0] > 5000.);
        assert!(line.room.picture[0] > line.room.text[0]);
    }
}
