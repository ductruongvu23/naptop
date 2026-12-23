//! Pictures. Only the size that the display needs goes to the graphics card.
#![allow(unsafe_code)]

use super::bytes::Reader;
use super::film::Film;
use super::gpu::Gpu;
use super::math::{ALL, NOTHING, Part, meet};
use std::borrow::Cow;
use windows::Win32::Graphics::Direct3D11::ID3D11ShaderResourceView;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::*;
use windows::Win32::System::Variant::VT_UI2;
use windows_core::{Result, w};

/// The largest side a card can hold.
const MAX_SIDE: u32 = 16384;
const MAX_UNPACKED: i32 = 1 << 30;
const MAX_FRAMES: i32 = 4096;

const SHARP: u32 = 1;
const CLAMP: u32 = 2;
const MOVING: u32 = 4;
const VIDEO: u32 = 32;

/// One frame of a moving picture: the sheet it is on, its place there and its time in seconds.
pub struct Frame {
    pub sheet: usize,
    pub time: f32,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

pub struct Picture {
    /// One for each sheet.
    pub views: Vec<ID3D11ShaderResourceView>,
    /// The size with the unused edge at the right and at the bottom, and the size of the picture
    /// itself. Both in the author's pixels, however small the picture on the card is.
    pub stored: [f32; 2],
    pub size: [f32; 2],
    pub sharp: bool,
    pub clamp: bool,
    /// As in Wallpaper Engine's files, -1 for a picture from elsewhere.
    pub format: i32,
    pub frames: Vec<Frame>,
    pub film: Option<Film>,
    /// Where the picture is not black. Only known when it was asked for.
    pub mask: Option<Part>,
    /// Where the picture, read as directions, points anywhere.
    pub flow: Option<Part>,
}

impl Picture {
    pub fn plain(view: ID3D11ShaderResourceView, w: f32, h: f32) -> Picture {
        Picture {
            views: vec![view],
            stored: [w, h],
            size: [w, h],
            sharp: false,
            clamp: true,
            format: -1,
            frames: Vec::new(),
            film: None,
            mask: None,
            flow: None,
        }
    }

    /// The frame to show after `time` seconds of a loop.
    pub fn frame_at(&self, time: f32) -> Option<&Frame> {
        let whole: f32 = self.frames.iter().map(|f| f.time).sum();
        let mut left = if whole > 0. {
            time.rem_euclid(whole)
        } else {
            0.
        };
        self.frames
            .iter()
            .find(|f| {
                left -= f.time;
                left < 0.
            })
            .or(self.frames.last())
    }
}

/// The start of a texture file.
struct Head {
    format: i32,
    flags: u32,
    stored: [u32; 2],
    size: [u32; 2],
    version: u8,
    sheets: i32,
    /// The pictures inside are whole PNG or JPEG files.
    encoded: bool,
    video: bool,
}

/// One size of a sheet.
#[derive(Clone, Copy)]
struct Level<'a> {
    w: u32,
    h: u32,
    /// The size after unpacking, when it is packed.
    packed: Option<i32>,
    data: &'a [u8],
}

fn digit(word: &[u8]) -> u8 {
    word.last().map_or(0, |c| c.saturating_sub(b'0'))
}

fn head(r: &mut Reader) -> Option<Head> {
    if r.word()? != b"TEXV0005" {
        return None;
    }
    r.word()?;
    let (format, flags) = (r.i32()?, r.u32()?);
    let (stored, size) = ([r.u32()?, r.u32()?], [r.u32()?, r.u32()?]);
    r.u32()?;
    let version = digit(r.word()?);
    Some(Head {
        format,
        flags,
        stored,
        size,
        version,
        sheets: r.i32()?,
        encoded: version >= 3 && r.i32()? != -1,
        video: version >= 4 && r.i32()? != 0,
    })
}

fn level<'a>(r: &mut Reader<'a>, version: u8) -> Option<Level<'a>> {
    let (w, h) = (r.u32()?, r.u32()?);
    let packed = if version >= 2 {
        let (packed, size) = (r.i32()?, r.i32()?);
        (packed != 0).then_some(size)
    } else {
        None
    };
    let size = usize::try_from(r.i32()?).ok()?;
    Some(Level {
        w,
        h,
        packed,
        data: r.take(size)?,
    })
}

fn frames(r: &mut Reader) -> Option<Vec<Frame>> {
    let version = digit(r.word()?);
    let count = r.i32()?.clamp(0, MAX_FRAMES);
    if version >= 3 {
        r.take(8)?;
    }
    let mut frames = Vec::new();
    for _ in 0..count {
        let sheet = usize::try_from(r.i32()?).ok()?;
        let mut number = || {
            if version == 1 {
                r.i32().map(|x| x as f32)
            } else {
                r.f32()
            }
        };
        let (time, x, y, w) = (number()?, number()?, number()?, number()?);
        // The two in the middle turn a frame on the sheet, which only packed fonts do.
        let (_, _, h) = (number()?, number()?, number()?);
        frames.push(Frame {
            sheet,
            time: time.max(0.001),
            x,
            y,
            w,
            h,
        });
    }
    Some(frames)
}

/// Where a video lies inside a texture file, from the first bytes of it.
pub struct Place {
    pub size: [u32; 2],
    pub at: u64,
    pub len: u64,
}

/// Bytes of a texture file that `video` needs.
pub const HEAD: u64 = 256;

pub fn video(bytes: &[u8]) -> Option<Place> {
    let mut r = Reader::new(bytes);
    let h = head(&mut r)?;
    if h.flags & VIDEO == 0 && !h.video {
        return None;
    }
    // Number of sizes, then width, height, packed, unpacked size and size of the first one.
    r.take(if h.version >= 2 { 20 } else { 12 })?;
    let len = u64::from(r.u32()?);
    Some(Place {
        size: h.size,
        at: r.position() as u64,
        len,
    })
}

/// How much larger than the display a picture may be, for one that is cut off at its edges.
pub fn spare(side: u32) -> u32 {
    side / 4 * 5
}

/// Reads a texture file, in the smallest size that is not smaller than `side`, the larger side of the
/// display. On sheets of frames that counts for one frame. `guard`: the picture says where an effect
/// works.
pub fn load(
    gpu: &Gpu,
    wic: &IWICImagingFactory,
    bytes: &[u8],
    side: u32,
    guard: bool,
) -> std::result::Result<Picture, String> {
    let short = || "the picture is cut short".to_string();
    let mut r = Reader::new(bytes);
    let head = head(&mut r).ok_or("not a picture that Naptop knows")?;
    let mut sheets: Vec<Vec<Level>> = Vec::new();
    for _ in 0..head.sheets {
        let count = r.i32().ok_or_else(short)?;
        let mut levels = Vec::new();
        for _ in 0..count {
            levels.push(level(&mut r, head.version).ok_or_else(short)?);
        }
        sheets.push(levels);
    }
    let first = sheets.first().and_then(|s| s.first()).ok_or_else(short)?;
    let mut picture = Picture {
        views: Vec::new(),
        stored: [first.w as f32, first.h as f32],
        size: head.size.map(|x| x as f32),
        sharp: head.flags & SHARP != 0,
        clamp: head.flags & CLAMP != 0,
        format: head.format,
        frames: Vec::new(),
        film: None,
        mask: None,
        flow: None,
    };
    let mut side = side;
    if head.flags & MOVING != 0 {
        picture.frames = frames(&mut r).unwrap_or_default();
        picture.frames.retain(|f| f.sheet < sheets.len());
        let largest = picture.frames.iter().map(|f| f.w.abs().max(f.h.abs()));
        let largest = largest.fold(1., f32::max);
        let sheet = picture.stored[0].max(picture.stored[1]);
        side = (side as f32 * (sheet / largest).max(1.)) as u32;
    }
    let guard = guard && sheets.len() == 1;
    for levels in &sheets {
        // The card takes a picture made of blocks only when all of them are whole.
        let whole = |l: &Level| !matches!(head.format, 4 | 6 | 7) || (l.w | l.h).is_multiple_of(4);
        let enough = |l: &&Level| l.w.max(l.h) >= side && whole(l);
        let level = levels.iter().rev().find(enough).or(levels.first());
        let level = level.ok_or_else(short)?;
        // The part of the stored picture that is in use.
        let used = [0, 1].map(|i| head.size[i] as f32 / head.stored[i].max(1) as f32);
        let view = show(
            gpu,
            wic,
            &head,
            level,
            spare(side),
            used,
            guard.then_some(&mut picture),
        )?;
        picture.views.push(view);
    }
    Ok(picture)
}

fn show(
    gpu: &Gpu,
    wic: &IWICImagingFactory,
    head: &Head,
    level: &Level,
    limit: u32,
    used: [f32; 2],
    guard: Option<&mut Picture>,
) -> std::result::Result<ID3D11ShaderResourceView, String> {
    let (mut w, mut h) = (level.w, level.h);
    if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE {
        return Err(format!("a picture of {w} × {h}"));
    }
    let mut px = Cow::Borrowed(level.data);
    if let Some(size) = level.packed {
        if !(0..=MAX_UNPACKED).contains(&size) {
            return Err("the picture is too large".into());
        }
        let unpacked = lz4_flex::block::decompress(&px, size as usize);
        px = Cow::Owned(unpacked.map_err(|e| e.to_string())?);
    }
    let mut format = head.format;
    if head.encoded {
        let image = decode(wic, &px, limit, false).map_err(|e| e.message())?;
        (w, h, format) = (image.w, image.h, 0);
        px = Cow::Owned(image.rgba);
    }
    let (kind, block, size) = match format {
        0 => (DXGI_FORMAT_R8G8B8A8_UNORM, 1, 4),
        4 => (DXGI_FORMAT_BC3_UNORM, 4, 16),
        6 => (DXGI_FORMAT_BC2_UNORM, 4, 16),
        7 => (DXGI_FORMAT_BC1_UNORM, 4, 8),
        8 => (DXGI_FORMAT_R8G8_UNORM, 1, 2),
        9 => (DXGI_FORMAT_R8_UNORM, 1, 1),
        x => return Err(format!("a picture of kind {x}")),
    };
    let (across, down) = (w.div_ceil(block), h.div_ceil(block));
    let size = size as usize;
    if px.len() < (across * down) as usize * size {
        return Err("the picture is cut short".into());
    }
    if let Some(picture) = guard {
        let content = [used[0] * w as f32, used[1] * h as f32];
        let part = |on: &dyn Fn(&[u8]) -> bool| {
            Some(bounds((across, down), block, content, &|i| {
                on(&px[i * size..][..size])
            }))
        };
        let rest = |x: u8| x.abs_diff(127) <= 1;
        picture.mask = match format {
            // The two colours of a block: both black means that all of it is.
            4 => part(&|b| b[8..12] != [0; 4]),
            7 => part(&|b| b[..4] != [0; 4]),
            0 | 8 | 9 => part(&|b| b[0] > 1),
            _ => None,
        };
        picture.flow = match format {
            0 | 8 => part(&|b| !rest(b[0]) || !rest(b[1])),
            _ => None,
        };
    }
    gpu.picture(&px, (w, h), kind, across * size as u32)
        .map_err(|e| e.message())
}

/// The smallest part of a picture around the blocks that `on` picks, with one pixel to spare.
fn bounds(blocks: (u32, u32), block: u32, content: [f32; 2], on: &dyn Fn(usize) -> bool) -> Part {
    let mut b = [u32::MAX, u32::MAX, 0, 0];
    for y in 0..blocks.1 {
        for x in 0..blocks.0 {
            if on((y * blocks.0 + x) as usize) {
                b = [b[0].min(x), b[1].min(y), b[2].max(x + 1), b[3].max(y + 1)];
            }
        }
    }
    if b[0] == u32::MAX {
        return NOTHING;
    }
    let part = |x: u32, more: f32, i: usize| ((x * block) as f32 + more) / content[i].max(1.);
    let all = [
        part(b[0], -1., 0),
        part(b[1], -1., 1),
        part(b[2], 1., 0),
        part(b[3], 1., 1),
    ];
    meet(all, ALL)
}

pub fn factory() -> Result<IWICImagingFactory> {
    // SAFETY: COM runs on this thread for as long as the scene lives.
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
}

pub struct Image {
    pub rgba: Vec<u8>,
    pub w: u32,
    pub h: u32,
    /// Before it was made smaller.
    pub full: (u32, u32),
}

/// How a photo has to be turned, as the camera wrote it down: 1 is upright.
fn upright(frame: &IWICBitmapFrameDecode) -> u16 {
    let mut v = PROPVARIANT::default();
    // SAFETY: The value is a local, and only read as what it says it is.
    unsafe {
        let found = frame
            .GetMetadataQueryReader()
            .and_then(|r| r.GetMetadataByName(w!("System.Photo.Orientation"), &mut v));
        let v = &v.Anonymous.Anonymous;
        if found.is_ok() && v.vt == VT_UI2 {
            v.Anonymous.uiVal
        } else {
            1
        }
    }
}

/// Turns a picture the right way up.
fn turn(i: Image, how: u16) -> Image {
    if !(2..=8).contains(&how) {
        return i;
    }
    let sideways = how >= 5;
    let (w, h) = if sideways { (i.h, i.w) } else { (i.w, i.h) };
    let from = i.rgba.as_chunks::<4>().0;
    let mut rgba = Vec::with_capacity(i.rgba.len());
    for y in 0..h {
        for x in 0..w {
            let (rx, ry) = (w - 1 - x, h - 1 - y);
            let (x, y) = match how {
                2 => (rx, y),
                3 => (rx, ry),
                4 => (x, ry),
                5 => (y, x),
                6 => (y, rx),
                7 => (ry, rx),
                _ => (ry, x),
            };
            rgba.extend(from[(y * i.w + x) as usize]);
        }
    }
    let full = match sideways {
        true => (i.full.1, i.full.0),
        false => i.full,
    };
    Image { rgba, w, h, full }
}

/// Opens a PNG, JPEG or another picture file, smaller when a side is larger than `limit`.
/// `multiplied`: with its colours multiplied by its alpha.
pub fn decode(
    wic: &IWICImagingFactory,
    bytes: &[u8],
    limit: u32,
    multiplied: bool,
) -> Result<Image> {
    decode_one(wic, bytes, limit, multiplied, |_| 0)
}

/// The picture in the middle of an animated one.
pub fn decode_middle(wic: &IWICImagingFactory, bytes: &[u8], limit: u32) -> Result<Image> {
    decode_one(wic, bytes, limit, false, |count| count / 2)
}

fn decode_one(
    wic: &IWICImagingFactory,
    bytes: &[u8],
    limit: u32,
    multiplied: bool,
    which: impl Fn(u32) -> u32,
) -> Result<Image> {
    // SAFETY: The stream reads from `bytes`, which outlives everything made from it here.
    unsafe {
        let stream = wic.CreateStream()?;
        stream.InitializeFromMemory(bytes)?;
        let decoder =
            wic.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
        let frame = decoder.GetFrame(which(decoder.GetFrameCount()?))?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h)?;
        let full = (w, h);
        let how = upright(&frame);
        let most = limit.clamp(1, MAX_SIDE);
        if w.max(h) > most {
            let part = f64::from(most) / f64::from(w.max(h));
            [w, h] = [w, h].map(|x| (f64::from(x) * part).round().max(1.) as u32);
        }
        let mut source: IWICBitmapSource = frame.into();
        if (w, h) != full {
            let smaller = wic.CreateBitmapScaler()?;
            smaller.Initialize(&source, w, h, WICBitmapInterpolationModeFant)?;
            source = smaller.into();
        }
        let rgba = wic.CreateFormatConverter()?;
        rgba.Initialize(
            &source,
            if multiplied {
                &GUID_WICPixelFormat32bppPRGBA
            } else {
                &GUID_WICPixelFormat32bppRGBA
            },
            WICBitmapDitherTypeNone,
            None,
            0.,
            WICBitmapPaletteTypeCustom,
        )?;
        let mut px = vec![0; w as usize * h as usize * 4];
        rgba.CopyPixels(std::ptr::null(), w * 4, &mut px)?;
        let rgba = px;
        Ok(turn(Image { rgba, w, h, full }, how))
    }
}

#[cfg(test)]
mod tests {
    use super::super::gpu::{Blend, Card, Input, Vertex};
    use super::super::shader::{Program, Source};
    use super::*;
    use std::rc::Rc;

    fn texture(format: i32, w: u32, h: u32, levels: &[(u32, u32, &[u8])], packed: bool) -> Vec<u8> {
        let mut b = b"TEXV0005\0TEXI0001\0".to_vec();
        let mut put = |x: u32| b.extend(x.to_le_bytes());
        for x in [format as u32, CLAMP, w, h, w, h, 0] {
            put(x);
        }
        b.extend(b"TEXB0003\0");
        let mut put = |x: u32| b.extend(x.to_le_bytes());
        for x in [1, u32::MAX, levels.len() as u32] {
            put(x);
        }
        for (w, h, px) in levels {
            let data = if packed {
                lz4_flex::block::compress(px)
            } else {
                px.to_vec()
            };
            for x in [
                *w,
                *h,
                u32::from(packed),
                px.len() as u32,
                data.len() as u32,
            ] {
                b.extend(x.to_le_bytes());
            }
            b.extend(data);
        }
        b
    }

    /// Draws a picture over a small target and gives the first pixel: blue, green, red.
    fn color(gpu: &Gpu, p: &Picture) -> [u8; 3] {
        let source = Source::plain(
            "struct L { float4 at : SV_POSITION; };
             L entry(float4 p : POINT0) { L l; l.at = float4(p.xy, 0, 1); return l; }",
            "Texture2D t : register(t0);
             float4 entry(float4 at : SV_POSITION) : SV_TARGET { return float4(t.Load(int3(0, 0, 0)).rgb, 1); }",
            &[("float4", "a_Position")],
        );
        let program = Rc::new(Program::new(&gpu.device, source, ["v", "p"]).unwrap());
        let target = gpu.target(2, 2, 1, DXGI_FORMAT_R8G8B8A8_UNORM).unwrap();
        let corner = |x: f32, y: f32| Vertex {
            at: [x, y, 0., 1.],
            ..Default::default()
        };
        let quad = vec![
            corner(-1., 1.),
            corner(1., 1.),
            corner(-1., -1.),
            corner(1., -1.),
        ];
        let input = Input {
            slot: 0,
            view: p.views[0].clone(),
            clamp: true,
            sharp: true,
        };
        let d = gpu.prepare(
            &program,
            Blend::Off,
            quad,
            None,
            vec![input],
            &|_| None,
            &|_| 0,
        );
        gpu.draw(&d, &target, None).unwrap();
        let px = gpu.read(&target.texture).unwrap();
        [px[0], px[1], px[2]]
    }

    #[test]
    fn every_format_shows_its_color() {
        // SAFETY: COM is not used on this thread yet.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).unwrap() };
        let (gpu, wic) = (Gpu::new(Card::Software).unwrap(), factory().unwrap());
        // Pure red as two end colours of a compressed block, with every pixel on the first one.
        let block = [0x00, 0xf8, 0x00, 0xf8, 0, 0, 0, 0];
        let opaque = [255, 255, 0, 0, 0, 0, 0, 0];
        let bc3 = [opaque, block].concat();
        let bc2 = [[255; 8], block].concat();
        let red = [0, 0, 255];
        for (format, px, want) in [
            (0, [255, 0, 0, 255].repeat(16), red),
            (4, bc3, red),
            (6, bc2, red),
            (7, block.to_vec(), red),
            (8, [255, 0].repeat(16), red),
            (9, vec![255; 16], red),
        ] {
            for packed in [false, true] {
                let file = texture(format, 4, 4, &[(4, 4, &px)], packed);
                let p = load(&gpu, &wic, &file, 4096, true).unwrap();
                assert_eq!(color(&gpu, &p), want, "format {format}");
                assert!(p.clamp && !p.sharp && p.size == [4., 4.]);
                for end in (0..file.len()).step_by(7) {
                    assert!(load(&gpu, &wic, &file[..end], 4096, true).is_err());
                }
            }
        }
        // The large size stays in the file when the display is small.
        let (large, small) = ([0, 255, 0, 255].repeat(64), [255, 0, 0, 255].repeat(16));
        let file = texture(0, 8, 8, &[(8, 8, &large), (4, 4, &small)], false);
        assert_eq!(
            color(&gpu, &load(&gpu, &wic, &file, 8, false).unwrap()),
            [0, 255, 0]
        );
        let p = load(&gpu, &wic, &file, 4, false).unwrap();
        assert_eq!((color(&gpu, &p), p.stored), (red, [8., 8.]));
        // One between the two would look blurred with the small size.
        let p = load(&gpu, &wic, &file, 5, false).unwrap();
        assert_eq!(color(&gpu, &p), [0, 255, 0]);
        // Six pixels are one and a half blocks.
        let green = [0xe0, 0x07, 0xe0, 0x07, 0, 0, 0, 0].repeat(4);
        let small = block.repeat(4);
        let file = texture(7, 8, 8, &[(8, 8, &green), (6, 6, &small)], false);
        let p = load(&gpu, &wic, &file, 5, false).unwrap();
        assert_eq!(color(&gpu, &p), [0, 255, 0]);
    }

    #[test]
    fn an_animated_picture_shows_its_middle() {
        // SAFETY: COM is not used on this thread yet.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).unwrap() };
        // One pixel, three pictures: black, white, black.
        let mut gif = b"GIF89a\x01\0\x01\0\x80\0\0\0\0\0\xFF\xFF\xFF".to_vec();
        for codes in [0x44, 0x4C, 0x44] {
            gif.extend([0x2C, 0, 0, 0, 0, 1, 0, 1, 0, 0, 2, 2, codes, 1, 0]);
        }
        gif.push(0x3B);
        let wic = factory().unwrap();
        assert_eq!(
            decode(&wic, &gif, 9, false).unwrap().rgba,
            [0, 0, 0, 255],
            "the first"
        );
        assert_eq!(decode_middle(&wic, &gif, 9).unwrap().rgba, [255; 4]);
    }

    #[test]
    fn a_mask_knows_where_it_is() {
        let on = |i: usize| i == 5 || i == 10;
        // 4 × 4 blocks of one pixel, two of them lit: (1, 1) and (2, 2).
        assert_eq!(bounds((4, 4), 1, [4., 4.], &on), [0., 0., 1., 1.]);
        assert_eq!(bounds((4, 4), 1, [8., 8.], &on), [0., 0., 0.5, 0.5]);
        assert_eq!(bounds((4, 4), 1, [4., 4.], &|_| false), NOTHING);
    }

    #[test]
    fn frames_follow_each_other() {
        let mut p = Vec::new();
        for i in 0..3 {
            p.push(Frame {
                sheet: i,
                time: 0.5,
                x: 0.,
                y: 0.,
                w: 1.,
                h: 1.,
            });
        }
        let whole: f32 = p.iter().map(|f| f.time).sum();
        assert_eq!(whole, 1.5);
        let gpu = Gpu::new(Card::Software).unwrap();
        let view = gpu
            .picture(&[0; 4], (1, 1), DXGI_FORMAT_R8G8B8A8_UNORM, 4)
            .unwrap();
        let mut picture = Picture::plain(view, 1., 1.);
        assert!(picture.frame_at(1.).is_none());
        picture.frames = p;
        let at = |t| picture.frame_at(t).unwrap().sheet;
        assert_eq!(
            [at(0.), at(0.49), at(0.5), at(1.2), at(1.5), at(-0.1)],
            [0, 0, 1, 2, 0, 2]
        );
    }
}
