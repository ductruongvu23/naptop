//! The layers of a scene: what its files say, in the form that drawing needs.

use super::Trouble;
use super::files::Files;
use super::gpu::{Blend, Order, SLOTS};
use super::math::{ALL, Matrix, Part};
use super::particle::{Kind, Look, System, Tuning};
use super::puppet::Puppet;
use super::setting::{Clock, Clocks, Setting, User, follows, settle, timeline};
use super::shader::{Program, Switches};
use super::text::{Room, Text};
use super::value::{list, number as number_of, numbers};
use serde_json::{Map, Value, json};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use windows::Win32::Graphics::Direct3D11::ID3D11ShaderResourceView;
use windows::Win32::Graphics::Dxgi::Common::*;

/// What a wallpaper asked for and did not get.
#[derive(Default)]
pub struct Notes(RefCell<Vec<Trouble>>);

impl Notes {
    const MOST: usize = 50;

    pub fn push(&self, t: Trouble) {
        let mut all = self.0.borrow_mut();
        if all.len() < Notes::MOST && !all.contains(&t) {
            all.push(t);
        }
    }

    pub fn add(&self, file: &str, text: impl Into<String>) {
        self.push(Trouble {
            file: file.into(),
            line: 0,
            text: text.into(),
        });
    }

    pub fn all(&self) -> Vec<Trouble> {
        self.0.borrow().clone()
    }

    pub fn clear(&self) {
        self.0.borrow_mut().clear();
    }
}

/// Where a shader gets a picture from.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Name {
    File(Rc<str>),
    /// What the person picked for this setting, or else the other one. `$` starts the names of the
    /// pictures that belong to the song.
    Picked(Rc<str>, Option<Box<Name>>),
    /// The finished picture of another layer.
    Layer(i64),
    /// A helper picture of the effect, or what is on the screen when it has none with this name.
    Buffer(Rc<str>),
    /// What the effect works on.
    Input,
}

impl Name {
    pub fn read(text: &str) -> Option<Name> {
        if let Some(rest) = text.strip_prefix("_rt_imageLayerComposite_") {
            return Some(Name::Layer(rest.split('_').next()?.parse().ok()?));
        }
        if let Some(file) = text.strip_prefix("file:") {
            return Some(Name::File(file.into()));
        }
        match text {
            "" => None,
            "previous" => Some(Name::Input),
            t if t.starts_with("_rt_") || t.starts_with("_alias_") => Some(Name::Buffer(t.into())),
            t => Some(Name::File(format!("materials/{t}.tex").into())),
        }
    }
}

pub type Programs = RefCell<Vec<(u64, Option<Rc<Program>>)>>;

/// A shader with everything that its author set.
pub struct Material {
    /// Names of the vertex and of the pixel shader.
    pub shader: [Rc<str>; 2],
    pub switches: Switches,
    /// By their name in small letters.
    pub numbers: HashMap<String, Setting>,
    pub pictures: Vec<Option<Name>>,
    pub blend: Blend,
    /// The programs made from it so far, by what drawing added to the switches.
    pub programs: Programs,
}

impl Material {
    pub fn new(shader: &str, blend: Blend) -> Material {
        let shader: Rc<str> = shader.into();
        Material {
            shader: [shader.clone(), shader],
            switches: Switches::new(),
            numbers: HashMap::new(),
            pictures: Vec::new(),
            blend,
            programs: Programs::default(),
        }
    }

    fn set_picture(&mut self, slot: usize, name: Name) {
        if slot < SLOTS {
            if self.pictures.len() <= slot {
                self.pictures.resize(slot + 1, None);
            }
            self.pictures[slot] = Some(name);
        }
    }
}

pub enum Size {
    /// Divided by this.
    Part(f32),
    /// This many pixels on its longer side.
    Fit(f32),
    Exact(u32, u32),
}

/// A picture that an effect needs on its way.
pub struct Buffer {
    pub name: Rc<str>,
    pub size: Size,
    /// The same as the layer's own when it is not given.
    pub format: Option<DXGI_FORMAT>,
    pub repeat: bool,
    /// Is read before it is drawn again, so it belongs to this effect alone.
    pub lasting: bool,
}

pub enum Pass {
    Draw {
        material: Material,
        /// A buffer, or the picture that the next one works on.
        to: Option<Rc<str>>,
        bind: Vec<(usize, Name)>,
    },
    Copy(Rc<str>, Rc<str>),
    Swap(Rc<str>, Rc<str>),
    /// Switched off by its author, or broken. The numbers of the others stay the same.
    Nothing,
}

pub struct Effect {
    pub name: String,
    pub visible: Setting,
    pub passes: Vec<Pass>,
    pub buffers: Vec<Buffer>,
    /// How far, as a part of the layer, it looks away from the point that it draws. None: anywhere,
    /// or not known.
    pub reach: Option<f32>,
    /// The slot of the picture that says where it works, and whether that one holds directions.
    /// Outside of it the effect gives back what it got.
    pub guard: Option<(usize, bool)>,
}

impl Effect {
    pub fn on(&self, time: f64) -> bool {
        self.visible.yes(time)
    }

    /// The picture that says where a simple effect works.
    pub fn guard(&self) -> Option<(&Name, bool)> {
        let (slot, directions) = self.guard?;
        let [Pass::Draw { material, .. }] = &self.passes[..] else {
            return None;
        };
        Some((material.pictures.get(slot)?.as_ref()?, directions))
    }
}

/// `reach` and `guard` of the effects that come with Wallpaper Engine.
fn about(file: &str) -> (Option<f32>, Option<(usize, bool)>) {
    let name = file.strip_prefix("effects/");
    let name = name.and_then(|n| n.strip_suffix("/effect.json"));
    let Some(name) = name else {
        return (None, None);
    };
    let reach = match name {
        "tint" | "pulse" | "opacity" | "shimmer" | "colorkey" | "blend" | "blendgradient"
        | "filmgrain" => Some(0.),
        "waterwaves"
        | "waterflow"
        | "waterripple"
        | "shake"
        | "foliagesway"
        | "iris"
        | "depthparallax"
        | "chromatic_aberration"
        | "vhs" => Some(0.06),
        "blur" | "blurprecise" | "localcontrast" => Some(0.1),
        _ => None,
    };
    let guard = match name {
        "waterwaves" | "waterripple" | "tint" | "shimmer" | "iris" => Some((1, false)),
        "pulse" | "depthparallax" => Some((2, false)),
        "waterflow" | "shake" => Some((1, true)),
        _ => None,
    };
    (reach, guard)
}

/// A particle system with the materials of all its kinds.
pub struct Particles {
    pub system: System,
    pub materials: Vec<Option<Material>>,
}

type Written = (Text, ID3D11ShaderResourceView, Room);

#[derive(Default)]
pub struct Layer {
    pub id: i64,
    pub name: String,
    pub parent: Option<i64>,
    /// None for one that cannot be seen itself.
    pub material: Option<Material>,
    pub effects: Vec<Effect>,
    pub puppet: Option<(Puppet, RefCell<Option<Order>>)>,
    pub particles: Option<Particles>,
    /// Covers the whole scene.
    pub full: bool,
    /// For a shape: the part it fills of a square that is as high as the scene. That is more than all
    /// of it where its light shafts reach out of it.
    pub square: Option<Part>,
    /// Its picture is what lies behind it.
    pub behind: bool,
    pub is_text: bool,
    /// How it mixes with what lies behind it, as a number of Wallpaper Engine. 0 is the usual way.
    pub mode: i64,
    /// Other layers whose pictures it uses.
    pub uses: Vec<i64>,
    pub clocks: Vec<usize>,
    /// What scripts want to know: its size from its files, when it does not say one itself.
    json: Value,
    values: HashMap<&'static str, Setting>,
    instance: HashMap<String, Setting>,
    pub poses: Value,
    /// The text as it was drawn last.
    pub written: RefCell<Option<Written>>,
    /// Where it is, worked out once for each picture.
    pub world: Cell<Option<Matrix>>,
    /// The frame of its moving picture, when a script decides about it.
    pub frames: Cell<Option<Clock>>,
    /// A script can stop particles.
    pub stopped: bool,
}

/// What drawing asks of a layer. Scripts can change all of it.
const KEYS: [&str; 34] = [
    "origin",
    "angles",
    "scale",
    "size",
    "visible",
    "alpha",
    "brightness",
    "color",
    "parallaxDepth",
    "alignment",
    "solid",
    "disablepropagation",
    "text",
    "font",
    "pointsize",
    "horizontalalign",
    "verticalalign",
    "anchor",
    "padding",
    "limitwidth",
    "maxwidth",
    "limitrows",
    "maxrows",
    "limituseellipsis",
    "opaquebackground",
    "backgroundcolor",
    "backgroundbrightness",
    "perspective",
    "volume",
    "react",
    "x",
    "y",
    "width",
    "height",
];

const POINTS: [&str; 8] = [
    "controlpoint0",
    "controlpoint1",
    "controlpoint2",
    "controlpoint3",
    "controlpoint4",
    "controlpoint5",
    "controlpoint6",
    "controlpoint7",
];

impl Layer {
    /// One that only shows this picture.
    pub fn new(id: i64, picture: Name) -> Layer {
        let mut m = Material::new("naptop_copy", Blend::Off);
        m.set_picture(0, picture);
        Layer {
            id,
            material: Some(m),
            ..Default::default()
        }
    }

    pub fn get(&self, key: &str) -> Option<&Setting> {
        self.values.get(key)
    }

    pub fn number(&self, key: &str, time: f64, usual: f32) -> f32 {
        self.get(key).map_or(usual, |s| s.number(time, usual))
    }

    pub fn three(&self, key: &str, time: f64, usual: f32) -> [f32; 3] {
        let few = self.get(key).map(|s| s.few(time));
        few.map_or([usual; 3], |f| f.three([usual; 3]))
    }

    /// Two numbers. One alone counts for both.
    pub fn two(&self, key: &str, time: f64) -> Option<[f32; 2]> {
        let few = self.get(key)?.few(time);
        match few.n {
            0 => None,
            1 => Some([few.x[0]; 2]),
            _ => Some([few.x[0], few.x[1]]),
        }
    }

    pub fn yes(&self, key: &str, time: f64, usual: bool) -> bool {
        self.get(key).map_or(usual, |s| s.yes(time))
    }

    pub fn text(&self, key: &str) -> std::borrow::Cow<'_, str> {
        self.get(key).map_or("".into(), Setting::text)
    }

    /// Takes over a value that a script gave, by its path in the layer.
    pub fn put(&mut self, path: &str, value: Value) {
        let mut parts = path.splitn(5, '.');
        let mut next = || parts.next().unwrap_or("");
        let number = |t: &str| t.parse::<usize>().unwrap_or(usize::MAX);
        match next() {
            "effects" => {
                let Some(e) = self.effects.get_mut(number(next())) else {
                    return;
                };
                if next() == "visible" {
                    e.visible.put(value);
                } else if let Some(Pass::Draw { material, .. }) = e.passes.get_mut(number(next())) {
                    put(&mut material.numbers, next(), value);
                }
            }
            "instance" => put(&mut self.instance, next(), value),
            "material" => {
                let key = next();
                let own = self.material.iter_mut();
                let particles = self.particles.iter_mut();
                let of_particles = particles.flat_map(|p| p.materials.iter_mut().flatten());
                for m in own.chain(of_particles) {
                    put(&mut m.numbers, key, value.clone());
                }
            }
            "parent" => self.parent = value.as_i64(),
            "playing" => self.stopped = value == false,
            "emit" => {
                if let Some(p) = &mut self.particles {
                    p.system.emit(number_of(&value, 1.));
                }
            }
            "animationlayers" => {
                let (i, key) = (number(next()), next().to_string());
                if let Some(Value::Object(m)) = self.poses.get_mut(i) {
                    m.insert(key, value);
                }
            }
            key => {
                if let Some(k) = KEYS.iter().find(|k| **k == key) {
                    match self.values.get_mut(k) {
                        Some(s) => s.put(value),
                        None => drop(self.values.insert(k, Setting::fixed(value))),
                    }
                }
            }
        }
    }

    /// The person picked something else for `name`. Gives back what changed for scripts.
    pub fn renew(&mut self, name: &str, user: &User) -> Vec<(&'static str, Value)> {
        let mut changed = Vec::new();
        for (key, s) in &mut self.values {
            if s.renew(name, user) {
                changed.push((*key, s.value().clone()));
            }
        }
        for s in self.instance.values_mut() {
            s.renew(name, user);
        }
        let own = self.material.iter_mut();
        let of_effects = self.effects.iter_mut().flat_map(|e| {
            e.visible.renew(name, user);
            e.passes.iter_mut().filter_map(|p| match p {
                Pass::Draw { material, .. } => Some(material),
                _ => None,
            })
        });
        let particles = self.particles.iter_mut();
        let of_particles = particles.flat_map(|p| p.materials.iter_mut().flatten());
        for m in own.chain(of_effects).chain(of_particles) {
            for s in m.numbers.values_mut() {
                s.renew(name, user);
            }
        }
        changed
    }

    /// Everything that draws for this layer.
    pub fn materials(&self) -> impl Iterator<Item = &Material> {
        let passes = self.effects.iter().flat_map(|e| &e.passes);
        let of_effects = passes.filter_map(|p| match p {
            Pass::Draw { material, .. } => Some(material),
            _ => None,
        });
        let of_particles = self.particles.iter().flat_map(|p| p.materials.iter());
        self.material
            .iter()
            .chain(of_effects)
            .chain(of_particles.flatten())
    }

    /// The person's changes to a particle system. `deep`: colours can be brighter than white.
    pub fn tuning(&self, time: f64, deep: bool) -> Tuning {
        let get = |key: &str| self.instance.get(key).map(|s| s.few(time));
        let one = |key| get(key).and_then(|f| f.one()).unwrap_or(1.);
        let color = match (get("colorn"), get("color")) {
            (Some(c), _) if c.n > 0 => c.three([1.; 3]),
            (_, Some(c)) if c.n > 0 => c.three([255.; 3]).map(|x| x / 255.),
            _ => [1.; 3],
        };
        let light = if deep { one("brightness") } else { 1. };
        Tuning {
            alpha: one("alpha"),
            size: one("size"),
            life: one("lifetime"),
            rate: one("rate"),
            speed: one("speed"),
            count: one("count"),
            color: color.map(|x| x * light),
            points: (POINTS.iter().enumerate())
                .filter_map(|(i, key)| Some((i, get(key)?.three([0.; 3]))))
                .collect(),
        }
    }

    /// The object that it was made from, without its scripts.
    pub fn json(&self) -> &Value {
        &self.json
    }

    pub fn forget_json(&mut self) {
        self.json = Value::Null;
    }

    /// Whether it shows a picture from a file.
    pub fn shows_file(&self) -> bool {
        let first = self.material.as_ref().and_then(|m| m.pictures.first());
        !self.full && !self.behind && matches!(first, Some(Some(Name::File(_) | Name::Picked(..))))
    }
}

fn parts<'a>(v: &'a mut Value, key: &str) -> impl Iterator<Item = &'a mut Value> {
    let all = v.get_mut(key).and_then(Value::as_array_mut);
    all.into_iter().flatten()
}

/// The part of its square that a shape needs, so that all corners of its light shafts are in it. The
/// corners are told as parts of that from then on.
fn widen(o: &mut Value) -> Part {
    let mut corners = |visit: &mut dyn FnMut(&mut Value)| {
        let shafts = |e: &&mut Value| {
            e["file"]
                .as_str()
                .is_some_and(|f| f.contains("lightshafts"))
        };
        for e in parts(o, "effects").filter(shafts) {
            for p in parts(e, "passes") {
                let all = p.get_mut("constantshadervalues");
                let all = all.and_then(Value::as_object_mut).into_iter().flatten();
                let all = all.filter(|(k, v)| k.starts_with("point") && v.is_string());
                all.for_each(|(_, v)| visit(v));
            }
        }
    };
    let mut part = ALL;
    corners(&mut |v| {
        if let [x, y] = numbers(v)[..] {
            let [x, y] = [x, y].map(|x| x.clamp(-4., 5.));
            part = [
                part[0].min(x),
                part[1].min(y),
                part[2].max(x),
                part[3].max(y),
            ];
        }
    });
    corners(&mut |v| {
        if let [x, y] = numbers(v)[..] {
            let (x, y) = (x - part[0], y - part[1]);
            let (w, h) = (part[2] - part[0], part[3] - part[1]);
            *v = json!(format!("{} {}", x / w, y / h));
        }
    });
    part
}

fn put(to: &mut HashMap<String, Setting>, key: &str, value: Value) {
    match to.get_mut(key) {
        Some(s) => s.put(value),
        None => drop(to.insert(key.into(), Setting::fixed(value))),
    }
}

/// A script and the value of its layer that it works on.
#[derive(Debug)]
pub struct Piece {
    pub path: String,
    pub text: String,
    pub value: Value,
    pub properties: Map<String, Value>,
    /// Properties that follow what the person picks, with its name.
    pub follow: Map<String, Value>,
    pub clock: Option<usize>,
}

/// Everything that reading a layer needs.
pub struct Reading<'a> {
    pub files: &'a Files,
    pub user: &'a User,
    pub clocks: &'a Clocks,
    pub notes: &'a Notes,
}

impl Reading<'_> {
    pub fn setting(&self, v: &Value) -> Setting {
        Setting::read(v, self.user, self.clocks)
    }

    fn json(&self, file: &str) -> Option<Value> {
        let found = self.files.json(file);
        if found.is_none() {
            let why = if self.files.has(file) {
                "broken"
            } else {
                "missing"
            };
            self.notes.add(file, why);
        }
        found
    }

    /// Reads a material, changed by what the scene says about this use of it.
    pub fn material(&self, file: &str, over: &Value) -> Option<Material> {
        let d = self.json(file)?;
        let p = &d["passes"][0];
        let blend = match p["blending"].as_str() {
            Some("additive") => Blend::Add,
            Some("normal" | "disabled") => Blend::Off,
            _ => Blend::Alpha,
        };
        let mut m = Material::new(p["shader"].as_str()?, blend);
        self.fill(&mut m, p);
        for (picked, name) in p["usershadervalues"].as_object().into_iter().flatten() {
            if let Some(name) = name.as_str() {
                let usual = &p["constantshadervalues"][name];
                let v = json!({ "user": picked, "value": usual });
                m.numbers.insert(name.to_lowercase(), self.setting(&v));
            }
        }
        self.fill(&mut m, over);
        Some(m)
    }

    fn fill(&self, m: &mut Material, from: &Value) {
        for (k, v) in from["combos"].as_object().into_iter().flatten() {
            let v = v.as_i64().or(v.as_bool().map(i64::from)).unwrap_or(0);
            m.switches.insert(k.to_uppercase(), v);
        }
        for (k, v) in from["constantshadervalues"]
            .as_object()
            .into_iter()
            .flatten()
        {
            m.numbers.insert(k.to_lowercase(), self.setting(v));
        }
        for (i, v) in list(&from["textures"]).iter().enumerate() {
            if let Some(name) = v.as_str().and_then(Name::read) {
                m.set_picture(i, name);
            }
        }
        for (i, v) in list(&from["usertextures"]).iter().enumerate().take(SLOTS) {
            if let Some(name) = v.as_str().or(v["name"].as_str()) {
                let old = m.pictures.get(i).cloned().flatten().map(Box::new);
                m.set_picture(i, Name::Picked(name.into(), old));
            }
        }
    }

    fn effect(&self, e: &Value) -> Option<Effect> {
        let file = e["file"].as_str()?;
        let d = self.json(file)?;
        let mut switches = Switches::new();
        for p in list(&e["passes"]) {
            for (k, v) in p["combos"].as_object().into_iter().flatten() {
                switches.insert(k.to_uppercase(), v.as_i64().unwrap_or(0));
            }
        }
        // Some passes are only there when a switch is set.
        let wanted = |p: &Value| {
            list(&p["conditions"]).iter().all(|c| {
                let mut all = c.as_object().into_iter().flatten();
                all.all(|(k, v)| {
                    let have = switches.get(&k.to_uppercase()).copied().unwrap_or(0);
                    Some(have) == v.as_i64()
                })
            })
        };
        let name = |v: &Value| v.as_str().map(Rc::<str>::from);
        let passes: Vec<Pass> = list(&d["passes"])
            .iter()
            .enumerate()
            .map(|(i, p)| {
                if !wanted(p) {
                    return Pass::Nothing;
                }
                if let Some(command) = p["command"].as_str() {
                    let ends = (name(&p["source"]), name(&p["target"]));
                    return match (command, ends) {
                        ("copy", (Some(a), Some(b))) => Pass::Copy(a, b),
                        ("swap", (Some(a), Some(b))) => Pass::Swap(a, b),
                        _ => Pass::Nothing,
                    };
                }
                let material = p["material"].as_str();
                let Some(material) = material.and_then(|m| self.material(m, &e["passes"][i]))
                else {
                    return Pass::Nothing;
                };
                let bind = list(&p["bind"]).iter().filter_map(|b| {
                    Some((
                        b["index"].as_u64()? as usize,
                        Name::read(b["name"].as_str()?)?,
                    ))
                });
                Pass::Draw {
                    material,
                    to: name(&p["target"]),
                    bind: bind.collect(),
                }
            })
            .collect();
        let mut buffers: Vec<Buffer> = list(&d["fbos"]).iter().filter_map(buffer).collect();
        for name in lasting(&passes) {
            if let Some(b) = buffers.iter_mut().find(|b| b.name == name) {
                b.lasting = true;
            }
        }
        let (reach, guard) = about(file);
        Some(Effect {
            name: e["name"].as_str().unwrap_or("").into(),
            visible: self.setting(&e["visible"]),
            passes,
            buffers,
            reach,
            guard,
        })
    }

    /// Prepares the animations of an object and takes out its scripts.
    pub fn take_out(&self, o: &mut Value) -> Vec<Piece> {
        let mut pieces = Vec::new();
        self.wind(o);
        self.lift(o, "", &mut pieces);
        pieces
    }

    /// Makes a layer from an object of the scene, and gives back the scripts that were in it.
    pub fn layer(&self, mut o: Value, id: i64) -> (Layer, Vec<Piece>) {
        let first = self.clocks.borrow().len();
        let pieces = self.take_out(&mut o);
        let mut l = Layer {
            id,
            name: o["name"].as_str().unwrap_or("").into(),
            parent: o["parent"].as_i64(),
            mode: o["colorBlendMode"].as_i64().unwrap_or(0),
            clocks: (first..self.clocks.borrow().len()).collect(),
            poses: self.settled(o["animationlayers"].take()),
            ..Default::default()
        };
        if let Some(model) = o["image"].as_str().map(String::from) {
            self.image(&mut l, &mut o, &model);
        } else if o["shape"].is_string() {
            l.material = Some(Material::new("naptop_clear", Blend::Add));
            l.square = Some(widen(&mut o));
        } else if let Some(file) = o["particle"].as_str() {
            l.particles = self.particles(file, id);
        } else if !o["text"].is_null() {
            l.is_text = true;
            l.material = Some(Material::new("naptop_text", Blend::Alpha));
        } else if o["model"].is_string() || o["light"].is_string() {
            self.notes
                .add(&l.name, "3D models and lights are not drawn");
        }
        let effects = list(&o["effects"]).iter();
        l.effects = effects.filter_map(|e| self.effect(e)).collect();
        for key in KEYS {
            if !o[key].is_null() {
                l.values.insert(key, self.setting(&o[key]));
            }
        }
        for (k, v) in o["instanceoverride"].as_object().into_iter().flatten() {
            l.instance.insert(k.clone(), self.setting(v));
        }
        let mut uses: Vec<i64> = l
            .materials()
            .flat_map(|m| m.pictures.iter().flatten())
            .filter_map(|n| match n {
                Name::Layer(other) if *other != id => Some(*other),
                _ => None,
            })
            .collect();
        uses.sort_unstable();
        uses.dedup();
        l.uses = uses;
        l.json = o;
        (l, pieces)
    }

    /// Movements of a puppet, with what the person picked for them.
    fn settled(&self, moves: Value) -> Value {
        let each = |m: &Value| match m {
            Value::Object(m) => {
                let all = m.iter().map(|(k, v)| (k.clone(), settle(v, self.user)));
                Value::Object(all.collect())
            }
            m => m.clone(),
        };
        list(&moves).iter().map(each).collect()
    }

    fn image(&self, l: &mut Layer, o: &mut Value, model: &str) {
        let Some(d) = self.json(model) else { return };
        l.behind = d["passthrough"] == true;
        l.full = d["fullscreen"] == true;
        let material = d["material"].as_str();
        l.material = material.and_then(|m| self.material(m, &o["instance"]));
        if let Some(file) = d["puppet"].as_str() {
            let puppet = self.files.read(file).and_then(|b| Puppet::read(&b));
            if puppet.is_none() {
                self.notes.add(file, "this puppet is not known");
            }
            l.puppet = puppet.map(|p| (p, RefCell::default()));
        }
        if o["size"].is_null()
            && let (Some(w), Some(h)) = (d["width"].as_f64(), d["height"].as_f64())
        {
            o["size"] = json!(format!("{w} {h}"));
        }
    }

    fn particles(&self, file: &str, id: i64) -> Option<Particles> {
        let (mut kinds, mut unknown) = (Vec::new(), Vec::new());
        let open = |name: &str| self.json(name);
        let kind = Kind::read(file, &open, &mut kinds, &mut unknown, 0)?;
        for u in unknown {
            self.notes.add(file, format!("{u} is not known"));
        }
        let materials = kinds.iter().map(|k| {
            let mut m = self.material(&k.material, &Value::Null)?;
            if matches!(k.look, Look::Rope { .. } | Look::Trail { .. }) {
                m.shader = ["naptop_rope".into(), "genericropeparticle".into()];
            }
            Some(m)
        });
        Some(Particles {
            materials: materials.collect(),
            system: System::new(&kind, id as u32),
        })
    }

    /// Gives every animation of an object its clock. Those that belong together share one.
    fn wind(&self, o: &mut Value) {
        let mut names = HashMap::new();
        let start = |a: &mut Value| {
            let mut clocks = self.clocks.borrow_mut();
            let on = a["options"]["startpaused"] != true;
            clocks.push(Rc::new(Cell::new(Clock { on, ..Clock::START })));
            a["clock"] = json!(clocks.len() - 1);
            clocks.len() - 1
        };
        for (key, v) in o.as_object_mut().into_iter().flatten() {
            if let Some(a) = v.get_mut("animation").filter(|a| a.is_object())
                && a["options"]["parent"].is_null()
            {
                names.insert(key.clone(), start(a));
            }
        }
        each_animation(o, &mut |a| {
            if a["clock"].is_null() {
                let parent = a["options"]["parent"]["key"].as_str();
                match parent.and_then(|p| names.get(p)) {
                    Some(&n) => a["clock"] = json!(n),
                    None => drop(start(a)),
                }
            }
        });
    }

    /// Takes the scripts out of an object.
    fn lift(&self, v: &mut Value, path: &str, out: &mut Vec<Piece>) {
        match v {
            Value::Object(m) => {
                for (k, x) in m.iter_mut() {
                    // These say where a number is in the file, not in the layer.
                    let path = match k.as_str() {
                        "scriptproperties" => continue,
                        "constantshadervalues" | "value" => path.to_string(),
                        "instanceoverride" => "instance".into(),
                        _ if path.is_empty() => k.clone(),
                        _ if path.contains(".passes.") => format!("{path}.{}", k.to_lowercase()),
                        _ => format!("{path}.{k}"),
                    };
                    self.lift(x, &path, out);
                }
                let Some(Value::String(text)) = m.remove("script") else {
                    return;
                };
                let (mut properties, mut follow) = (Map::new(), Map::new());
                let given = m.get("scriptproperties").and_then(Value::as_object);
                for (k, x) in given.into_iter().flatten() {
                    properties.insert(k.clone(), settle(x, self.user));
                    let mut names = Vec::new();
                    follows(x, &mut names);
                    if let Some(name) = names.first() {
                        follow.insert(k.clone(), json!(name));
                    }
                }
                let clock = m.get("animation").and_then(|a| a["clock"].as_u64());
                out.push(Piece {
                    path: path.into(),
                    text,
                    value: settle(m.get("value").unwrap_or(&Value::Null), self.user),
                    properties,
                    follow,
                    clock: clock.map(|c| c as usize),
                });
            }
            Value::Array(a) => {
                for (i, x) in a.iter_mut().enumerate() {
                    self.lift(x, &format!("{path}.{i}"), out);
                }
            }
            _ => {}
        }
    }
}

fn each_animation(v: &mut Value, visit: &mut dyn FnMut(&mut Value)) {
    match v {
        Value::Object(m) => {
            for (k, x) in m {
                if k == "animation" && x.is_object() {
                    visit(x);
                } else {
                    each_animation(x, visit);
                }
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|x| each_animation(x, visit)),
        _ => {}
    }
}

fn buffer(b: &Value) -> Option<Buffer> {
    let exact = (b["width"].as_u64(), b["height"].as_u64());
    let size = match (exact, b["fit"].as_f64()) {
        ((Some(w), Some(h)), _) => Size::Exact(w as u32, h as u32),
        (_, Some(most)) => Size::Fit(most as f32),
        _ => Size::Part(number_of(&b["scale"], 1.).max(0.01)),
    };
    let format = match b["format"].as_str().unwrap_or("") {
        "r8" => Some(DXGI_FORMAT_R8_UNORM),
        "rg88" => Some(DXGI_FORMAT_R8G8_UNORM),
        "r16f" => Some(DXGI_FORMAT_R16_FLOAT),
        "rg1616f" => Some(DXGI_FORMAT_R16G16_FLOAT),
        "rgba16161616f" => Some(DXGI_FORMAT_R16G16B16A16_FLOAT),
        "r32f" => Some(DXGI_FORMAT_R32_FLOAT),
        _ => None,
    };
    Some(Buffer {
        name: b["name"].as_str()?.into(),
        size,
        format,
        repeat: b["uvs"] == "repeat",
        lasting: b["unique"] == true,
    })
}

/// The buffers that are read before they are drawn, so they need what the last picture left there.
fn lasting(passes: &[Pass]) -> HashSet<Rc<str>> {
    let (mut drawn, mut lasting) = (HashSet::new(), HashSet::new());
    for p in passes {
        let mut read = |name: &Rc<str>| {
            if !drawn.contains(name) {
                lasting.insert(name.clone());
            }
        };
        match p {
            Pass::Draw { material, to, bind } => {
                let bound = bind.iter().map(|b| &b.1);
                for n in bound.chain(material.pictures.iter().flatten()) {
                    if let Name::Buffer(name) = n {
                        read(name);
                    }
                }
                drawn.extend(to.clone());
            }
            Pass::Copy(from, to) => {
                read(from);
                drawn.insert(to.clone());
            }
            Pass::Swap(a, b) => lasting.extend([a.clone(), b.clone()]),
            Pass::Nothing => {}
        }
    }
    lasting
}

/// What a script has to know about a layer.
pub fn describe(
    l: &Layer,
    clocks: &[Option<Value>],
    size: [f32; 2],
    frames: Option<[f32; 2]>,
) -> Value {
    let mut values = Map::new();
    for (k, s) in &l.values {
        values.insert((*k).into(), s.value().clone());
    }
    if !values.contains_key("size") && !l.is_text && l.material.is_some() {
        values.insert("size".into(), json!(format!("{} {}", size[0], size[1])));
    }
    let timelines: Vec<Value> = l
        .clocks
        .iter()
        .filter_map(|&n| {
            let mut t = clocks.get(n)?.clone()?;
            t["key"] = json!(n);
            Some(t)
        })
        .collect();
    let effects = l.effects.iter().map(|e| {
        let passes = e.passes.iter().map(|p| match p {
            Pass::Draw { material, .. } => {
                let all = material.numbers.iter();
                Value::Object(all.map(|(k, s)| (k.clone(), s.value().clone())).collect())
            }
            _ => json!({}),
        });
        json!({ "name": e.name, "visible": e.visible.yes(0.), "passes": passes.collect::<Value>() })
    });
    let instance: Map<String, Value> = l
        .instance
        .iter()
        .map(|(k, s)| (k.clone(), s.value().clone()))
        .collect();
    json!({
        "id": l.id,
        "name": l.name,
        "values": values,
        "parent": l.parent,
        "timelines": timelines,
        "frames": frames,
        "effects": effects.collect::<Value>(),
        "moves": l.poses,
        "instance": instance,
    })
}

/// The animations of an object, each at the place of its clock.
pub fn timelines(o: &Value, out: &mut Vec<Option<Value>>) {
    match o {
        Value::Object(m) => {
            for (k, x) in m {
                if k == "animation" && x.is_object() {
                    let n = x["clock"].as_u64().unwrap_or(0) as usize;
                    if x["options"]["parent"].is_null() && n < 100_000 {
                        if out.len() <= n {
                            out.resize(n + 1, None);
                        }
                        out[n] = Some(timeline(x));
                    }
                } else {
                    timelines(x, out);
                }
            }
        }
        Value::Array(a) => a.iter().for_each(|x| timelines(x, out)),
        _ => {}
    }
}
