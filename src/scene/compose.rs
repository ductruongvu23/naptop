//! Turns the layers of a scene into draws, and leaves out what is there already or cannot be seen.

use super::engine::{BACK, Scene};
use super::gpu::{Blend, Draw, Input, Order, SLOTS, Target, Vertex, flat, hash};
use super::layer::{Buffer, Effect, Layer, Material, Name, Particles, Pass, Size};
use super::math::*;
use super::native::spectrum as spread;
use super::particle::{Look, Particle, System};
use super::plan::{Plan, fresh};
use super::shader::Program;
use super::tex::Picture;
use super::text::{Align, Room, Text};
use crate::look::cover_crop;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use windows::Win32::Graphics::Direct3D11::ID3D11ShaderResourceView;
use windows::Win32::Graphics::Dxgi::Common::*;

/// The largest side of a picture that a layer is put together in.
const MOST: u32 = 4096;
/// Pictures that nobody asked for since this many frames are thrown away.
const PATIENCE: u64 = 300;
/// Points of text in one unit of a scene, as Wallpaper Engine counts them.
const POINT: f32 = 300. / 72.;
/// Shaders get the time as a number with 24 bits. After this many seconds it starts over, before
/// movements begin to stutter.
const LONGEST: f64 = 8. * 3600.;

/// A picture on its way into a shader.
#[derive(Clone)]
pub struct Sight {
    pub view: ID3D11ShaderResourceView,
    /// Width and height as they are stored, then those of the picture itself.
    pub size: [f32; 4],
    pub clamp: bool,
    pub sharp: bool,
    pub format: i32,
}

impl Sight {
    pub fn of(target: &Target, w: f32, h: f32) -> Sight {
        Sight {
            view: target.view.clone(),
            size: [w, h, w, h],
            clamp: true,
            sharp: false,
            format: -1,
        }
    }
}

pub enum Found {
    Nothing,
    Is(Sight),
    /// What is on the screen so far. Only copied when the shader really looks at it.
    Screen,
}

/// Colours of a layer.
#[derive(Clone, Copy)]
pub struct Tone {
    pub color: [f32; 3],
    pub alpha: f32,
}

pub const PLAIN: Tone = Tone {
    color: [1.; 3],
    alpha: 1.,
};

/// A draw before its shader is known.
pub struct Wish<'a> {
    pub material: &'a Material,
    /// Switches on top of those of the material.
    pub extra: &'a [(&'static str, i64)],
    pub find: &'a dyn Fn(usize, Option<&Name>) -> Found,
    pub blend: Blend,
    pub vertices: Vec<Vertex>,
    pub order: Option<Order>,
    pub tone: Tone,
    /// From the vertices to the picture that is drawn on, to the screen, and to the scene.
    pub onto: Matrix,
    pub place: Matrix,
    pub world: Matrix,
    /// From a square of -1 to 1 around the layer to the screen.
    pub screen: Matrix,
    /// The layer that this effect works on. Shaders of effects take the corners in its units, or as
    /// that square.
    pub effect_on: Option<&'a Shape>,
    /// Numbers that only this draw has.
    pub more: &'a dyn Fn(&str) -> Option<Vec<f32>>,
    /// Goes straight on the screen, and only this part of it matters.
    pub on_screen: Option<Pixels>,
    /// A picture that is made anew for every frame, and the name that says what is on it.
    pub known: Option<(&'a ID3D11ShaderResourceView, u64)>,
}

pub fn no_more(_: &str) -> Option<Vec<f32>> {
    None
}

impl<'a> Wish<'a> {
    /// Covers all of a picture.
    pub fn new(material: &'a Material, find: &'a dyn Fn(usize, Option<&Name>) -> Found) -> Self {
        Wish {
            material,
            extra: &[],
            find,
            blend: Blend::Off,
            vertices: quad(2., 2., ALL),
            order: None,
            tone: PLAIN,
            onto: IDENTITY,
            place: IDENTITY,
            world: IDENTITY,
            screen: IDENTITY,
            effect_on: None,
            more: &no_more,
            on_screen: None,
            known: None,
        }
    }
}

/// What a picture to draw on is for.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Use {
    /// The two pictures that any layer of this size is put together in.
    Shared(bool),
    /// The same for a layer whose picture others need.
    Own(i64, bool),
    /// The first steps of a layer, as long as they stay the same.
    Kept(i64, bool),
    /// A copy of them to go on with.
    Mine(i64, bool),
    /// A helper picture of an effect.
    Helper(Rc<str>),
    /// One that lasts, with the layer and the number of the effect.
    Lasting(i64, usize, Rc<str>),
    Screen,
    /// A copy of the screen for shaders that read it.
    Behind,
    Glow(usize),
}

type Key = (Use, u32, u32, i32);
/// A layer, one of its effects, and the name of a buffer in it.
type Place = (i64, usize, Rc<str>);

/// What is known about a layer from the last frame.
#[derive(Default)]
struct Memory {
    /// What each step made.
    names: Vec<u64>,
    /// Number of first steps that did not change.
    same: usize,
    /// What the copy in `Use::Mine` started from.
    base: u64,
}

/// Everything that lasts from one frame to the next.
#[derive(Default)]
pub struct Studio {
    pub plan: RefCell<Plan>,
    pool: RefCell<HashMap<Key, (Rc<Target>, u64)>>,
    programs: RefCell<HashMap<u64, Option<Rc<Program>>>>,
    memory: RefCell<HashMap<(i64, bool), Memory>>,
    /// The pictures of layers for other layers, for this frame.
    finished: RefCell<HashMap<i64, Option<Sight>>>,
    /// Which picture a lasting buffer is, after two of them changed places.
    places: RefCell<HashMap<Place, Rc<str>>>,
    frame: Cell<u64>,
}

impl Studio {
    pub fn begin(&self) {
        let now = self.frame.get() + 1;
        self.frame.set(now);
        self.finished.borrow_mut().clear();
        if now.is_multiple_of(PATIENCE) {
            let mut pool = self.pool.borrow_mut();
            pool.retain(|_, (_, used)| *used + PATIENCE > now);
        }
    }

    /// Forgets all pictures, for a new size.
    pub fn empty(&self) {
        self.pool.borrow_mut().clear();
        self.memory.borrow_mut().clear();
    }

    pub fn forget_layer(&self, id: i64) {
        let mut memory = self.memory.borrow_mut();
        memory.remove(&(id, false));
        memory.remove(&(id, true));
    }
}

/// Where a layer is, and how large.
pub struct Shape {
    pub world: Matrix,
    /// From the layer's own units to the screen.
    pub place: Matrix,
    pub size: [f32; 2],
    text: Option<(ID3D11ShaderResourceView, Room)>,
    /// Pixels for one unit, across and down.
    scale: [f32; 2],
}

impl Shape {
    /// From a square of -1 to 1 around the layer to the screen.
    fn square(&self) -> Matrix {
        multiply(
            &scaled(self.size[0] / 2., self.size[1] / 2., 1.),
            &self.place,
        )
    }
}

/// A flat square around the middle, `uv` from its top left to its bottom right corner.
pub fn quad(w: f32, h: f32, uv: Part) -> Vec<Vertex> {
    let (w, h) = (w / 2., h / 2.);
    let corner = |x, y, u, v| Vertex {
        at: [x, y, 0., 1.],
        uv: [u, v, 0., 1.],
        color: [1.; 4],
        ..Default::default()
    };
    vec![
        corner(-w, h, uv[0], uv[1]),
        corner(w, h, uv[2], uv[1]),
        corner(-w, -h, uv[0], uv[3]),
        corner(w, -h, uv[2], uv[3]),
    ]
}

/// The next larger size out of a few, so that a layer that grows does not need a new picture each time.
fn step(x: u32) -> u32 {
    let p = x.max(64).next_power_of_two();
    if x <= p / 4 * 3 && p > 64 {
        p / 4 * 3
    } else {
        p
    }
}

/// Groups of a spectrum: the highest of the numbers that each one stands for.
fn spectrum(levels: &[f32], n: usize) -> Vec<f32> {
    let part = levels.len() / n;
    let highest = |c: &[f32]| c.iter().copied().fold(0., f32::max);
    levels.chunks(part).map(highest).collect()
}

impl Scene {
    pub fn plan(&self) -> std::cell::RefMut<'_, Plan> {
        self.studio.plan.borrow_mut()
    }

    fn steps(&self) -> usize {
        self.plan().len()
    }

    fn seen(&self, view: &ID3D11ShaderResourceView) -> u64 {
        self.plan().seen(view)
    }

    /// A picture to draw on, the same one as long as somebody asks for it.
    pub fn target(
        &self,
        what: Use,
        w: u32,
        h: u32,
        format: Option<DXGI_FORMAT>,
    ) -> Option<Rc<Target>> {
        let samples = if what == Use::Screen { self.smooth } else { 1 };
        let format = format.unwrap_or(self.format);
        let key = (what, w, h, format.0);
        let now = self.studio.frame.get();
        if let Some((t, used)) = self.studio.pool.borrow_mut().get_mut(&key) {
            *used = now;
            return Some(t.clone());
        }
        match self.gpu.target(w, h, samples, format) {
            Ok(t) => {
                let t = Rc::new(t);
                self.plan().renew(&t.view);
                self.studio.pool.borrow_mut().insert(key, (t.clone(), now));
                Some(t)
            }
            Err(e) => {
                self.notes
                    .add("", format!("no room for a picture: {}", e.message()));
                None
            }
        }
    }

    fn program(
        &self,
        m: &Material,
        extra: &[(&'static str, i64)],
        have: u32,
        formats: &[i32],
    ) -> Option<Rc<Program>> {
        let key = hash((extra, have, formats));
        if let Some(p) = m.programs.borrow().iter().find(|p| p.0 == key) {
            return p.1.clone();
        }
        let mut switches = m.switches.clone();
        switches.extend(extra.iter().map(|(k, v)| ((*k).into(), *v)));
        for (i, f) in formats.iter().enumerate().filter(|f| *f.1 >= 0) {
            switches
                .entry(format!("TEX{i}FORMAT"))
                .or_insert(i64::from(*f));
        }
        let all = hash((&m.shader, &switches, have));
        let known = self.studio.programs.borrow().get(&all).cloned();
        let program = known.unwrap_or_else(|| {
            let made = self.build(&m.shader, &switches, have);
            self.studio.programs.borrow_mut().insert(all, made.clone());
            made
        });
        m.programs.borrow_mut().push((key, program.clone()));
        program
    }

    /// What is on the screen at this point. For a draw on the screen itself, and for a screen with
    /// several samples per pixel, it has to be a copy.
    pub fn behind(&self, on_screen: Option<Pixels>) -> Option<Sight> {
        let screen = self.screen()?;
        let (w, h) = (screen.w as f32, screen.h as f32);
        if screen.samples == 1 && on_screen.is_none() {
            return Some(Sight::of(&screen, w, h));
        }
        let copy = self.target(Use::Behind, screen.w, screen.h, None)?;
        self.plan().copy(&screen, &copy, on_screen, false);
        Some(Sight::of(&copy, w, h))
    }

    fn sight(&self, p: &Picture) -> Option<Sight> {
        let sheet = self.frame_of(p).map_or(0, |f| f.sheet);
        let view = p.views.get(sheet).or(p.views.first())?;
        Some(Sight {
            view: view.clone(),
            size: [p.stored[0], p.stored[1], p.size[0], p.size[1]],
            clamp: p.clamp,
            sharp: p.sharp,
            format: p.format,
        })
    }

    /// A picture by its name, for anything that is not an effect.
    pub fn find(&self, name: Option<&Name>) -> Found {
        match name {
            None | Some(Name::Input) => Found::Nothing,
            Some(Name::Buffer(_)) => Found::Screen,
            Some(Name::Layer(id)) => {
                let finished = self.studio.finished.borrow();
                let found = finished.get(id).cloned().flatten();
                found.map_or(Found::Nothing, Found::Is)
            }
            Some(name) => {
                let picture = self.picture(name).and_then(|p| self.sight(&p));
                picture.map_or(Found::Nothing, Found::Is)
            }
        }
    }

    /// Finds the shader and the pictures for a draw, and fills in all numbers.
    pub fn draw(&self, mut w: Wish) -> Option<Draw> {
        let m = w.material;
        let count = m.pictures.len().clamp(10, SLOTS);
        let mut found: Vec<Found> = (0..SLOTS)
            .map(|i| match i < count {
                true => (w.find)(i, m.pictures.get(i).and_then(Option::as_ref)),
                false => Found::Nothing,
            })
            .collect();
        let mut have = 0;
        let mut formats = [-1; SLOTS];
        for (i, f) in found.iter().enumerate() {
            if !matches!(f, Found::Nothing) {
                have |= 1 << i;
            }
            if let Found::Is(s) = f {
                formats[i] = s.format;
            }
        }
        let p = self.program(m, w.extra, have, &formats)?;
        if let Some(sh) = w.effect_on
            && p.asks("g_ModelViewProjectionMatrix")
        {
            w.vertices = quad(sh.size[0], sh.size[1], ALL);
            w.onto = scaled(2. / sh.size[0], 2. / sh.size[1], 1.);
            (w.place, w.world) = (sh.place, sh.world);
        }
        for (i, f) in found.iter_mut().enumerate().filter(|f| p.reads(f.0)) {
            if matches!(f, Found::Nothing) {
                let usual = p.pictures.iter().find(|x| x.0 == i);
                let usual = usual.and_then(|x| Name::read(x.1.as_deref()?));
                *f = self.find(usual.as_ref());
            }
            if matches!(f, Found::Screen) {
                *f = self.behind(w.on_screen).map_or(Found::Nothing, Found::Is);
            }
            if matches!(f, Found::Nothing) {
                *f = Found::Is(Sight {
                    view: self.white.clone(),
                    size: [1.; 4],
                    clamp: true,
                    sharp: false,
                    format: -1,
                });
            }
        }
        let sights: Vec<Option<Sight>> = found
            .into_iter()
            .map(|f| if let Found::Is(s) = f { Some(s) } else { None })
            .collect();
        let inputs = sights.iter().enumerate().filter_map(|(slot, s)| {
            let s = s.as_ref()?;
            Some(Input {
                slot,
                view: s.view.clone(),
                clamp: s.clamp,
                sharp: s.sharp,
            })
        });
        let value = |key: &str| -> Option<Vec<f32>> {
            if let Some(v) = (w.more)(key) {
                return Some(v);
            }
            if let Some((name, usual)) = p.materials.get(key).filter(|_| key != "g_Alpha") {
                let set = m.numbers.get(name).map(|s| s.few(self.time));
                let v = match set {
                    Some(f) if f.n > 0 => f.x[..f.n].to_vec(),
                    _ if usual.is_empty() => return self.input(key, &w, &sights),
                    _ => usual.clone(),
                };
                return Some(v);
            }
            self.input(key, &w, &sights)
        };
        let seen = |view: &ID3D11ShaderResourceView| match w.known {
            Some((known, name)) if known == view => name,
            _ => self.seen(view),
        };
        let (vertices, order) = (w.vertices.clone(), w.order.clone());
        let inputs = inputs.collect();
        Some(
            self.gpu
                .prepare(&p, w.blend, vertices, order, inputs, &value, &seen),
        )
    }

    /// The numbers that Wallpaper Engine gives to every shader.
    fn input(&self, key: &str, w: &Wish, sights: &[Option<Sight>]) -> Option<Vec<f32>> {
        if let Some(rest) = key.strip_prefix("g_Texture") {
            let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
            let size = sights
                .get(rest[..digits].parse::<usize>().ok()?)?
                .as_ref()?
                .size;
            return match &rest[digits..] {
                "Resolution" => Some(size.to_vec()),
                "Texel" => Some(vec![1. / size[0], 1. / size[1], size[0], size[1]]),
                "Rotation" => Some(vec![1., 0., 0., 1.]),
                "Translation" => Some(vec![0., 0.]),
                _ => None,
            };
        }
        if let Some(rest) = key.strip_prefix("g_AudioSpectrum") {
            let (left, right) = self.levels.split_at(64);
            let side = if rest.ends_with("Right") { right } else { left };
            let n = rest.trim_end_matches(char::is_alphabetic).parse().ok()?;
            return matches!(n, 16 | 32 | 64).then(|| spectrum(side, n));
        }
        let (sw, sh) = (self.view.size.0 as f32, self.view.size.1 as f32);
        if w.material.shader[1].starts_with("own:") {
            // The names in own.hlsl.
            match key {
                "time" => return Some(vec![(self.time % LONGEST) as f32]),
                "screen" => return Some(vec![sw, sh]),
                "mouse" => {
                    let (x, y) = (self.mouse[0] * 2. - 1., 1. - self.mouse[1] * 2.);
                    let at = apply(&back(&w.screen)?, x, y);
                    return Some(vec![at[0] / 2. + 0.5, 0.5 - at[1] / 2.]);
                }
                "sound" => {
                    let mut all = spread(&self.levels, 64);
                    all.truncate(64);
                    return Some(all);
                }
                _ => {}
            }
        }
        let t = &w.tone;
        Some(match key {
            "g_ModelViewProjectionMatrix" => flat(&w.onto),
            "g_ModelViewProjectionMatrixInverse" => flat(&inverse(&w.onto)),
            "g_EffectModelViewProjectionMatrix" => flat(&w.place),
            "g_EffectModelViewProjectionMatrixInverse" => flat(&inverse(&w.place)),
            "g_EffectTextureProjectionMatrix" => flat(&w.screen),
            "g_EffectTextureProjectionMatrixInverse" => flat(&inverse(&w.screen)),
            "g_ModelMatrix" | "g_EffectModelMatrix" | "g_ModelViewMatrix" => flat(&w.world),
            "g_ModelMatrixInverse" => flat(&inverse(&w.world)),
            "g_ViewProjectionMatrix" => flat(&self.view.matrix),
            "g_Time" => vec![(self.time % LONGEST) as f32],
            "g_Frametime" => vec![self.step],
            "g_Daytime" => vec![self.day],
            "g_PointerPosition" => self.mouse.to_vec(),
            "g_PointerPositionLast" => self.last_mouse.to_vec(),
            "g_PointerState" => vec![0., 0., f32::from(u8::from(self.down)), 0.],
            "g_ParallaxPosition" => self.leaning.to_vec(),
            "g_Screen" => vec![sw, sh, sw / sh],
            "g_TexelSize" => vec![1. / sw, 1. / sh],
            "g_TexelSizeHalf" => vec![0.5 / sw, 0.5 / sh],
            "g_TextureReductionScale" => vec![1.],
            "g_Color" => t.color.to_vec(),
            "g_Color4" => vec![t.color[0], t.color[1], t.color[2], t.alpha],
            "g_Alpha" => vec![t.alpha],
            // These two belong to materials, not to layers.
            "g_UserAlpha" | "g_Brightness" => vec![1.],
            "g_LightAmbientColor" => self.ambient.to_vec(),
            "g_LightSkylightColor" => self.skylight.to_vec(),
            "g_OrientationRight" | "g_ViewRight" => vec![1., 0., 0.],
            "g_OrientationUp" | "g_ViewUp" => vec![0., 1., 0.],
            "g_OrientationForward" | "g_ViewForward" => vec![0., 0., 1.],
            "g_EyePosition" => vec![self.canvas[0] / 2., self.canvas[1] / 2., 1000.],
            _ => return None,
        })
    }

    fn tone(&self, l: &Layer) -> Tone {
        let light = self.light(l, "brightness");
        Tone {
            color: l.three("color", self.time, 1.).map(|c| c * light),
            alpha: l.number("alpha", self.time, 1.),
        }
    }

    /// How bright an author made something. As in Wallpaper Engine it only counts where colours can
    /// be brighter than white.
    fn light(&self, l: &Layer, key: &str) -> f32 {
        match self.deep() {
            true => l.number(key, self.time, 1.),
            false => 1.,
        }
    }

    /// A text as a picture, drawn anew only when something about it changed.
    fn writing(&self, l: &Layer, scale: f32) -> Option<(ID3D11ShaderResourceView, Room)> {
        let text = l.text("text");
        if text.trim().is_empty() {
            return None;
        }
        let (font, align) = (l.text("font"), l.text("horizontalalign"));
        let limit = |on: &str, key: &str| {
            let x = l.number(key, self.time, 0.);
            (l.yes(on, self.time, false) && x > 0.).then_some(x)
        };
        let wanted = Text {
            text: text.into_owned(),
            font: if font.is_empty() {
                "systemfont_arial".into()
            } else {
                font.into_owned()
            },
            height: l.number("pointsize", self.time, 32.) * POINT,
            align: match &*align {
                a if a.contains("left") => Align::Left,
                a if a.contains("right") => Align::Right,
                _ => Align::Center,
            },
            width: limit("limitwidth", "maxwidth"),
            rows: limit("limitrows", "maxrows").map(|n| n as u32),
            dots: l.yes("limituseellipsis", self.time, false),
            scale: (scale * 8.).ceil().max(1.) / 8.,
        };
        if let Some((text, view, room)) = &*l.written.borrow()
            && *text == wanted
        {
            return Some((view.clone(), *room));
        }
        let made = self
            .fonts
            .draw(&self.wic, &self.files, &wanted)
            .and_then(|d| {
                let size = (d.w, d.h);
                let view = self
                    .gpu
                    .picture(&d.alpha, size, DXGI_FORMAT_R8_UNORM, d.w)?;
                Ok((view, d.room))
            });
        match made {
            Ok((view, room)) => {
                self.plan().renew(&view);
                self.sizes
                    .borrow_mut()
                    .push((l.id, room.text.map(f32::round)));
                *l.written.borrow_mut() = Some((wanted, view.clone(), room));
                Some((view, room))
            }
            Err(e) => {
                self.notes.add(&l.name, format!("text: {}", e.message()));
                None
            }
        }
    }

    /// None when there is nothing to see of it.
    pub fn shape(&self, l: &Layer) -> Option<Shape> {
        let middle = moved(self.canvas[0] / 2., self.canvas[1] / 2., 0.);
        let world = if l.full { middle } else { self.world(l) };
        let s = stretch(&world);
        let scale = [s[0] * self.view.scale[0], s[1] * self.view.scale[1]];
        if scale[0] < 1e-6 || scale[1] < 1e-6 {
            return None;
        }
        let text = match l.is_text {
            true => Some(self.writing(l, scale[0].max(scale[1]))?),
            false => None,
        };
        let own = match &text {
            Some(t) => t.1.text,
            None if l.full => self.in_view(),
            None => self.size(l),
        };
        let size = match &text {
            // The room around a text is only drawn when something can be in it.
            Some(_) if l.effects.iter().any(|e| e.on(self.time)) || self.background(l)[3] > 0. => {
                let padding = l.two("padding", self.time).unwrap_or([0.; 2]);
                [own[0] + padding[0] * 2., own[1] + padding[1] * 2.]
            }
            Some(t) => t.1.picture,
            None => own,
        };
        if size[0] < 0.5 || size[1] < 0.5 {
            return None;
        }
        let align = match l.is_text {
            true => l.text("horizontalalign") + l.text("verticalalign"),
            false => l.text("alignment"),
        };
        let side = |less: &str, more: &str| {
            if align.contains(less) {
                0.5
            } else if align.contains(more) {
                -0.5
            } else {
                0.
            }
        };
        let (x, y) = (side("left", "right"), side("bottom", "top"));
        // In a wallpaper made in Naptop a text is in the middle of the box that one moves around.
        let lower = y == 0. && !self.made_here();
        let low = text.as_ref().filter(|_| lower).map_or(0., |t| t.1.low);
        // The middle of a shape is that of its square, whatever part of it there is.
        let [x0, y0, x1, y1] = l.square.unwrap_or(ALL);
        let off = [x0 + x1 - 1., 1. - y0 - y1].map(|x| x / 2. * self.canvas[1]);
        let own = moved(x * own[0] + off[0], y * own[1] - low + off[1], 0.);
        Some(Shape {
            place: multiply(&multiply(&own, &world), &self.view.matrix),
            world,
            size,
            text,
            scale,
        })
    }

    /// The colour behind a text, with 0 at the end for none.
    fn background(&self, l: &Layer) -> [f32; 4] {
        if !l.is_text || !l.yes("opaquebackground", self.time, false) {
            return [0.; 4];
        }
        let light = self.light(l, "backgroundbrightness");
        let c = l.three("backgroundcolor", self.time, 0.).map(|c| c * light);
        [c[0], c[1], c[2], 1.]
    }

    /// The part of a layer that lies on the screen.
    fn visible(&self, s: &Shape) -> Part {
        let Some(back) = back(&s.place) else {
            return NOTHING;
        };
        let mut around = Around::nothing();
        for (x, y) in [(-1., -1.), (1., -1.), (-1., 1.), (1., 1.)] {
            let p = apply(&back, x, y);
            around.add(p[0] / s.size[0] + 0.5, 0.5 - p[1] / s.size[1], 0.);
        }
        meet(around.part(), ALL)
    }

    /// The pixels of the screen that a layer covers.
    fn covered(&self, s: &Shape) -> Pixels {
        let (w, h) = (self.view.size.0 as f32, self.view.size.1 as f32);
        let mut around = Around::nothing();
        for (u, v) in [(-0.5, -0.5), (0.5, -0.5), (-0.5, 0.5), (0.5, 0.5)] {
            let p = apply(&s.place, u * s.size[0], v * s.size[1]);
            around.add((p[0] + 1.) / 2. * w, (1. - p[1]) / 2. * h, 0.);
        }
        around.on_screen(self.view.size.0, self.view.size.1)
    }

    /// The picture of a layer before its effects.
    fn first(
        &self,
        l: &Layer,
        sh: &Shape,
        blend: Blend,
        on_screen: Option<Pixels>,
    ) -> Option<Draw> {
        let m = l.material.as_ref()?;
        // It cuts out the picture itself, because it also has to know where the layer ends.
        let cuts = &*m.shader[1] == "naptop_picture";
        let mut uv = ALL;
        let mut extra: &[(&'static str, i64)] = &[];
        if let Some(t) = &sh.text {
            let [w, h] = t.1.picture;
            let room = [sh.size[0] / w - 1., sh.size[1] / h - 1.].map(|r| r / 2.);
            uv = [-room[0], -room[1], 1. + room[0], 1. + room[1]];
            if on_screen.is_none() {
                extra = &[("BEHIND", 1)];
            }
        } else if let Some(name) = m.pictures.first().and_then(Option::as_ref)
            && matches!(name, Name::File(_) | Name::Picked(..))
            && let Some(p) = self.picture(name)
        {
            let [w, h] = p.stored;
            uv = [0., 0., p.size[0] / w, p.size[1] / h];
            if let Some(f) = self.frame_of(&p) {
                uv = [f.x / w, f.y / h, (f.x + f.w) / w, (f.y + f.h) / h];
                // The frame is cut out here, not by the shader.
                extra = &[("SPRITESHEET", 0)];
            } else if cuts || matches!(name, Name::Picked(key, _) if **key == *BACK) {
                let [from, to] = [p.size, sh.size].map(|s| (s[0] as u32, s[1] as u32));
                let cut = cover_crop(from, to);
                uv = [
                    cut[0] * uv[2],
                    cut[1] * uv[3],
                    cut[2] * uv[2],
                    cut[3] * uv[3],
                ];
            }
        }
        let cut = uv;
        if cuts {
            // Without its file there is nothing to see.
            self.picture(m.pictures.first()?.as_ref()?)?;
            uv = ALL;
        }
        let (vertices, order) = match &l.puppet {
            Some((p, order)) => {
                let mut order = order.borrow_mut();
                if order.is_none() {
                    *order = self.gpu.order(&p.order).ok();
                }
                let time = (self.time % LONGEST) as f32;
                (p.pose(&l.poses, time), Some(order.clone()?))
            }
            None if l.full => (quad(2., 2., uv), None),
            None => (quad(sh.size[0], sh.size[1], uv), None),
        };
        let onto = match on_screen {
            Some(_) => sh.place,
            None if l.full => IDENTITY,
            // The shader looks up where on the screen each point is.
            None if l.behind => multiply(&sh.world, &self.view.matrix),
            None => scaled(2. / sh.size[0], 2. / sh.size[1], 0.),
        };
        let background = self.background(l);
        let find = |i: usize, name: Option<&Name>| match (&sh.text, i) {
            (Some((view, room)), 0) => Found::Is(Sight {
                view: view.clone(),
                size: [0, 1, 0, 1].map(|i| room.picture[i]),
                clamp: true,
                sharp: false,
                format: -1,
            }),
            (Some(_), 1) if on_screen.is_none() => {
                // With several samples per pixel it is a copy, and that of all the screen is slow.
                let part = (self.smooth > 1).then(|| self.covered(sh));
                self.behind(part).map_or(Found::Nothing, Found::Is)
            }
            _ => self.find(name),
        };
        self.draw(Wish {
            extra,
            blend,
            vertices,
            order,
            tone: self.tone(l),
            onto,
            place: if l.full { IDENTITY } else { sh.place },
            world: sh.world,
            screen: if l.full { IDENTITY } else { sh.square() },
            more: &|key| match key {
                "naptop_Background" => Some(background.to_vec()),
                "naptop_Cut" => Some(cut.to_vec()),
                "naptop_Size" => Some(sh.size.to_vec()),
                "naptop_Levels" => {
                    let steps = m.numbers.get("steps").map_or(64., |s| s.number(0., 64.));
                    Some(spread(&self.levels, steps as usize))
                }
                _ => None,
            },
            on_screen,
            ..Wish::new(m, &find)
        })
    }

    /// The last effect of a layer, when it moves the corners. It is drawn on the screen itself, where
    /// there is room for that.
    fn mover<'a>(&self, l: &'a Layer) -> Option<&'a Material> {
        let last = l.effects.iter().rfind(|e| e.on(self.time))?;
        match &last.passes[..] {
            [
                Pass::Draw {
                    material, to: None, ..
                },
            ] if l.mode == 0 => (material.switches.get("MODE") == Some(&1)).then_some(material),
            _ => None,
        }
    }

    /// Where a simple effect works, when that is known.
    fn guard(&self, e: &Effect) -> Option<Part> {
        let (name, directions) = e.guard()?;
        let p = self.picture(name)?;
        Some(meet(if directions { p.flow? } else { p.mask? }, ALL))
    }

    /// The picture behind the name of a helper of an effect.
    fn helper(
        &self,
        l: &Layer,
        n: usize,
        name: &Rc<str>,
        w: u32,
        h: u32,
    ) -> Option<(Rc<Target>, bool)> {
        let find = |name: &Rc<str>| l.effects[n].buffers.iter().find(|b| b.name == *name);
        let mut b: &Buffer = find(name)?;
        let what = if b.lasting {
            let places = self.studio.places.borrow();
            let place = places.get(&(l.id, n, name.clone())).unwrap_or(name);
            b = find(place)?;
            Use::Lasting(l.id, n, place.clone())
        } else {
            Use::Helper(name.clone())
        };
        let by = match b.size {
            Size::Exact(w, h) => return Some((self.target(what, w, h, b.format)?, b.repeat)),
            Size::Part(by) => by,
            Size::Fit(most) => w.max(h) as f32 / most,
        };
        let part = |x: u32| ((x as f32 / by) as u32).max(1);
        Some((self.target(what, part(w), part(h), b.format)?, b.repeat))
    }

    /// Two lasting pictures change places.
    fn swap(&self, l: &Layer, n: usize, a: &Rc<str>, b: &Rc<str>) {
        let mut places = self.studio.places.borrow_mut();
        let mut place = |x: &Rc<str>| places.remove(&(l.id, n, x.clone())).unwrap_or(x.clone());
        let (at_a, at_b) = (place(a), place(b));
        places.insert((l.id, n, a.clone()), at_b);
        places.insert((l.id, n, b.clone()), at_a);
    }

    /// Makes the picture of a layer with its effects. `own`: for other layers, so all of it.
    fn compose(&self, l: &Layer, sh: &Shape, own: bool) -> Option<Rc<Target>> {
        let from = self.steps();
        let side = |x: f32, screen: u32| {
            let x = (x.ceil() as u32).clamp(1, MOST);
            step(x).min(screen.max(x))
        };
        let w = side(sh.size[0] * sh.scale[0].min(1.), self.view.size.0);
        let h = side(sh.size[1] * sh.scale[1].min(1.), self.view.size.1);
        let get = |what: Use| self.target(what, w, h, None);
        let pair = [false, true].map(|b| {
            get(if own {
                Use::Own(l.id, b)
            } else {
                Use::Shared(b)
            })
        });
        let [Some(a), Some(b)] = pair else {
            return None;
        };
        let other = |t: &Rc<Target>| {
            if Rc::ptr_eq(t, &a) {
                b.clone()
            } else {
                a.clone()
            }
        };

        let mut on: Vec<usize> = (0..l.effects.len())
            .filter(|&i| l.effects[i].on(self.time))
            .collect();
        let moves = !own && self.mover(l).is_some();
        if moves {
            on.pop();
        }
        let units = on.len() + 1;
        let (same, base) = {
            let memory = self.studio.memory.borrow();
            memory
                .get(&(l.id, own))
                .map_or((0, 0), |m| (m.same.min(units), m.base))
        };
        let kept = match same {
            0 => None,
            _ => Some(get(Use::Kept(l.id, own))?),
        };
        // The part that each step has to make, found from the last one backwards.
        let all = if own || moves { ALL } else { self.visible(sh) };
        let mut need = vec![all; units];
        for u in (1..units).rev() {
            need[u - 1] = grow(need[u], l.effects[on[u - 1]].reach);
        }

        let puppet = l.puppet.is_some();
        let blend = if puppet { Blend::Alpha } else { Blend::Off };
        let first = self.first(l, sh, blend, None)?;
        let mut cur = match &kept {
            Some(k) if same == 1 => k.clone(),
            _ => a.clone(),
        };
        let cut = pixels(need[0], w, h);
        if puppet || l.behind {
            self.plan().clear(&cur, [0.; 4]);
            self.plan().paint(first, &cur, cut);
        } else {
            self.plan().draw(first, &cur, cut);
        }
        // Names say what a step gives, not how: a step that is done in part has the name that it
        // would have as a whole.
        let mut names = vec![self.seen(&cur.view)];
        let mut marks = vec![self.steps()];
        let mut held = names[0];
        let mut new_base = base;

        let square = scaled(sh.size[0] / 2., sh.size[1] / 2., 1.);
        let screen = sh.square();
        let pass = |n: usize, m: &Material, bind: &[(usize, Name)], input: &Target, known: u64| {
            let helper = |name: &Rc<str>| {
                let (t, repeat) = self.helper(l, n, name, w, h)?;
                let (tw, th) = (t.w as f32 / w as f32, t.h as f32 / h as f32);
                Some(Sight {
                    clamp: !repeat,
                    ..Sight::of(&t, sh.size[0] * tw, sh.size[1] * th)
                })
            };
            let input_sight = || Found::Is(Sight::of(input, sh.size[0], sh.size[1]));
            let find = |i: usize, name: Option<&Name>| {
                let bound = bind.iter().find(|b| b.0 == i).map(|b| &b.1);
                match bound.or(name) {
                    None if i == 0 => input_sight(),
                    Some(Name::Input) => input_sight(),
                    Some(Name::Layer(id)) if *id == l.id => input_sight(),
                    Some(Name::Buffer(name)) => helper(name).map_or(Found::Screen, Found::Is),
                    name => self.find(name),
                }
            };
            self.draw(Wish {
                tone: self.tone(l),
                place: screen,
                world: multiply(&square, &sh.world),
                screen,
                effect_on: Some(sh),
                known: Some((&input.view, known)),
                ..Wish::new(m, &find)
            })
        };

        for u in 1..units {
            let n = on[u - 1];
            let e = &l.effects[n];
            let known = names[u - 1];
            let hold = kept.as_ref().filter(|_| same == u + 1);
            let guard = self.guard(e);
            let part = guard.map_or(need[u], |g| meet(g, need[u]));
            if is_empty(part) {
                if let Some(k) = hold {
                    self.plan().copy(&cur, k, pixels(need[u], w, h), true);
                    cur = k.clone();
                    held = self.seen(&cur.view);
                }
                names.push(known);
                marks.push(self.steps());
                continue;
            }
            let from_kept = kept.as_ref().is_some_and(|k| Rc::ptr_eq(k, &cur));
            let source = grow(part, e.reach);
            let less = area(source) + area(part) < 0.9 * area(need[u]);
            if let ([Pass::Draw { material, bind, .. }], true, None, true) =
                (&e.passes[..], guard.is_some(), hold, from_kept || less)
            {
                let read = if from_kept {
                    // The kept picture has to stay as it is, so a copy goes on. After the first time
                    // only what the effects painted over has to be copied again.
                    let mine = get(Use::Mine(l.id, own))?;
                    let guards = on[u - 1..]
                        .iter()
                        .filter_map(|&i| self.guard(&l.effects[i]));
                    let painted = pixels(guards.fold(NOTHING, join), w, h);
                    let whole = pixels(need[u], w, h);
                    let id = hash((self.seen(&cur.view), whole, painted));
                    let again = new_base == id;
                    self.plan()
                        .copy(&cur, &mine, if again { painted } else { whole }, true);
                    new_base = id;
                    std::mem::replace(&mut cur, mine)
                } else {
                    let copy = other(&cur);
                    self.plan().copy(&cur, &copy, pixels(source, w, h), false);
                    copy
                };
                if let Some(d) = pass(n, material, bind, &read, known) {
                    names.push(fresh(d.name, pixels(need[u], w, h), &cur));
                    self.plan().paint(d, &cur, pixels(part, w, h));
                } else {
                    names.push(known);
                }
                marks.push(self.steps());
                continue;
            }

            // Passes in the middle also have to make what the last one looks at.
            let inner = grow(need[u], e.reach);
            let ends = |p: &Pass| matches!(p, Pass::Draw { to: None, .. });
            let end = e.passes.iter().rposition(ends);
            let mut known = known;
            for (j, p) in e.passes.iter().enumerate() {
                match p {
                    Pass::Nothing => {}
                    Pass::Swap(a, b) => self.swap(l, n, a, b),
                    Pass::Copy(from, to) => {
                        let bind = [(0, Name::read(from).unwrap_or(Name::Input))];
                        let Some((t, _)) = self.helper(l, n, to, w, h) else {
                            continue;
                        };
                        if let Some(d) = pass(n, &self.copying, &bind, &cur, known) {
                            self.plan().draw(d, &t, pixels(inner, t.w, t.h));
                        }
                    }
                    Pass::Draw { material, to, bind } => {
                        let Some(d) = pass(n, material, bind, &cur, known) else {
                            continue;
                        };
                        if let Some(to) = to {
                            if let Some((t, _)) = self.helper(l, n, to, w, h) {
                                self.plan().draw(d, &t, pixels(inner, t.w, t.h));
                            }
                            continue;
                        }
                        let last = Some(j) == end;
                        cur = match hold {
                            Some(k) if last => k.clone(),
                            _ => other(&cur),
                        };
                        let cut = if last { need[u] } else { inner };
                        self.plan().draw(d, &cur, pixels(cut, w, h));
                        known = self.seen(&cur.view);
                        if last && hold.is_some() {
                            held = known;
                        }
                    }
                }
            }
            names.push(known);
            marks.push(self.steps());
        }

        let mut memory = self.studio.memory.borrow_mut();
        let m = memory.entry((l.id, own)).or_default();
        let still = names
            .iter()
            .zip(&m.names)
            .take_while(|(a, b)| a == b)
            .count();
        m.same = if m.names.len() == units { still } else { 0 };
        m.names = names;
        m.base = new_base;
        // Work whose result is there already. Copies of the screen stay, others may look at them.
        let mut plan = self.plan();
        let there = plan.before(&cur.view, from) == plan.seen(&cur.view);
        let holds = kept.is_some_and(|k| plan.before(&k.view, from) == held);
        let done = match (there, holds) {
            (true, _) => plan.len(),
            (_, true) => marks[same - 1],
            _ => from,
        };
        if done > from {
            let (w, h) = self.view.size;
            let pool = self.studio.pool.borrow();
            let behind = pool.get(&(Use::Behind, w, h, self.format.0));
            plan.forget(from..done, behind.map(|t| &*t.0));
        }
        Some(cur)
    }

    /// Makes the picture of a layer for others, once in a frame.
    pub fn finish(&self, id: i64) {
        // Also stops two layers that need each other.
        if self.studio.finished.borrow().contains_key(&id) {
            return;
        }
        self.studio.finished.borrow_mut().insert(id, None);
        let Some(l) = self.layer(id) else { return };
        l.uses.iter().for_each(|&id| self.finish(id));
        let sight = self.shape(l).and_then(|sh| {
            let t = self.compose(l, &sh, true)?;
            Some(Sight::of(&t, sh.size[0], sh.size[1]))
        });
        self.studio.finished.borrow_mut().insert(id, sight);
    }

    /// Puts a layer on the screen.
    pub fn show(&self, l: &Layer) -> Option<()> {
        l.uses.iter().for_each(|&id| self.finish(id));
        if let Some(p) = &l.particles {
            self.show_particles(l, p);
            return None;
        }
        let m = l.material.as_ref()?;
        let changed = l.effects.iter().any(|e| e.on(self.time));
        if l.behind && !changed {
            return None;
        }
        let unseen = !changed && l.number("alpha", self.time, 1.) <= 0.002;
        // A text is made once all the same, so that scripts know how large it is.
        if unseen && (!l.is_text || l.written.borrow().is_some()) {
            return None;
        }
        let sh = self.shape(l)?;
        if unseen || is_empty(self.visible(&sh)) {
            return None;
        }
        let part = self.covered(&sh);
        let blend = match m.blend {
            Blend::Add | Blend::Under => m.blend,
            _ => Blend::Alpha,
        };
        let screen = self.screen()?;
        if !changed && l.mode == 0 && !l.behind && !l.full {
            let d = self.first(l, &sh, blend, Some(part))?;
            self.plan().paint(d, &screen, None);
            return None;
        }
        let made = self.compose(l, &sh, false)?;
        let mode = [("BLENDMODE", l.mode)];
        let (material, extra) = match (self.mover(l), l.mode) {
            (Some(m), _) => (m, &[][..]),
            (None, 0) => (&self.copying, &[][..]),
            _ => (&self.mixing, &mode[..]),
        };
        let find = |i: usize, name: Option<&Name>| match i {
            0 => Found::Is(Sight::of(&made, sh.size[0], sh.size[1])),
            1 if l.mode != 0 => Found::Screen,
            _ => self.find(name),
        };
        let d = self.draw(Wish {
            extra,
            blend,
            vertices: quad(sh.size[0], sh.size[1], ALL),
            onto: sh.place,
            place: sh.place,
            world: sh.world,
            screen: sh.square(),
            on_screen: Some(part),
            ..Wish::new(material, &find)
        })?;
        self.plan().paint(d, &screen, None);
        None
    }

    fn show_particles(&self, l: &Layer, p: &Particles) {
        let Some(screen) = self.screen() else { return };
        let [x, y] = self.lean(self.top(l));
        let scene = moved(x, y, 0.);
        p.system.each(&self.world(l), &mut |s, frame| {
            let Some(m) = p.materials.get(s.kind.number).and_then(Option::as_ref) else {
                return;
            };
            let world = if s.kind.world { &scene } else { frame };
            if let Some(d) = self.swarm(l, m, s, world) {
                self.plan().paint(d, &screen, None);
            }
        });
    }

    /// All particles of one system in one draw.
    fn swarm(&self, l: &Layer, m: &Material, s: &System, world: &Matrix) -> Option<Draw> {
        // Without depth the eye is so far away that all ways to it are the same.
        let (view, far) = if s.kind.deep {
            self.view.deep(self.about("perspectiveoverridefov", 95.))
        } else {
            (self.view.matrix, 1e6)
        };
        let onto = multiply(world, &view);
        // Wallpaper Engine's shaders for particles have no use for the colours of the layer.
        let own = &*m.shader[1] == "naptop_flake";
        let larger = m.numbers.get("size").filter(|_| own);
        let larger = larger.map_or(1., |x| x.number(self.time, 1.));
        let picture = m.pictures.first().and_then(Option::as_ref);
        let picture = picture.and_then(|n| self.picture(n));
        let frames = picture.as_ref().map_or(0, |p| p.frames.len());
        let sheet = i64::from(frames > 1);
        let frame = picture.as_ref().and_then(|p| {
            let f = p.frames.first()?;
            let (w, h) = (f.w / p.stored[0], f.h / p.stored[1]);
            Some([w, h, frames as f32, f.h / f.w.max(1.)])
        });
        let tall = match (&frame, &picture) {
            (Some(f), _) => f[3],
            (None, Some(p)) => p.size[1] / p.size[0].max(1.),
            _ => 1.,
        };
        let mut extra = vec![("FOG", 0)];
        let mut numbers = [0.; 4];
        let vertices = match s.kind.look {
            Look::Rope { .. } | Look::Trail { .. } => s.ribbons(),
            Look::Streak {
                length,
                most,
                least,
            } => {
                extra.extend([
                    ("TRAILRENDERER", 1),
                    ("THICKFORMAT", 1),
                    ("SPRITESHEET", sheet),
                ]);
                numbers = [length, most, least, 0.];
                let long = |p: &Particle| {
                    let speed = p.speed.iter().map(|x| x * x).sum::<f32>().sqrt();
                    let long = (speed * length).min(most).max(least);
                    if own {
                        p.size + long
                    } else {
                        p.size * long * tall
                    }
                };
                self.sprites(s, &onto, world, frames, larger, &long)
            }
            Look::Sprite => {
                extra.extend([("THICKFORMAT", sheet), ("SPRITESHEET", sheet)]);
                self.sprites(s, &onto, world, frames, larger, &|p| p.size * tall)
            }
        };
        if vertices.is_empty() {
            return None;
        }
        self.draw(Wish {
            extra: &extra,
            blend: m.blend,
            vertices,
            onto,
            place: onto,
            world: *world,
            screen: onto,
            more: &|key| match key {
                "g_RenderVar0" => Some(numbers.to_vec()),
                "g_RenderVar1" => Some(frame.unwrap_or([1.; 4]).to_vec()),
                "g_EyePosition" => Some(vec![self.canvas[0] / 2., self.canvas[1] / 2., far]),
                "naptop_Pixel" => Some(vec![1. / (stretch(world)[1] * self.view.scale[1])]),
                _ => None,
            },
            tone: if own { self.tone(l) } else { PLAIN },
            on_screen: Some([0, 0, self.view.size.0 as i32, self.view.size.1 as i32]),
            ..Wish::new(m, &|_, name| self.find(name))
        })
    }

    /// Four points for each particle that can be seen. `long`: how long the side along its way is.
    fn sprites(
        &self,
        s: &System,
        onto: &Matrix,
        world: &Matrix,
        frames: usize,
        larger: f32,
        long: &dyn Fn(&Particle) -> f32,
    ) -> Vec<Vertex> {
        let (w, h) = (self.view.size.0 as f32, self.view.size.1 as f32);
        let grown = stretch(world);
        let grown = grown[0].max(grown[1]) * self.view.scale[0].max(self.view.scale[1]);
        let mut out = Vec::with_capacity(s.list.len() * 4);
        for p in &s.list {
            let at = land(onto, p.at);
            // What comes close to the eye fades, or a single one would cover the screen.
            let alpha = p.alpha * ((at[3] - 0.05) / 0.25).clamp(0., 1.);
            if alpha <= 0.002 || !s.shows(p) {
                continue;
            }
            let (x, y) = (at[0] / at[3], at[1] / at[3]);
            let (x, y) = ((x + 1.) / 2. * w, (1. - y) / 2. * h);
            let r = p.size.hypot(long(p)) / 2. * grown * larger / at[3];
            if x + r < 0. || y + r < 0. || x - r > w || y - r > h {
                continue;
            }
            let life = if s.kind.random_frame {
                let n = frames.max(1) as f32;
                (p.luck[0] * n).floor() / n + 1e-4
            } else {
                (p.age / p.life.max(1e-3) * s.kind.rounds).fract()
            };
            for (u, v) in [(0., 0.), (1., 0.), (0., 1.), (1., 1.)] {
                out.push(Vertex {
                    at: [p.at[0], p.at[1], p.at[2], 1.],
                    uv: [u, v, p.angle[2], p.size],
                    color: [p.color[0], p.color[1], p.color[2], alpha],
                    extra: [p.speed[0], p.speed[1], p.speed[2], life],
                    extra2: [p.angle[0], p.angle[1], 0., 0.],
                    ..Default::default()
                });
            }
        }
        out
    }
}
