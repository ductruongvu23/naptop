//! A wallpaper while a person puts it together: every change to its layers, and the way back.

use crate::scene::native::{CAUSES, CHANGES, Date, Design, KINDS, Layer, MOST_LAYERS, date, usual};
use crate::source::{Control, FileKind, Item};
use crate::text::Lang;
use serde_json::{Value, json};
use slint::Rgb8Pixel;
use std::time::{Duration, Instant};

const MOST_STEPS: usize = 50;
/// More of the same within this time is one step, as while a slider moves or a word is typed.
const SAME_STEP: Duration = Duration::from_secs(1);
/// How large the handle of a corner is, and how close to it the mouse has to be. In points.
pub(super) const REACH: f32 = 9.;
/// The mouse has to go this far before it moves a layer that was only meant to be chosen.
const SLACK: f32 = 4.;

/// Where a layer lies, in per cent of the picture: its middle, its width and height, and how far it is
/// turned, in degrees.
pub(super) type Place = [f32; 5];
type Point = [f32; 2];

/// The colours that a layer gets when it is asked for a second one.
const SECOND_COLOR: &str = "#3A4A78";
/// A switch that is no value of its own: whether there is a second colour.
const TWO_COLORS: &str = "gradient";
/// The dates to choose from.
const DATES: [&str; 6] = [
    "dddd, d MMMM",
    "dddd, d MMMM yyyy",
    "d MMMM yyyy",
    "ddd, dd/MM",
    "dd/MM/yyyy",
    "dddd",
];
/// How much a reaction changes, in per cent.
const AMOUNTS: [f64; 12] = [
    -100., -50., -25., -10., -5., 5., 10., 25., 50., 100., 200., 400.,
];

/// Back and forth takes the chosen layer along.
type Step = (Design, usize);

pub(super) struct Editor {
    pub design: Design,
    /// The chosen layer. They lie from the back to the front.
    pub at: usize,
    past: Vec<Step>,
    future: Vec<Step>,
    /// What the last step changed, and when.
    last: Option<(String, Instant)>,
    drag: Option<Drag>,
}

struct Drag {
    corner: bool,
    /// Where the mouse went down, and what the layer was like then.
    from: Point,
    place: Place,
    layer: Layer,
    moved: bool,
}

/// What the mouse would do at a place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pointer {
    Nothing,
    Move,
    /// Makes the layer larger, from the top left to the bottom right corner.
    Falling,
    /// From the bottom left to the top right corner.
    Rising,
}

/// A point of the picture, seen from the middle of a layer and along its sides. All in pixels.
fn seen_from(place: &Place, size: Point, p: Point) -> Point {
    let [dx, dy] = [0, 1].map(|i| p[i] - place[i] / 100. * size[i]);
    let (sin, cos) = place[4].to_radians().sin_cos();
    [dx * cos + dy * sin, dy * cos - dx * sin]
}

fn half(place: &Place, size: Point) -> Point {
    [0, 1].map(|i| place[2 + i] / 200. * size[i])
}

/// The corners of a layer in pixels, clockwise from its top left one.
pub(super) fn corners(place: &Place, size: Point) -> [Point; 4] {
    let [w, h] = half(place, size);
    let (sin, cos) = place[4].to_radians().sin_cos();
    [[-w, -h], [w, -h], [w, h], [-w, h]].map(|[x, y]| {
        [
            place[0] / 100. * size[0] + x * cos - y * sin,
            place[1] / 100. * size[1] + x * sin + y * cos,
        ]
    })
}

/// Whether a layer of this kind covers the whole screen by itself and has no size to pull at.
pub(super) fn is_everywhere(kind: &str) -> bool {
    kind == "particles"
}

fn tenths(x: f32) -> Value {
    let x = f64::from((x * 10.).round()) / 10.;
    if x.fract() == 0. {
        json!(x as i64)
    } else {
        json!(x)
    }
}

impl Editor {
    pub fn new(design: Design) -> Editor {
        // What still needs a file is the next thing to do.
        let needs_file = |l: &Layer| l.values().get("file").is_some_and(|f| f == "");
        let hole = design.layers.iter().position(needs_file);
        Editor {
            at: hole.unwrap_or(design.layers.len().saturating_sub(1)),
            design,
            past: Vec::new(),
            future: Vec::new(),
            last: None,
            drag: None,
        }
    }

    pub fn chosen(&self) -> Option<&Layer> {
        self.design.layers.get(self.at)
    }

    /// Makes a change that can be taken back. `what` tells which changes belong together.
    fn step(&mut self, what: &str, now: Instant, change: impl FnOnce(&mut Editor)) {
        let before = (self.design.clone(), self.at);
        change(self);
        if self.design == before.0 {
            return;
        }
        let what = format!("{what} {}", self.at);
        let same = |(w, at): &(String, Instant)| *w == what && now.duration_since(*at) < SAME_STEP;
        if !self.last.as_ref().is_some_and(same) {
            self.past.push(before);
            if self.past.len() > MOST_STEPS {
                self.past.remove(0);
            }
        }
        self.future.clear();
        self.last = Some((what, now));
    }

    /// Like `step`, for a change that never belongs to the one before.
    fn once(&mut self, change: impl FnOnce(&mut Editor)) {
        self.last = None;
        self.step("", Instant::now(), change);
        self.last = None;
    }

    pub fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    pub fn undo(&mut self) {
        if let Some(step) = self.past.pop() {
            let now = self.put(step);
            self.future.push(now);
        }
    }

    pub fn redo(&mut self) {
        if let Some(step) = self.future.pop() {
            let now = self.put(step);
            self.past.push(now);
        }
    }

    fn put(&mut self, (design, at): Step) -> Step {
        (self.last, self.drag) = (None, None);
        let old = std::mem::replace(&mut self.design, design);
        (old, std::mem::replace(&mut self.at, at))
    }

    /// Somebody else wrote the file.
    pub fn replace(&mut self, design: Design) {
        self.drag = None;
        self.once(|e| {
            e.design = design;
            e.at = e.at.min(e.design.layers.len().saturating_sub(1));
        });
    }

    pub fn rename(&mut self, title: &str, now: Instant) {
        self.step("title", now, |e| e.design.title = title.into());
    }

    pub fn is_full(&self) -> bool {
        self.design.layers.len() >= MOST_LAYERS
    }

    /// Adds a layer and chooses it. False when there are too many already.
    pub fn add(&mut self, name: &str, json: Value) -> bool {
        if self.is_full() {
            return false;
        }
        let taken = |n: &str| self.design.layers.iter().any(|l| l.name == n);
        let mut free = name.to_string();
        let mut n = 2;
        while taken(&free) {
            free = format!("{name} {n}");
            n += 1;
        }
        let layer = Layer::new(&free, json);
        // What fills the screen would hide everything else.
        let fills = |l: &Layer| matches!(l.kind(), "video" | "picture" | "color");
        let at = match fills(&layer) {
            true => self.design.layers.iter().take_while(|l| fills(l)).count(),
            false => self.design.layers.len(),
        };
        self.once(|e| {
            e.design.layers.insert(at, layer);
            e.at = at;
        });
        true
    }

    pub fn remove(&mut self) {
        self.once(|e| {
            if e.at < e.design.layers.len() {
                e.design.layers.remove(e.at);
                e.at = e.at.min(e.design.layers.len().saturating_sub(1));
            }
        });
    }

    /// Moves the chosen layer one place to the front or to the back.
    pub fn shift(&mut self, to_front: bool) {
        self.once(|e| {
            let to = match to_front {
                true => e.at + 1,
                false => e.at.wrapping_sub(1),
            };
            if to < e.design.layers.len() {
                e.design.layers.swap(e.at, to);
                e.at = to;
            }
        });
    }

    pub fn show(&mut self, at: usize, on: bool) {
        self.once(|e| {
            if let Some(l) = e.design.layers.get_mut(at) {
                l.json.insert("visible".into(), json!(on));
            }
        });
    }

    /// The value of the chosen layer that a control shows.
    pub fn value(&self, key: &str) -> Value {
        let Some(l) = self.chosen() else {
            return Value::Null;
        };
        match key {
            TWO_COLORS => json!(!l.text("color2").is_empty()),
            _ => l.values().remove(key).unwrap_or_default(),
        }
    }

    pub fn set(&mut self, key: &str, value: Value, now: Instant) {
        let (key, value) = match (key, value) {
            (TWO_COLORS, on) if on == true => ("color2", json!(SECOND_COLOR)),
            (TWO_COLORS, _) => ("color2", json!("")),
            both => both,
        };
        self.step(key, now, |e| {
            if let Some(l) = e.design.layers.get_mut(e.at) {
                l.json.insert(key.into(), value);
            }
        });
    }

    /// Moves the chosen layer by this many per cent of the screen.
    pub fn nudge(&mut self, by: Point, now: Instant) {
        self.step("place", now, |e| {
            let to = [("x", by[0]), ("y", by[1])].map(|(key, by)| (key, e.number(key) + by));
            e.put_place(to);
        });
    }

    fn number(&self, key: &str) -> f32 {
        self.value(key).as_f64().unwrap_or(0.) as f32
    }

    /// Its middle stays on the screen, so that it can always be found again.
    fn put_place(&mut self, to: [(&str, f32); 2]) {
        if let Some(l) = self.design.layers.get_mut(self.at) {
            for (key, x) in to {
                l.json.insert(key.into(), tenths(x.clamp(0., 100.)));
            }
        }
    }

    fn place_of<'a>(&self, places: &'a [(String, Place)], at: usize) -> Option<&'a Place> {
        let l = self.design.layers.get(at)?;
        let on = l.values().get("visible") != Some(&json!(false));
        let place = places.iter().find(|(name, _)| *name == l.name);
        place.filter(|_| on).map(|(_, p)| p)
    }

    /// Where the frame around the chosen layer is.
    pub fn frame<'a>(&self, places: &'a [(String, Place)]) -> Option<&'a Place> {
        let everywhere = self.chosen().is_some_and(|l| is_everywhere(l.kind()));
        self.place_of(places, self.at).filter(|_| !everywhere)
    }

    /// The corner of the chosen layer that lies here, or else the layer. The smallest one counts, so
    /// that one that covers the screen does not catch what was meant for a clock.
    fn hit(&self, places: &[(String, Place)], size: Point, p: Point, reach: f32) -> Option<Hit> {
        if let Some(place) = self.frame(places) {
            let near =
                |c: &Point| (0..2).all(|i| (inside(c, size, reach)[i] - p[i]).abs() <= reach);
            if let Some(i) = corners(place, size).iter().position(near) {
                return Some(Hit::Corner(i));
            }
        }
        let covers = |at: usize| {
            let place = self.place_of(places, at)?;
            let (from, half) = (seen_from(place, size, p), half(place, size));
            let within = (0..2).all(|i| from[i].abs() <= half[i]);
            within.then_some((at, place[2] * place[3]))
        };
        // Of two that are as large the front one.
        let all = (0..self.design.layers.len()).rev().filter_map(covers);
        let first = all.min_by(|a, b| a.1.total_cmp(&b.1));
        first.map(|(at, _)| Hit::Layer(at))
    }

    pub fn pointer(&self, places: &[(String, Place)], size: Point, p: Point, r: f32) -> Pointer {
        match self.hit(places, size, p, r) {
            None => Pointer::Nothing,
            Some(Hit::Layer(_)) => Pointer::Move,
            Some(Hit::Corner(i)) => {
                let turned = self.frame(places).map_or(0., |place| place[4]);
                let quarters = (turned / 90.).round() as i64 + i as i64;
                match quarters.rem_euclid(2) {
                    0 => Pointer::Falling,
                    _ => Pointer::Rising,
                }
            }
        }
    }

    /// The mouse went down at `p`, a pixel of the picture. Chooses what is there.
    pub fn press(&mut self, places: &[(String, Place)], size: Point, p: Point, reach: f32) {
        let hit = self.hit(places, size, p, reach);
        if let Some(Hit::Layer(at)) = hit {
            self.at = at;
        }
        let place = self.place_of(places, self.at);
        let ready = hit.zip(place).zip(self.chosen());
        self.drag = ready.map(|((hit, place), layer)| Drag {
            corner: matches!(hit, Hit::Corner(_)),
            from: p,
            place: *place,
            layer: layer.clone(),
            moved: false,
        });
        self.last = None;
    }

    /// The mouse is at `p` with its button down. `scale` is how many pixels a point has.
    pub fn pull(&mut self, size: Point, p: Point, scale: f32, now: Instant) {
        let Some(mut drag) = self.drag.take() else {
            return;
        };
        let by = [0, 1].map(|i| p[i] - drag.from[i]);
        drag.moved |= by[0].hypot(by[1]) >= SLACK * scale;
        if drag.moved {
            let start = Editor::new(Design {
                layers: vec![drag.layer.clone()],
                ..Design::default()
            });
            self.step("pull", now, |e| match drag.corner {
                false => {
                    let to = |i: usize, key| (key, start.number(key) + by[i] / size[i] * 100.);
                    e.put_place([to(0, "x"), to(1, "y")]);
                }
                true => e.put_size(&start, &drag, size, p),
            });
        }
        self.drag = Some(drag);
    }

    pub fn release(&mut self) {
        (self.drag, self.last) = (None, None);
    }

    /// Whether the mouse holds a layer.
    pub fn is_held(&self) -> bool {
        self.drag.is_some()
    }

    /// Pulls a corner to `p`. The middle stays where it is.
    fn put_size(&mut self, start: &Editor, drag: &Drag, size: Point, p: Point) {
        let was = seen_from(&drag.place, size, drag.from).map(f32::abs);
        let now = seen_from(&drag.place, size, p).map(f32::abs);
        let Some(l) = self.design.layers.get_mut(self.at) else {
            return;
        };
        let mut grow = |key: &str, times: f32| {
            let most = limits(l.kind(), key)[1] as f32;
            let to = (start.number(key) * times).clamp(1., most);
            l.json.insert(key.into(), tenths(to));
        };
        if start.value("width").is_null() {
            grow("size", now[0].hypot(now[1]) / was[0].hypot(was[1]).max(1.));
        } else {
            grow("width", now[0] / was[0].max(1.));
            grow("size", now[1] / was[1].max(1.));
        }
    }

    fn react(&mut self, what: &str, now: Instant, change: impl FnOnce(&mut Vec<Value>)) {
        self.step(what, now, |e| {
            let Some(l) = e.design.layers.get_mut(e.at) else {
                return;
            };
            let old = l.json.shift_remove("react");
            let mut all = old.and_then(|r| r.as_array().cloned()).unwrap_or_default();
            change(&mut all);
            if !all.is_empty() {
                l.json.insert("react".into(), json!(all));
            }
        });
    }

    pub fn add_reaction(&mut self) {
        let one = json!({ "to": CAUSES[0], "change": CHANGES[0], "by": 10 });
        self.last = None;
        self.react("react", Instant::now(), |all| all.push(one));
        self.last = None;
    }

    pub fn remove_reaction(&mut self, i: usize) {
        self.last = None;
        self.react("react", Instant::now(), |all| {
            if i < all.len() {
                all.remove(i);
            }
        });
        self.last = None;
    }

    pub fn set_reaction(&mut self, i: usize, key: &str, value: Value, now: Instant) {
        self.react(&format!("react {i} {key}"), now, |all| {
            if let Some(one) = all.get_mut(i) {
                one[key] = value;
            }
        });
    }
}

#[derive(Clone, Copy)]
enum Hit {
    Corner(usize),
    Layer(usize),
}

/// Where the handle of a corner is drawn: always on the picture, with all of it.
fn inside(corner: &Point, size: Point, reach: f32) -> Point {
    let edge = |i: usize| (reach / 2.).min(size[i] / 2.);
    [0, 1].map(|i| corner[i].clamp(edge(i), size[i] - edge(i)))
}

/// Mixes a colour into a pixel. Nothing happens outside of the picture.
fn mix(pixels: &mut [Rgb8Pixel], size: (u32, u32), at: [i32; 2], color: [u8; 3], part: f32) {
    let [Ok(x), Ok(y)] = at.map(u32::try_from) else {
        return;
    };
    if x >= size.0 || y >= size.1 {
        return;
    }
    if let Some(px) = pixels.get_mut(y as usize * size.0 as usize + x as usize) {
        let part = part.clamp(0., 1.);
        let one = |old: u8, new: u8| (f32::from(old) * (1. - part) + f32::from(new) * part) as u8;
        px.r = one(px.r, color[0]);
        px.g = one(px.g, color[1]);
        px.b = one(px.b, color[2]);
    }
}

/// A line with smooth edges.
fn draw_line(
    pixels: &mut [Rgb8Pixel],
    size: (u32, u32),
    [mut a, mut b]: [Point; 2],
    wide: f32,
    (color, part): ([u8; 3], f32),
) {
    let by = [b[0] - a[0], b[1] - a[1]];
    let long = usize::from(by[1].abs() > by[0].abs()); // The side it goes along.
    let length = by[long].abs();
    if length < 0.01 || !(a[0] + a[1] + b[0] + b[1]).is_finite() {
        return;
    }
    if a[long] > b[long] {
        (a, b) = (b, a);
    }
    let end = [size.0, size.1][long] as f32;
    let half = wide / 2. * by[0].hypot(by[1]) / length;
    let slope = (b[1 - long] - a[1 - long]) / length;
    let from = (a[long] - wide / 2.).round().clamp(0., end) as i32;
    let to = (b[long] + wide / 2.).round().clamp(0., end) as i32;
    for i in from..to {
        let middle = a[1 - long] + (i as f32 + 0.5 - a[long]) * slope;
        for j in (middle - half - 0.5).floor() as i32..=(middle + half + 0.5).ceil() as i32 {
            let covered = half + 0.5 - (j as f32 + 0.5 - middle).abs();
            let at = if long == 0 { [i, j] } else { [j, i] };
            mix(pixels, size, at, color, covered.clamp(0., 1.) * part);
        }
    }
}

/// Draws a frame with four handles around a layer. `scale` is how many pixels a point has.
pub(super) fn draw_frame(
    pixels: &mut [Rgb8Pixel],
    size: (u32, u32),
    place: &Place,
    scale: f32,
    accent: [u8; 3],
) {
    const DARK: ([u8; 3], f32) = ([0; 3], 0.35);
    let area = [size.0 as f32, size.1 as f32];
    let all = corners(place, area);
    let thin = scale.round().max(1.);
    // Dark next to it, so that it can be seen on every picture.
    for (wide, paint) in [(thin * 3., DARK), (thin, (accent, 1.))] {
        for i in 0..4 {
            draw_line(pixels, size, [all[i], all[(i + 1) % 4]], wide, paint);
        }
    }
    for corner in all {
        let [x, y] = inside(&corner, area, REACH * scale).map(|v| v.round() as i32);
        for (wide, color) in [(REACH, accent), (REACH - 2., [255; 3])] {
            let half = (wide * scale / 2.).round() as i32;
            for i in -half..half {
                for j in -half..half {
                    mix(pixels, size, [x + i, y + j], color, 1.);
                }
            }
        }
    }
}

/// The amounts to choose from, and the place of the one that is there.
pub(super) fn amounts(by: f64) -> (Vec<f64>, usize) {
    let mut all = AMOUNTS.to_vec();
    let at = all.partition_point(|a| *a < by);
    if all.get(at) != Some(&by) {
        all.insert(at, by);
    }
    (all, at)
}

/// From where to where a slider goes, and in which steps.
fn limits(kind: &str, key: &str) -> [f64; 3] {
    match (kind, key) {
        (_, "x" | "y") => [0., 100., 0.5],
        (_, "rotation") => [-180., 180., 1.],
        (_, "angle") => [0., 360., 5.],
        ("bars", "count") => [4., 128., 1.],
        ("ring", "count") => [12., 240., 1.],
        ("ring", "height") => [1., 95., 1.],
        ("particles", "size") => [10., 400., 5.],
        ("video" | "picture" | "color" | "shader", "width" | "size") => [1., 200., 1.],
        ("bars", "width" | "size") | ("dial" | "ring", "size") => [1., 150., 1.],
        (_, "size") => [1., 100., 0.5],
        _ => [0., 100., 1.],
    }
}

/// The kinds in the words of the page, each with its symbol.
pub(super) fn kinds(lang: Lang) -> [(char, &'static str); KINDS.len()] {
    KINDS.map(|kind| {
        let (icon, vi, en) = match kind {
            "video" => ('\u{E714}', "Video", "Video"),
            "picture" => ('\u{EB9F}', "Ảnh", "Picture"),
            "color" => ('\u{E790}', "Màu", "Colour"),
            "clock" => ('\u{E823}', "Đồng hồ", "Clock"),
            "dial" => ('\u{E916}', "Đồng hồ kim", "Clock with hands"),
            "date" => ('\u{E787}', "Ngày", "Date"),
            "text" => ('\u{E8D2}', "Chữ", "Text"),
            "song" => ('\u{EC4F}', "Tên bài hát", "Song title"),
            "bars" => ('\u{E8D6}', "Thanh nhạc", "Sound bars"),
            "ring" => ('\u{E93E}', "Vòng nhạc", "Sound ring"),
            "particles" => ('\u{EA38}', "Tuyết, mưa, sao", "Snow, rain, stars"),
            _ => ('\u{E943}', "Mã hình", "Shader"),
        };
        (icon, if lang == Lang::Vi { vi } else { en })
    })
}

/// What can be changed about a layer, in the order of the page.
pub(super) fn items(layer: &Layer, today: &Date, fonts: &[String], lang: Lang) -> Vec<Item> {
    let say = |vi: &'static str, en: &'static str| match lang {
        Lang::Vi => vi,
        Lang::En => en,
    };
    let kind = layer.kind();
    let known = usual(kind).unwrap_or_default();
    let words = |all: &[(&str, &'static str, &'static str)]| {
        let one = |&(value, vi, en): &(&str, _, _)| (say(vi, en).to_string(), json!(value));
        Control::List(all.iter().map(one).collect())
    };
    // One that somebody wrote into the file is there as well.
    let with_own = |mut all: Vec<(String, Value)>, key: &str| {
        let own = layer.values().remove(key).unwrap_or_default();
        if !all.iter().any(|(_, v)| *v == own) {
            all.insert(0, (own.as_str().unwrap_or("").into(), own));
        }
        Control::List(all)
    };
    let wide = known.contains_key("width");
    let order = [
        "file", "text", "font", "format", "marks", "seconds", "kind", "count", "width", "size",
        "height", "amount", "speed", "color", TWO_COLORS, "color2", "angle", "opacity", "x", "y",
        "rotation",
    ];
    let mut all = Vec::new();
    for key in order {
        if !known.contains_key(if key == TWO_COLORS { "color2" } else { key }) {
            continue;
        }
        let slider = || {
            let [min, max, step] = limits(kind, key);
            Control::Slider { min, max, step }
        };
        let (label, control) = match (kind, key) {
            ("video", "file") => (say("Video", "Video"), Control::File(FileKind::Video)),
            ("picture", "file") => (say("Ảnh", "Picture"), Control::File(FileKind::Picture)),
            (_, "file") => (say("File mã", "Code file"), Control::File(FileKind::Any)),
            (_, "text") => (say("Nội dung", "Text"), Control::Text),
            (_, "font") => {
                let one = |f: &String| (f.clone(), json!(f));
                let fonts = with_own(fonts.iter().map(one).collect(), key);
                (say("Phông", "Font"), fonts)
            }
            ("clock", "format") => (
                say("Kiểu giờ", "Clock"),
                words(&[("24", "24 giờ", "24 hours"), ("12", "12 giờ", "12 hours")]),
            ),
            ("date", "format") => {
                let one = |p: &&str| (date(p, today, lang), json!(p));
                let dates = with_own(DATES.iter().map(one).collect(), key);
                (say("Kiểu ngày", "Date"), dates)
            }
            (_, "marks") => (
                say("Vạch", "Marks"),
                words(&[
                    ("none", "Không có", "None"),
                    ("quarters", "4 vạch", "4 marks"),
                    ("hours", "12 vạch", "12 marks"),
                    ("minutes", "60 vạch", "60 marks"),
                ]),
            ),
            ("dial", "seconds") => (say("Kim giây", "Second hand"), Control::Switch),
            (_, "seconds") => (say("Hiện giây", "Show seconds"), Control::Switch),
            (_, "kind") => (
                say("Loại hạt", "Kind"),
                words(&[
                    ("snow", "Tuyết", "Snow"),
                    ("rain", "Mưa", "Rain"),
                    ("stars", "Sao", "Stars"),
                    ("fireflies", "Đom đóm", "Fireflies"),
                ]),
            ),
            (_, "count") => (say("Số thanh", "Bars"), slider()),
            ("particles", "size") => (say("Cỡ hạt", "Size"), slider()),
            (_, "size") if wide => (say("Chiều cao", "Height"), slider()),
            (_, "size") => (say("Cỡ", "Size"), slider()),
            (_, "width") => (say("Chiều rộng", "Width"), slider()),
            (_, "height") => (say("Độ cao thanh", "Bar height"), slider()),
            (_, "amount") => (say("Lượng", "Amount"), slider()),
            (_, "speed") => (say("Tốc độ", "Speed"), slider()),
            (_, "color") => (say("Màu", "Colour"), Control::Color),
            (_, TWO_COLORS) => (say("Chuyển hai màu", "Two colours"), Control::Switch),
            (_, "color2") => (say("Màu thứ hai", "Second colour"), Control::Color),
            (_, "angle") => (say("Hướng", "Direction"), slider()),
            (_, "opacity") => (say("Độ đậm", "Opacity"), slider()),
            (_, "x") => (say("Vị trí ngang", "Horizontal"), slider()),
            (_, "y") => (say("Vị trí dọc", "Vertical"), slider()),
            _ => (say("Góc xoay", "Rotation"), slider()),
        };
        let condition = match key {
            "color2" | "angle" => format!("{TWO_COLORS}.value == true"),
            _ => String::new(),
        };
        all.push(Item {
            key: key.into(),
            label: label.into(),
            control,
            condition,
            default: known.get(key).cloned().unwrap_or_default(),
        });
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::native::{Template, template};
    use crate::source::shown;

    const SIZE: Point = [1000., 500.];

    fn clock() -> Editor {
        Editor::new(template(Template::ClockOnVideo, Lang::Vi))
    }

    /// The boxes that drawing tells, one for each layer.
    fn places(e: &Editor) -> Vec<(String, Place)> {
        let one = |l: &Layer| {
            let v = l.values();
            let n = |key: &str| v.get(key).and_then(Value::as_f64).map(|x| x as f32);
            let size = n("size").unwrap_or(100.);
            let place = [n("x"), n("y"), n("width"), None, n("rotation")];
            let [x, y, w, _, turn] = place.map(|x| x.unwrap_or(0.));
            let w = if w > 0. { w } else { size };
            (l.name.clone(), [x, y, w, size, turn])
        };
        e.design.layers.iter().map(one).collect()
    }

    fn pull(e: &mut Editor, from: Point, to: Point) {
        let places = places(e);
        let now = Instant::now();
        e.press(&places, SIZE, from, 8.);
        e.pull(SIZE, to, 1., now);
        e.release();
    }

    #[test]
    fn a_layer_goes_where_the_mouse_takes_it() {
        let mut e = clock();
        assert_eq!(e.chosen().unwrap().kind(), "video", "it still needs a file");
        // The clock is at 50 %, 40 % and 18 % large.
        pull(&mut e, [500., 200.], [600., 150.]);
        assert_eq!(e.chosen().unwrap().kind(), "clock");
        assert_eq!((e.number("x"), e.number("y")), (60., 30.));
        // Its middle stays on the screen.
        pull(&mut e, [600., 150.], [5000., -900.]);
        assert_eq!((e.number("x"), e.number("y")), (100., 0.));
        // A click with a shaky hand chooses only.
        let before = e.design.clone();
        pull(&mut e, [900., 450.], [902., 451.]);
        assert_eq!(e.chosen().unwrap().kind(), "video");
        assert_eq!(e.design, before);
        // Nothing is outside of the picture.
        e.press(&places(&e), SIZE, [1200., 100.], 8.);
        assert_eq!(e.chosen().unwrap().kind(), "video");
    }

    #[test]
    fn a_corner_follows_the_mouse_also_when_the_layer_is_turned() {
        let mut e = Editor::new(Design::default());
        e.add("a", json!({ "type": "color", "width": 40, "size": 40 }));
        // From (300, 150) to (700, 350).
        pull(&mut e, [700., 350.], [800., 300.]);
        assert_eq!((e.number("width"), e.number("size")), (60., 20.));
        for key in ["width", "size"] {
            e.set(key, json!(30), Instant::now());
        }
        for turn in [30., -75., 160.] {
            e.set("rotation", json!(turn), Instant::now());
            let from = corners(&places(&e)[0].1, SIZE)[1];
            let to = [from[0] - 20., from[1] + 35.];
            pull(&mut e, from, to);
            let place = places(&e)[0].1;
            let there = corners(&place, SIZE);
            let near = |c: &Point| (c[0] - to[0]).hypot(c[1] - to[1]) < 2.;
            assert!(
                there.iter().any(near),
                "{turn}: {there:?} instead of {to:?}"
            );
            e.undo();
        }

        // A corner outside of the picture has its handle at the edge.
        e.set("rotation", json!(0), Instant::now());
        for key in ["width", "size"] {
            e.set(key, json!(150), Instant::now());
        }
        pull(&mut e, [0., 0.], [100., 50.]);
        assert_eq!((e.number("width"), e.number("size")), (120., 120.));

        // Words only have one size.
        let mut e = clock();
        pull(&mut e, [500., 200.], [500., 200.]);
        let corner = corners(&places(&e)[1].1, SIZE)[2];
        let from_middle =
            |by: f32| [0, 1].map(|i| [500., 200.][i] + (corner[i] - [500., 200.][i]) * by);
        pull(&mut e, corner, from_middle(1.5));
        assert_eq!((e.number("size"), e.number("x")), (27., 50.));
        // Never too small to be found.
        let corner = corners(&places(&e)[1].1, SIZE)[2];
        pull(&mut e, corner, [500., 200.]);
        assert_eq!(e.number("size"), 1.);
    }

    #[test]
    fn the_mouse_finds_the_smallest_layer_that_is_seen() {
        let mut e = clock();
        e.add("Tuyết", json!({ "type": "particles" }));
        let all = places(&e);
        let hit = |e: &Editor, p| e.pointer(&all, SIZE, p, 8.);
        e.press(&all, SIZE, [500., 200.], 8.);
        assert_eq!(
            e.chosen().unwrap().kind(),
            "clock",
            "not the snow before it"
        );
        e.release();
        assert_eq!(hit(&e, [500., 200.]), Pointer::Move);
        let c = corners(&all[1].1, SIZE);
        let kinds = c.map(|c| hit(&e, c));
        assert_eq!(
            kinds,
            [
                Pointer::Falling,
                Pointer::Rising,
                Pointer::Falling,
                Pointer::Rising
            ]
        );
        assert_eq!(hit(&e, [1500., 0.]), Pointer::Nothing);
        e.show(1, false);
        e.press(&all, SIZE, [500., 200.], 8.);
        assert_eq!(
            e.chosen().unwrap().kind(),
            "particles",
            "the clock is hidden"
        );
        assert_eq!(e.frame(&all), None);
    }

    #[test]
    fn the_frame_is_drawn_around_a_layer_and_never_outside_of_the_picture() {
        let size = (200, 100);
        let draw = |place: Place| {
            let mut pixels = vec![Rgb8Pixel::new(90, 90, 90); 200 * 100];
            draw_frame(&mut pixels, size, &place, 1., [0, 200, 255]);
            pixels
        };
        let at = |p: &[Rgb8Pixel], x: usize, y: usize| {
            let px = p[y * 200 + x];
            [px.r, px.g, px.b]
        };
        // From (50, 30) to (150, 70).
        let p = draw([50., 50., 50., 40., 0.]);
        let blue = |c: [u8; 3]| c[2] > 150 && c[0] < 90;
        for (x, y) in [(100, 30), (100, 70), (50, 50), (150, 50)] {
            let near = |d: usize| at(&p, x - 1 + d % 3, y - 1 + d / 3);
            assert!((0..9).any(|d| blue(near(d))), "no line at {x}, {y}");
        }
        assert_eq!(at(&p, 100, 50), [90; 3]);
        assert_eq!(at(&p, 50, 30), [255; 3]);
        // On its corner: from (100, 0) to (150, 50).
        let p = draw([50., 50., 35.355, 70.71, 45.]);
        assert!((0..9).any(|d| blue(at(&p, 124 + d % 3, 24 + d / 3))));
        for bad in [
            [1e30, 1e30, 1e30, 1e30, 1e30],
            [f32::NAN; 5],
            [f32::INFINITY, 0., 1., 1., 0.],
            [50., 50., 0., 0., 0.],
            [-900., 50., 5., 5., 10.],
            [50., 50., 4000., 4000., 33.],
        ] {
            draw(bad);
        }
    }

    #[test]
    fn arrow_keys_go_in_small_steps() {
        let mut e = clock();
        e.at = 1;
        let now = Instant::now();
        for i in 0..5 {
            e.nudge([0.2, 0.], now + Duration::from_millis(100 * i));
        }
        e.nudge([0., -2.], now + Duration::from_millis(600));
        assert_eq!((e.value("x"), e.value("y")), (json!(51), json!(38)));
        e.undo();
        assert_eq!(
            (e.value("x"), e.value("y")),
            (json!(50), json!(40)),
            "one step back"
        );
        assert!(!e.can_undo());
    }

    #[test]
    fn layers_come_go_and_change_places() {
        let mut e = clock();
        let names = |e: &Editor| -> Vec<String> {
            e.design.layers.iter().map(|l| l.name.clone()).collect()
        };
        assert!(e.add("Đồng hồ", json!({ "type": "clock" })));
        assert_eq!(
            (names(&e), e.at),
            (
                vec![
                    "Video".into(),
                    "Đồng hồ".into(),
                    "Ngày".into(),
                    "Đồng hồ 2".into()
                ],
                3
            )
        );
        // What fills the screen goes under the rest.
        e.add("Ảnh", json!({ "type": "picture" }));
        assert_eq!((names(&e)[1].as_str(), e.at), ("Ảnh", 1));
        e.shift(true);
        assert_eq!((names(&e)[2].as_str(), e.at), ("Ảnh", 2));
        e.shift(false);
        e.shift(false);
        e.shift(false);
        assert_eq!((names(&e)[0].as_str(), e.at), ("Ảnh", 0));
        e.remove();
        assert_eq!((names(&e).len(), e.at), (4, 0));
        e.at = 3;
        e.remove();
        assert_eq!(e.at, 2);
        for _ in 0..3 {
            e.remove();
        }
        assert!(e.chosen().is_none());
        e.remove();
        e.shift(true);
        e.nudge([1., 1.], Instant::now());
        e.set("size", json!(3), Instant::now());
        e.add_reaction();
        assert!(e.design.layers.is_empty());
        // Everything is still the file that reading accepts.
        assert_eq!(Design::read(&e.design.text()).unwrap(), e.design);
    }

    #[test]
    fn there_is_no_layer_number_33() {
        let mut e = Editor::new(Design::default());
        for _ in 0..MOST_LAYERS {
            assert!(e.add("Chữ", json!({ "type": "text" })));
        }
        assert!(e.is_full() && !e.add("Chữ", json!({ "type": "text" })));
        assert_eq!(e.design.layers.len(), MOST_LAYERS);
        assert!(Design::read(&e.design.text()).is_ok());
        e.undo();
        assert!(!e.is_full());
    }

    #[test]
    fn goes_back_fifty_steps_and_forth_again() {
        let mut e = clock();
        e.at = 1;
        let now = Instant::now();
        // Changes of the same thing within a second belong together.
        for i in 0..20 {
            e.set("size", json!(20 + i), now + Duration::from_millis(50 * i));
        }
        e.set("opacity", json!(50), now + Duration::from_secs(1));
        e.set("opacity", json!(50), now + Duration::from_secs(1));
        e.undo();
        assert_eq!(
            (e.value("opacity"), e.value("size")),
            (json!(100), json!(39))
        );
        e.undo();
        assert_eq!(e.value("size"), json!(18));
        assert!(!e.can_undo());
        e.redo();
        e.redo();
        e.redo();
        assert_eq!(
            (e.value("opacity"), e.value("size")),
            (json!(50), json!(39))
        );

        for i in 0..80 {
            e.set(
                "rotation",
                json!(i + 1),
                now + Duration::from_secs(10 + 2 * i),
            );
        }
        let mut count = 0;
        while e.can_undo() {
            e.undo();
            count += 1;
        }
        assert_eq!((count, e.value("rotation")), (50, json!(30)));
        // A new change ends the way forth.
        e.redo();
        e.set("x", json!(1), now);
        e.redo();
        assert_eq!((e.value("rotation"), e.value("x")), (json!(31), json!(1)));

        // Undo brings back the layer that was chosen, too.
        e.at = 2;
        e.remove();
        e.at = 0;
        e.undo();
        assert_eq!((e.at, e.design.layers.len()), (2, 3));
    }

    #[test]
    fn what_reacts_is_written_so_that_it_can_be_read() {
        let mut e = clock();
        e.at = 1;
        let now = Instant::now();
        e.add_reaction();
        e.add_reaction();
        e.set_reaction(1, "to", json!(CAUSES[6]), now);
        e.set_reaction(1, "change", json!(CHANGES[4]), now);
        e.set_reaction(1, "by", json!(-25), now);
        assert_eq!(e.chosen().unwrap().reactions(), [(0, 0, 10.), (6, 4, -25.)]);
        assert_eq!(Design::read(&e.design.text()).unwrap(), e.design);
        e.remove_reaction(0);
        e.remove_reaction(5);
        assert_eq!(e.chosen().unwrap().reactions(), [(6, 4, -25.)]);
        e.remove_reaction(0);
        assert!(!e.chosen().unwrap().json.contains_key("react"));
        assert_eq!(amounts(10.).0[amounts(10.).1], 10.);
        let (all, at) = amounts(12.);
        assert_eq!((all.len(), all[at]), (AMOUNTS.len() + 1, 12.));
        assert_eq!(amounts(9999.).1, AMOUNTS.len());
    }

    #[test]
    fn every_value_of_every_kind_has_a_control() {
        let fonts = vec!["Arial".to_string()];
        let today = Date {
            year: 2026,
            month: 12,
            day: 23,
            weekday: 3,
        };
        for kind in KINDS {
            let mut e = Editor::new(Design::default());
            e.add(kind, json!({ "type": kind }));
            let mut keys: Vec<String> = usual(kind).unwrap().keys().cloned().collect();
            keys.retain(|k| k != "visible");
            for lang in [Lang::Vi, Lang::En] {
                let all = items(e.chosen().unwrap(), &today, &fonts, lang);
                for key in &keys {
                    let item = all.iter().find(|i| i.key == *key);
                    let item = item.unwrap_or_else(|| panic!("{kind} has nothing for {key}"));
                    let value = e.value(key);
                    let fits = match &item.control {
                        Control::Slider { min, max, .. } => {
                            value.as_f64().is_some_and(|n| (*min..=*max).contains(&n))
                        }
                        Control::List(all) => all.iter().any(|(_, v)| *v == value),
                        _ => true,
                    };
                    assert!(fits, "{kind} {key}: {value}");
                }
            }
        }
        // A second colour is there when it is asked for.
        let mut e = Editor::new(Design::default());
        e.add("a", json!({ "type": "color" }));
        let count = |e: &Editor| {
            let all = items(e.chosen().unwrap(), &today, &fonts, Lang::En);
            let value = |key: &str| Some(e.value(key));
            all.iter().filter(|i| shown(&i.condition, &value)).count()
        };
        let one = count(&e);
        e.set(TWO_COLORS, json!(true), Instant::now());
        assert_eq!((count(&e), e.value(TWO_COLORS)), (one + 2, json!(true)));
        e.set(TWO_COLORS, json!(false), Instant::now());
        assert_eq!((count(&e), e.value("color2")), (one, json!("")));
        // The date looks as it will on the wallpaper, and an own way of writing it stays.
        let mut e = clock();
        e.at = 2;
        e.set("format", json!("yy-MM"), Instant::now());
        let all = items(e.chosen().unwrap(), &today, &fonts, Lang::Vi);
        let Some(Control::List(dates)) = all.iter().find(|i| i.key == "format").map(|i| &i.control)
        else {
            panic!("no dates");
        };
        assert_eq!(
            (dates[0].0.as_str(), dates[1].0.as_str()),
            ("yy-MM", "Thứ Tư, 23 tháng 12")
        );
    }
}
