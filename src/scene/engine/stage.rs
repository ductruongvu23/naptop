//! A wallpaper made in Naptop while it plays: its layers in the form that drawing needs, its reactions
//! and its script.

use super::*;
use crate::scene::layer::Particles;
use crate::scene::native::{self, Date, Design, Moment, Reaction, Stand, choices, color};
use crate::scene::particle::{Kind, System};
use crate::scene::value::number;
use crate::text::Lang;
use regex::Regex;
use std::sync::LazyLock;

/// Units from the top to the bottom, on every display.
const HIGH: f32 = 1000.;
/// How the shader of a layer is called that its author wrote: this, a sign for what is in the file, and
/// the name of the file.
pub(super) const OWN: &str = "own:";
/// What the script is called where Naptop looks for the wrong line.
const SCRIPT: &str = "script.js";

/// Scripts of web pages mark their functions like this. It would stop the script engine here.
static EXPORT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^([ \t]*)export[ \t]+((?:async|function|const|let|var|class)\b)")
        .expect("a rule that never changes")
});

pub(super) struct Stage {
    lang: Lang,
    /// A video for the back, picked by the person.
    back: Option<String>,
    /// It lies on top of another wallpaper, and `back` is that one.
    over: bool,
    /// From the back to the front.
    parts: Vec<Part>,
    /// The number of the next layer. Old ones are not used again, pictures are remembered by them.
    next: i64,
    script: Option<Running>,
    song: Song,
}

struct Part {
    id: i64,
    name: String,
    values: Map<String, Value>,
    kind: String,
    react: Vec<Reaction>,
}

struct Running {
    script: Script,
    /// The name of its file, and what was in it.
    file: String,
    text: String,
}

impl Part {
    fn number(&self, key: &str) -> f32 {
        number(self.values.get(key).unwrap_or(&Value::Null), 0.).clamp(-1e5, 1e5)
    }

    fn text(&self, key: &str) -> &str {
        self.values.get(key).and_then(Value::as_str).unwrap_or("")
    }

    fn yes(&self, key: &str) -> bool {
        self.values.get(key) == Some(&Value::Bool(true))
    }

    /// What makes a layer another one, so that it cannot just take over new numbers.
    fn same(&self, other: &Part) -> bool {
        let known = |p: &Part| {
            let file = match &*p.kind {
                // A changed shader is tried first.
                "shader" => "",
                "particles" => p.text("kind"),
                _ => p.text("file"),
            };
            (p.name.clone(), p.kind.clone(), file.to_string())
        };
        known(self) == known(other)
    }

    /// What drawing has to know about it at this moment.
    fn tell(&self, own: &Stage, now: &Moment, (day, date): (f64, &Date), wide: f32) -> Told {
        let mut all: Told = Vec::with_capacity(14);
        let mut put = |key, value: Value| all.push((key, value));
        let s = Stand::new(&self.values, &self.react, now);
        let (x, y) = (s.x / 100. * wide, (1. - s.y / 100.) * HIGH);
        put("visible", json!(self.yes("visible")));
        put("origin", json!(format!("{x} {y} 0")));
        put("angles", json!(format!("0 0 {}", -s.rotation.to_radians())));
        put("alpha", json!(s.opacity));
        if let Some([r, g, b]) = color(self.text("color")) {
            put("color", json!(format!("{r} {g} {b}")));
        }
        let size = self.number("size").max(0.) / 100.;
        if self.kind == "particles" {
            put("material.size", json!(size * s.grown));
            return all;
        }
        put("scale", json!(format!("{0} {0} 1", s.grown)));
        let [w, h] = match &*self.kind {
            "dial" | "ring" => [size * HIGH; 2],
            _ => [self.number("width").max(0.) / 100. * wide, size * HIGH],
        };
        let words = match &*self.kind {
            "clock" => Some(native::clock(
                day,
                self.text("format") == "12",
                self.yes("seconds"),
            )),
            "date" => Some(native::date(self.text("format"), date, own.lang)),
            "text" => Some(self.text("text").into()),
            "song" => Some(match (&*own.song.title, &*own.song.artist) {
                (title, "") => title.into(),
                (title, artist) => format!("{title} – {artist}"),
            }),
            _ => None,
        };
        if let Some(words) = words {
            put("text", json!(words));
            put("font", json!(self.text("font")));
            put("pointsize", json!(h * 72. / 300.));
            if self.kind == "song" {
                // The names of videos are often longer than there is room on both sides of its middle.
                let x = self.number("x") / 100.;
                let room = (2. * x.min(1. - x)).clamp(0.2, 0.9) * wide;
                put("limitwidth", json!(true));
                put("maxwidth", json!(room));
                put("limitrows", json!(true));
                put("maxrows", json!(1));
                put("limituseellipsis", json!(true));
            }
            return all;
        }
        put("size", json!(format!("{w} {h}")));
        let turned = s.rotation.rem_euclid(90.) > 1e-3;
        put("material.turned", json!(u8::from(turned)));
        match &*self.kind {
            "color" => {
                let first = self.text("color");
                let second = color(self.text("color2")).or_else(|| color(first));
                let [r, g, b] = second.unwrap_or_default();
                put("material.color2", json!(format!("{r} {g} {b}")));
                // As in web pages: the corners have the plain colours, whatever the angle is.
                let (sin, cos) = self.number("angle").to_radians().sin_cos();
                let long = (w * sin).abs() + (h * cos).abs();
                let way = [w * sin, h * cos].map(|x| x / long.max(1e-3));
                put("material.way", json!(format!("{} {}", way[0], way[1])));
            }
            "bars" => {
                let count = self.number("count").round().clamp(1., 128.);
                put("material.count", json!(count));
                put("material.steps", json!(count));
            }
            "ring" => {
                let count = self.number("count").round().clamp(3., 240.);
                put("material.count", json!(count));
                put("material.steps", json!((count / 2.).floor() + 1.));
                let height = self.number("height").clamp(1., 95.);
                put("material.height", json!(height));
            }
            "dial" => {
                let marks = match self.text("marks") {
                    "none" => 0,
                    "quarters" => 4,
                    "hours" => 12,
                    _ => 60,
                };
                put("material.marks", json!(marks));
                let s = f64::from(native::seconds(day));
                // Without a hand for seconds there is something new to draw only once in a minute.
                let (s, last) = match self.yes("seconds") {
                    true => (s, (s % 60.) / 60.),
                    false => (s - s % 60., -1.),
                };
                let (hour, minute) = (s / 43200. % 1., s / 3600. % 1.);
                put("material.hands", json!(format!("{hour} {minute} {last}")));
            }
            _ => {}
        }
        all
    }
}

/// Values for `Layer::put`.
type Told = Vec<(&'static str, Value)>;

/// The files of a kind of particles, for a wallpaper that is this wide. They are for the most
/// particles that there can be. A size is twice as large as what one sees, as in Wallpaper Engine.
fn swarm(kind: &str, wide: f32) -> Vec<(&'static str, Value)> {
    let (w, h) = (wide / 2., HIGH / 2.);
    let many = |count: f32, life: f32| count * wide / 1778. / life;
    // Falls from above the screen until it is below it, a little to the side as well.
    let falling = |count: f32, life: f32, speed: [f32; 2], side: [f32; 2], more: Value| {
        let mut starts = vec![
            json!({ "name": "lifetimerandom", "min": life, "max": life }),
            json!({ "name": "velocityrandom", "min": format!("{} {} 0", side[0], -speed[1]),
                "max": format!("{} {} 0", side[1], -speed[0]) }),
        ];
        starts.extend(list(&more["starts"]).iter().cloned());
        json!({ "maxcount": count * wide / 1778. * 1.2, "starttime": life.min(20.),
            "emitter": [{ "name": "boxrandom", "rate": many(count, life), "distancemin": "0 0 0",
                "origin": format!("{} {} 0", -(side[0] + side[1]) * life / 4., h + 40.),
                "distancemax": format!("{} 0 0", w + 60. + side[0].abs().max(side[1].abs()) * life / 4.) }],
            "initializer": starts, "renderer": more["renderer"],
            "operator": [{ "name": "movement" }, more["swing"]] })
    };
    // Lives somewhere on the screen, comes and goes slowly.
    // How far the light of one swings is a throw between the two, so 1 is about the middle of them.
    let floating = |count: f32, life: [f32; 2], starts: Value, changes: Value| {
        let mut all = vec![json!({ "name": "lifetimerandom", "min": life[0], "max": life[1] })];
        all.extend(list(&starts).iter().cloned());
        json!({ "maxcount": count * wide / 1778. * 1.3, "starttime": life[1].min(20.),
            "emitter": [{ "name": "boxrandom", "rate": many(count, (life[0] + life[1]) / 2.),
                "distancemin": "0 0 0", "distancemax": format!("{w} {h} 0") }],
            "initializer": all, "operator": changes })
    };
    match kind {
        "rain" => vec![(
            "rain",
            falling(
                1000.,
                0.8,
                [1450., 2000.],
                [-190., -140.],
                json!({ "starts": [{ "name": "sizerandom", "min": 2.8, "max": 5.2 },
                        { "name": "alpharandom", "min": 0.15, "max": 0.6 }],
                    "renderer": [{ "name": "spritetrail", "length": 0.03, "minlength": 10, "maxlength": 90 }] }),
            ),
        )],
        "stars" => vec![(
            "stars",
            floating(
                900.,
                [8., 20.],
                json!([{ "name": "sizerandom", "min": 8, "max": 30, "exponent": 2.5 },
                    { "name": "alpharandom", "min": 0.4, "max": 1 }]),
                json!([{ "name": "alphafade", "fadeintime": 0.3, "fadeouttime": 0.7 },
                    { "name": "oscillatealpha", "frequencymin": 0.5, "frequencymax": 3,
                      "scalemin": 0.45, "scalemax": 1.55 }]),
            ),
        )],
        "fireflies" => vec![(
            "fireflies",
            floating(
                110.,
                [6., 14.],
                json!([{ "name": "sizerandom", "min": 28, "max": 88, "exponent": 1.5 },
                    { "name": "velocityrandom", "min": "-25 -25 0", "max": "25 25 0" }]),
                json!([{ "name": "movement", "drag": 0.5 },
                    { "name": "turbulence", "speedmin": 15, "speedmax": 60, "scale": 0.004 },
                    { "name": "alphafade", "fadeintime": 0.25, "fadeouttime": 0.75 },
                    { "name": "oscillatealpha", "frequencymin": 1, "frequencymax": 3.5,
                      "scalemin": 0.15, "scalemax": 1.85 }]),
            ),
        )],
        // Snow: small and slow far away, large and fast in front.
        _ => {
            let depth = |count, speed: f32, size: [f32; 2], alpha: [f32; 2]| {
                let more = json!({ "starts": [
                        { "name": "sizerandom", "min": size[0], "max": size[1] },
                        { "name": "alpharandom", "min": alpha[0], "max": alpha[1] }],
                    "swing": { "name": "oscillateposition", "frequencymin": 0.3, "frequencymax": 1.2,
                        "scalemin": 6, "scalemax": 30, "mask": "1 0 0" } });
                let life = (HIGH + 80.) / speed;
                falling(count, life, [speed, speed * 1.3], [-12., 12.], more)
            };
            let mut far = depth(420., 58., [8., 14.], [0.35, 0.7]);
            far["children"] = json!([{ "name": "middle" }, { "name": "near" }]);
            vec![
                ("snow", far),
                ("middle", depth(210., 85., [14., 24.], [0.5, 0.95])),
                ("near", depth(50., 150., [30., 56.], [0.3, 0.6])),
            ]
        }
    }
}

fn particles(kind: &str, wide: f32, id: i64) -> Option<Particles> {
    let files = swarm(kind, wide);
    let open = |name: &str| Some(files.iter().find(|f| f.0 == name)?.1.clone());
    let mut kinds = Vec::new();
    let top = Kind::read(files.first()?.0, &open, &mut kinds, &mut Vec::new(), 0)?;
    let (look, blend) = match kind {
        "rain" => (1, Blend::Alpha),
        "stars" | "fireflies" => (2, Blend::Light),
        _ => (0, Blend::Alpha),
    };
    let material = |_: &Rc<Kind>| {
        let mut m = Material::new("naptop_flake", blend);
        m.switches.insert("KIND".into(), look);
        Some(m)
    };
    Some(Particles {
        materials: kinds.iter().map(material).collect(),
        system: System::new(&top, id as u32),
    })
}

/// Shows its script what the layers are.
fn introduce(parts: &[Part]) -> Value {
    let about = |p: &Part| {
        let mut values = p.values.clone();
        values.insert("name".into(), json!(p.name));
        values.insert("type".into(), json!(p.kind));
        let choices: Map<String, Value> = p
            .values
            .keys()
            .filter_map(|k| {
                let all = choices(&p.kind, k);
                (!all.is_empty()).then(|| (k.clone(), json!(all)))
            })
            .collect();
        json!({ "name": p.name, "values": values, "choices": choices })
    };
    parts.iter().map(about).collect()
}

/// The values for a script at this moment, and the sound of both sides in 64 steps.
fn moment(now: &Moment, (day, date): (f64, &Date), time: f64, down: bool) -> Value {
    let s = native::seconds(day);
    let [bass, mid, treble, volume, x, y, ..] = now.all;
    json!({
        "audio": { "bass": bass, "mid": mid, "treble": treble, "volume": volume },
        "mouse": { "x": x, "y": y, "down": down },
        "time": { "hour": s / 3600, "minute": s / 60 % 60, "second": s % 60, "day": date.day,
            "month": date.month, "year": date.year, "weekday": date.weekday, "passed": time },
    })
}

fn about_song(s: &Song) -> Value {
    let state = match s.state {
        Playback::Stopped => "stopped",
        Playback::Playing => "playing",
        Playback::Paused => "paused",
    };
    json!({ "title": s.title, "artist": s.artist, "album": s.album, "state": state })
}

impl Running {
    /// Starts a script and lets it work once, on values that are thrown away.
    fn start(
        file: &str,
        text: &str,
        parts: &[Part],
        song: &Song,
        now: &Value,
    ) -> std::result::Result<Running, Mistake> {
        let script = Script::new(include_str!("../native.js"))?;
        script.call("layers", &introduce(parts), None)?;
        script.call("song", &about_song(song), None)?;
        script.run(&EXPORT.replace_all(text, "$1$2"), SCRIPT)?;
        // Finds it as a function and as a constant.
        let take = "host.take(typeof update === 'function' ? update : null)";
        script.run(take, "take.js")?;
        script.call("tick", now, Some(&[0.; 64]))?;
        script.call("layers", &introduce(parts), None)?;
        Ok(Running {
            script,
            file: file.into(),
            text: text.into(),
        })
    }
}

impl Stage {
    pub(super) fn new(lang: Lang, back: Option<String>, over: bool) -> Stage {
        Stage {
            lang,
            back,
            over,
            parts: Vec::new(),
            next: 1,
            script: None,
            song: Song::default(),
        }
    }

    pub(super) fn is_over(&self) -> bool {
        self.over
    }

    pub(super) fn song(&mut self, song: &Song) {
        self.song = Song {
            cover: Vec::new(),
            ..song.clone()
        };
        if let Some(r) = &self.script {
            // It only takes over values.
            let _ = r.script.call("song", &about_song(song), None);
        }
    }

    /// Lets the video of the person take the place of what covers the back. The wallpaper below layers
    /// on top comes last instead: it goes where they left something free, and no shader sees it.
    fn put_back(&self, design: &mut Design) {
        let Some(path) = &self.back else { return };
        let json = json!({ "type": "video", "file": path });
        let behind = |l: &native::Layer| matches!(l.kind(), "video" | "picture" | "color");
        match design.layers.first_mut() {
            _ if self.over => design.layers.push(native::Layer::new(BACK, json)),
            Some(l) if behind(l) => *l = native::Layer::new(&l.name, json),
            _ => design.layers.insert(0, native::Layer::new(BACK, json)),
        }
    }
}

impl Scene {
    /// Starts a wallpaper made in Naptop.
    pub(super) fn open_own(&mut self, start: &Start) -> Result<()> {
        let text = self.files.text(native::FILE);
        let text = text.ok_or_else(|| broken("the file is not a text"))?;
        let (w, h) = (start.display.0.max(1), start.display.1.max(1));
        self.canvas = [HIGH * w as f32 / h as f32, HIGH];
        self.look();
        self.own = Some(Stage::new(start.lang, start.back.clone(), start.over));
        if self.design(&text) {
            return Ok(());
        }
        let why = self.notes.all().first().map(|t| match t.line {
            0 => t.text.clone(),
            line => format!("line {line}: {}", t.text),
        });
        Err(broken(&why.unwrap_or_default()))
    }

    /// Takes over what is in `naptop.json` now, and the scripts and shaders that it names. Where
    /// something is wrong, what was there before goes on. False when that is all of it.
    pub fn design(&mut self, text: &str) -> bool {
        let Some(mut own) = self.own.take() else {
            return false;
        };
        self.notes.clear();
        let design = Design::read(text);
        if let Err(t) = &design {
            self.notes.push(t.clone());
        }
        let done = design.map(|mut design| {
            own.put_back(&mut design);
            self.take_over(&mut own, &design);
        });
        self.own = Some(own);
        done.is_ok()
    }

    fn take_over(&mut self, own: &mut Stage, design: &Design) {
        let mut old = std::mem::take(&mut own.parts);
        for l in &design.layers {
            let mut part = Part {
                id: own.next,
                name: l.name.clone(),
                values: l.values(),
                kind: l.kind().into(),
                react: l.reactions(),
            };
            match old.iter().position(|p| p.same(&part)) {
                Some(i) => part.id = old.remove(i).id,
                None => {
                    own.next += 1;
                    let layer = self.own_layer(&part, own.over && part.name == BACK);
                    self.layers.push(layer);
                }
            }
            if part.kind == "shader" {
                self.try_shader(&part);
            }
            own.parts.push(part);
        }
        for p in &old {
            let key = format!("${}", p.id);
            self.user.remove(&key);
            let gone = |n: &Name| matches!(n, Name::Picked(k, _) if **k == *key);
            self.pictures.borrow_mut().retain(|n, _| !gone(n));
            self.studio.forget_layer(p.id);
        }
        let place = |id| own.parts.iter().position(|p| p.id == id);
        self.layers.retain(|l| place(l.id).is_some());
        self.layers.sort_by_key(|l| place(l.id));
        self.sort_out();
        self.try_script(own, design.script.as_deref());

        let mut wants = self.wants.get();
        for (cause, _, _) in own.parts.iter().flat_map(|p| &p.react) {
            wants.sound |= *cause < 4;
            wants.mouse |= matches!(cause, 4 | 5);
        }
        wants.song |= own.parts.iter().any(|p| p.kind == "song");
        if let Some(r) = &own.script {
            wants.sound |= r.text.contains("audio");
            wants.mouse |= r.text.contains("mouse");
            wants.song |= r.text.contains("song");
        }
        // shortcut: what a layer listened to that is gone is still measured until the next start, add up
        // what the shaders want when a wallpaper is not made anew after it was edited
        self.wants.set(wants);
    }

    /// A layer that does not know its place and its colours yet. `under` all the others or on them.
    fn own_layer(&mut self, p: &Part, under: bool) -> Layer {
        let mut l = Layer::default();
        l.id = p.id;
        l.name.clone_from(&p.name);
        let blend = if under { Blend::Under } else { Blend::Alpha };
        let material = |name: &str| Some(Material::new(name, blend));
        match &*p.kind {
            "particles" => l.particles = particles(p.text("kind"), self.canvas[0], p.id),
            "clock" | "date" | "text" | "song" => {
                l.is_text = true;
                l.material = material("naptop_text");
            }
            "video" | "picture" => {
                l.material = material("naptop_picture");
                let key = format!("${}", p.id);
                if let Some(m) = &mut l.material {
                    m.pictures = vec![Some(Name::Picked(key.as_str().into(), None))];
                }
                self.user.insert(key, json!(p.text("file")));
            }
            // `try_shader` gives it one.
            "shader" => {}
            kind => l.material = material(&format!("naptop_{kind}")),
        }
        l
    }

    /// Gives a layer the shader that is in its file now, if that one works.
    fn try_shader(&mut self, p: &Part) {
        let file = p.text("file");
        if file.is_empty() {
            return;
        }
        let Some(text) = self.files.text(file) else {
            return self.notes.add(file, "missing");
        };
        let name = format!("{OWN}{:x}:{file}", crate::scene::gpu::hash(&text));
        let mut m = Material::new(&name, Blend::Alpha);
        m.pictures = vec![Some(Name::Buffer("_rt_FullFrameBuffer".into()))];
        let Some(i) = self.layers.iter().position(|l| l.id == p.id) else {
            return;
        };
        let same = |old: &Material| old.shader == m.shader;
        let known = self.layers[i].material.as_ref().is_some_and(same);
        if !known && self.build(&m.shader, &m.switches, 1).is_some() {
            self.layers[i].material = Some(m);
        }
    }

    /// Starts the script that is in the file now, if that one works.
    fn try_script(&mut self, own: &mut Stage, file: Option<&str>) {
        let Some(file) = file else {
            own.script = None;
            return;
        };
        let Some(text) = self.files.text(file) else {
            own.script = None;
            return self.notes.add(file, "missing");
        };
        if let Some(r) = own.script.as_ref().filter(|r| r.text == text) {
            // It only takes over values.
            let _ = r.script.call("layers", &introduce(&own.parts), None);
            return;
        }
        let now = Moment::new(&self.levels, self.mouse, self.own_day.0);
        let now = moment(&now, (self.own_day.0, &self.own_day.1), self.time, false);
        match Running::start(file, &text, &own.parts, &own.song, &now) {
            Ok(r) => own.script = Some(r),
            Err(m) => self.blame(file, m),
        }
    }

    fn blame(&self, file: &str, m: Mistake) {
        self.notes.push(Trouble {
            file: file.into(),
            line: m.line,
            text: match m.endless {
                true => "this script took too long and was stopped".into(),
                false => m.text,
            },
        });
    }

    /// Moves the layers to where they are now.
    pub(super) fn act(&mut self, now: &Input) {
        let Some(mut own) = self.own.take() else {
            return;
        };
        self.own_day = (now.day, now.date);
        let day = (now.day, &now.date);
        let here = Moment::new(&self.levels, self.mouse, now.day);
        if let Some(r) = &own.script {
            let mut both = [0.; 64];
            for (i, x) in both.iter_mut().enumerate() {
                *x = (self.levels[i] + self.levels[64 + i]) / 2.;
            }
            let about = moment(&here, day, self.time, self.down);
            match r.script.call("tick", &about, Some(&both)) {
                Ok(changes) => {
                    for c in list(&changes) {
                        let part = own.parts.iter_mut().find(|p| c[0] == *p.name);
                        let value = part.and_then(|p| p.values.get_mut(c[1].as_str()?));
                        if let Some(v) = value {
                            v.clone_from(&c[2]);
                        }
                    }
                }
                Err(m) => {
                    let endless = m.endless;
                    self.blame(&r.file, m);
                    if endless {
                        own.script = None;
                    }
                }
            }
        }
        for p in &own.parts {
            let Some(&i) = self.places.get(&p.id) else {
                continue;
            };
            let l = &mut self.layers[i];
            for (path, value) in p.tell(&own, &here, day, self.canvas[0]) {
                l.put(path, value);
            }
            if let Some(all) = &mut l.particles {
                all.system.show(p.number("amount").clamp(0., 100.) / 100.);
                all.system.pace = p.number("speed").clamp(0., 1000.) / 50.;
            }
            l.world.set(None);
        }
        self.own = Some(own);
    }

    /// Where each layer of a wallpaper made in Naptop lies, in per cent of the screen: its middle, its
    /// width and height, and how far it is turned.
    pub fn boxes(&self) -> Vec<(String, [f32; 5])> {
        let own = self.own.iter().flat_map(|o| &o.parts);
        own.filter_map(|p| {
            let l = self.layer(p.id)?;
            let at = l.three("origin", self.time, 0.);
            let turn = -l.three("angles", self.time, 0.)[2].to_degrees();
            let size = match l.particles {
                Some(_) => self.canvas,
                None => {
                    let sh = self.shape(l)?;
                    let grown = l.three("scale", self.time, 1.);
                    [sh.size[0] * grown[0], sh.size[1] * grown[1]]
                }
            };
            let part = |x: f32, i: usize| x / self.canvas[i] * 100.;
            Some((
                p.name.clone(),
                [
                    part(at[0], 0),
                    100. - part(at[1], 1),
                    part(size[0], 0),
                    part(size[1], 1),
                    turn,
                ],
            ))
        })
        .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{at, bmp, load, pixel, start};
    use super::*;
    use crate::scene::native::{Template, template};
    use std::path::{Path, PathBuf};

    const WIDE: (u32, u32) = (320, 180);

    /// A folder with these files, the first of them `naptop.json`.
    fn folder(name: &str, files: &[(&str, &str)]) -> PathBuf {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-files");
        let folder = root.join("own").join(name);
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        for (name, text) in files {
            std::fs::write(folder.join(name), text).unwrap();
        }
        folder
    }

    fn open(folder: &Path, back: Option<&str>) -> (Scene, Rc<Target>) {
        let start = Start {
            main: native::FILE.into(),
            back: back.map(Into::into),
            ..start(WIDE, 1)
        };
        load(folder.into(), &start)
    }

    fn design(layers: Value) -> String {
        json!({ "naptop": 1, "layers": layers, "script": "script.js" }).to_string()
    }

    fn value(s: &Scene, name: &str, key: &str) -> Value {
        let own = s.own.as_ref().unwrap();
        let part = own.parts.iter().find(|p| p.name == name).unwrap();
        part.values[key].clone()
    }

    /// How green each pixel is, row by row.
    fn gray(s: &Scene, to: &Target) -> Vec<u8> {
        let all = s.gpu.read(&to.texture).unwrap();
        all.as_chunks::<4>().0.iter().map(|p| p[1]).collect()
    }

    #[test]
    fn the_templates_show_what_they_promise() {
        let play = |which, name| {
            let text = template(which, Lang::Vi).text();
            open(&folder(name, &[(native::FILE, &text)]), None)
        };

        // One colour, and nothing to do for the card after the first picture.
        let (mut s, to) = play(Template::Empty, "empty");
        assert!(s.frame(&at(0.), &to).unwrap());
        assert!(!s.frame(&at(1.), &to).unwrap());
        for (x, y) in [(0, 0), (160, 90), (319, 179)] {
            assert_eq!(pixel(&s, &to, x, y), [0x1B, 0x2A, 0x41]);
        }

        // A clock in the middle that changes when the minute does.
        let (mut s, to) = play(Template::ClockOnVideo, "clock");
        let mut now = at(0.);
        assert!(s.frame(&now, &to).unwrap());
        assert!(!s.frame(&at(1.), &to).unwrap());
        let first = gray(&s, &to);
        let lit = |y: std::ops::Range<usize>, x: std::ops::Range<usize>| {
            let row = |y: usize| first[y * 320..][x.clone()].iter().filter(|c| **c > 200);
            y.map(|y| row(y).count()).sum::<usize>()
        };
        assert!(lit(56..88, 100..220) > 60);
        assert_eq!((lit(0..50, 0..320), lit(110..180, 0..320)), (0, 0));
        now.day += 60. / 86400.;
        assert!(s.frame(&now, &to).unwrap());
        assert_ne!(gray(&s, &to), first);

        // Bars as high as the sound is loud.
        let (mut s, to) = play(Template::SoundWave, "bars");
        let mut levels = [0.; 128];
        let mut high = |level: f32| {
            levels.fill(level);
            let now = Input {
                levels: &levels,
                ..at(0.)
            };
            s.frame(&now, &to).unwrap();
            // Through the middle of a bar.
            let x = 64 + 192 * 21 / 96;
            let all = gray(&s, &to);
            (0..180).filter(|y| all[y * 320 + x] > 150).count() as i32
        };
        let (quiet, half, loud) = (high(0.), high(0.5), high(1.));
        assert!((1..6).contains(&quiet), "{quiet}");
        assert!((half - 37).abs() < 4, "{half}");
        assert!((loud - 72).abs() < 4, "{loud}");
        assert!(s.wants().sound && s.wants().song);

        // White dots that fall.
        let (mut s, to) = play(Template::Snow, "snow");
        s.frame(&at(0.), &to).unwrap();
        let first = gray(&s, &to);
        let white = first.iter().filter(|c| **c > 160).count();
        assert!((40..4000).contains(&white), "{white}");
        s.frame(&at(0.1), &to).unwrap();
        assert_ne!(gray(&s, &to), first);
    }

    #[test]
    fn a_turned_edge_has_no_steps() {
        let layers = json!([{ "name": "a", "type": "color", "color": "#FFFFFF",
            "width": 40, "size": 60, "rotation": 30 }]);
        let folder = folder("turned", &[(native::FILE, &design(layers))]);
        let (mut s, to) = open(&folder, None);
        s.frame(&at(0.), &to).unwrap();
        let all = gray(&s, &to);
        // On each line there is a grey pixel between black and white, on both sides.
        for y in 70..110 {
            let row = &all[y * 320..][..320];
            let from = row.iter().position(|c| *c > 0).unwrap();
            let to = row.iter().rposition(|c| *c > 0).unwrap();
            let soft = |i: usize| (1..255).contains(&row[i]);
            assert!(soft(from) || soft(from + 1), "{y}: {:?}", &row[from..][..4]);
            assert!(soft(to) || soft(to - 1), "{y}");
            assert_eq!(row[160], 255);
        }
    }

    #[test]
    fn scripts_move_layers_and_a_broken_one_changes_nothing() {
        let layers = json!([
            { "name": "a", "type": "color", "color": "#FF0000", "width": 20, "size": 20 },
            { "name": "gió", "type": "text", "text": "x" }]);
        let script = "let n = 0;\nexport function update() {\n  n += 1;\n  layer('a').x = 10 + n;\n\
            \x20 layer('a').color = mouse.x > 0 ? '#00FF00' : '#0000FF';\n\
            \x20 layer('gió').text = time.hour + ' ' + audio.bass + ' ' + song.title;\n}\n";
        let folder = folder(
            "script",
            &[
                (native::FILE, &design(layers.clone())),
                ("script.js", script),
            ],
        );
        let (mut s, to) = open(&folder, None);
        assert_eq!(s.troubles(), []);
        let w = s.wants();
        assert!(w.sound && w.mouse && w.song);
        s.song(&Song {
            title: "Một bài".into(),
            ..Default::default()
        });
        let mut now = at(0.);
        now.mouse = [0.9, 0.5];
        s.frame(&now, &to).unwrap();
        // The trial at the start did not count for the layers, only for its own number.
        assert_eq!(value(&s, "a", "x"), json!(12));
        assert_eq!(value(&s, "gió", "text"), "12 0.5 Một bài");
        assert_eq!(pixel(&s, &to, 38, 90), [0, 255, 0]);

        // A mistake on line 7: the old script goes on, and where it is wrong is known.
        let bad = "let n = 5;\n\n\nexport function update() {\n  layer('a').x = 80;\n\n  layer('b').x = 1;\n}\n";
        for (text, line, about) in [
            (bad, 7, "there is no layer \"b\""),
            ("let a = 1;\nlet = = 3;\n", 2, ""),
            (
                "function update() {\n  layer('a').size = 'x';\n}",
                2,
                "has to be a number",
            ),
            (
                "function update() {\n  layer('a').color = 'red';\n}",
                2,
                "a color like",
            ),
            (
                "function update() {\n  layer('a').wide = 1;\n}",
                2,
                "has no \"wide\"",
            ),
            (
                "function update() {\n\n  layer('a').name = 'b';\n}",
                3,
                "cannot change",
            ),
            ("function update() {\n  for (;;);\n}", 0, "took too long"),
        ] {
            std::fs::write(folder.join("script.js"), text).unwrap();
            assert!(s.design(&design(layers.clone())));
            let t = s.troubles();
            assert_eq!((t.len(), &*t[0].file), (1, "script.js"), "{t:?}");
            assert!(t[0].text.contains(about), "{t:?}");
            assert!(line == 0 || t[0].line == line, "{line} {t:?}");
            s.frame(&now, &to).unwrap();
        }
        assert_eq!(value(&s, "a", "x"), json!(19));

        // One that is right again takes over.
        let good = "const go = () => { layer('a').x = 80; };\nexport const update = go;\n";
        std::fs::write(folder.join("script.js"), good).unwrap();
        assert!(s.design(&design(layers)));
        assert_eq!(s.troubles(), []);
        s.frame(&now, &to).unwrap();
        assert_eq!(value(&s, "a", "x"), json!(80));
    }

    #[test]
    fn a_script_can_keep_a_layer_in_a_constant() {
        let a = json!({ "name": "a", "type": "color", "color": "#FF0000", "size": 20 });
        let script = "const a = layer('a');\nexport function update() {\n\
            \x20 a.color = '#00FF00';\n  a.size = 50;\n}\n";
        let text = design(json!([a]));
        let files = [(native::FILE, &*text), ("script.js", script)];
        let (mut s, to) = open(&folder("constant", &files), None);
        // It did the same in its trial, which must not hide that the layer is still red.
        s.frame(&at(0.), &to).unwrap();
        assert_eq!(s.troubles(), []);
        assert_eq!(value(&s, "a", "size"), json!(50));
        assert_eq!(pixel(&s, &to, 160, 90), [0, 255, 0]);
        // Also after a change in the app, for which it does not start again.
        let mut more = a.clone();
        more["x"] = json!(40);
        assert!(s.design(&design(json!([more, { "name": "b", "type": "dial" }]))));
        s.frame(&at(1.), &to).unwrap();
        assert_eq!(value(&s, "a", "x"), json!(40));
        assert_eq!(value(&s, "a", "size"), json!(50));
        // One that is gone is missed.
        assert!(s.design(&design(json!([{ "name": "b", "type": "dial" }]))));
        s.frame(&at(2.), &to).unwrap();
        let t = s.troubles();
        assert_eq!((t.len(), t[0].line), (1, 3), "{t:?}");
        assert!(t[0].text.contains("there is no layer \"a\""), "{t:?}");
    }

    #[test]
    fn the_guides_name_everything_and_their_examples_work() {
        for (text, examples) in native::guides() {
            let known = |name: &str| {
                let there = [format!("`{name}`"), format!("\"{name}\"")];
                assert!(there.iter().any(|n| text.contains(n)), "{name} is missing");
            };
            for kind in native::KINDS {
                known(kind);
                for key in native::usual(kind).unwrap().keys() {
                    known(key);
                    native::choices(kind, key).iter().copied().for_each(known);
                }
            }
            native::CAUSES.into_iter().for_each(known);
            native::CHANGES.into_iter().for_each(known);

            let of = |kind| examples.iter().filter(move |e| e.0 == kind).map(|e| e.1);
            let json = || of("json").map(|e| serde_json::from_str::<Value>(e).unwrap());
            let base = json().find(|v| v["naptop"] == 1).unwrap();
            // What the layers say and how it looks after a while, with the mouse near a corner.
            let run = |more: Option<Value>, script: &str, shader: &str| {
                let mut all = base.clone();
                all["layers"].as_array_mut().unwrap().extend(more);
                let all = all.to_string();
                let files = [
                    (native::FILE, &*all),
                    ("script.js", script),
                    ("my.hlsl", shader),
                ];
                let (mut s, to) = open(&folder("guide", &files), None);
                for i in 0..9 {
                    let mouse = [0.9, 0.2];
                    let now = at(f64::from(i));
                    s.frame(&Input { mouse, ..now }, &to).unwrap();
                }
                assert_eq!(s.troubles(), [], "{script}{shader}");
                let values = s.own.as_ref().unwrap().parts.iter();
                let values: Vec<_> = values.map(|p| p.values.clone()).collect();
                (values, gray(&s, &to))
            };
            let still = "export function update() {}";
            let (values, picture) = run(None, still, "");
            let mut count = [0; 3];
            for layer in json().filter(|v| v["type"].is_string() && v["name"].is_string()) {
                assert_ne!(run(Some(layer), still, "").1, picture);
                count[0] += 1;
            }
            for script in of("js") {
                assert_ne!(run(None, script, "").0, values, "{script}");
                count[1] += 1;
            }
            for shader in of("hlsl") {
                let layer = json!({ "name": "s", "type": "shader", "file": "my.hlsl" });
                assert_ne!(run(Some(layer), still, shader).1, picture, "{shader}");
                count[2] += 1;
            }
            assert_eq!(count, [1, 4, 3]);
        }
    }

    #[test]
    fn shaders_see_what_is_below_and_a_broken_one_changes_nothing() {
        let layers = json!([
            { "name": "a", "type": "color", "color": "#FF0000", "width": 50, "x": 25 },
            { "name": "s", "type": "shader", "file": "my.hlsl", "width": 50, "size": 50 }]);
        let text = design(layers);
        // Swaps red and blue, on the left half of the screen there is red below it.
        let good = "float4 color(float2 uv) {\n  float4 c = below(uv);\n\
            \x20 return float4(uv.y < 0.5 ? 0 : 1, sound[0], c.r, uv.x < 0.9);\n}\n";
        let files = [(native::FILE, &*text), ("my.hlsl", good), ("script.js", "")];
        let folder = folder("shader", &files);
        let (mut s, to) = open(&folder, None);
        assert_eq!(s.troubles(), []);
        assert!(s.wants().sound && !s.wants().mouse);
        s.frame(&at(0.), &to).unwrap();
        let check = |s: &Scene| {
            assert_eq!(pixel(s, &to, 100, 60), [0, 128, 255]);
            assert_eq!(pixel(s, &to, 200, 60), [0, 128, 0]);
            assert_eq!(pixel(s, &to, 200, 120), [255, 128, 0]);
            assert_eq!(pixel(s, &to, 238, 90), [0, 0, 0]);
            assert_eq!(pixel(s, &to, 60, 60), [255, 0, 0]);
        };
        check(&s);
        for (bad, line, about) in [
            (
                "float4 color(float2 uv) {\n  float4 c = 0;\n  c.x = missing;\n  return c;\n}",
                3,
                "missing",
            ),
            (
                "float4 colour(float2 uv) { return 1; }",
                0,
                "float4 color(float2 uv)",
            ),
        ] {
            std::fs::write(folder.join("my.hlsl"), bad).unwrap();
            assert!(s.design(&text));
            let t = s.troubles();
            assert_eq!(
                (t.len(), &*t[0].file, t[0].line),
                (1, "my.hlsl", line),
                "{t:?}"
            );
            assert!(t[0].text.contains(about), "{t:?}");
            s.frame(&at(1.), &to).unwrap();
            check(&s);
        }
        for (lang, over) in [Lang::Vi, Lang::En]
            .into_iter()
            .flat_map(|l| [(l, false), (l, true)])
        {
            std::fs::write(folder.join("my.hlsl"), native::sample_shader(lang, over)).unwrap();
            std::fs::write(folder.join("script.js"), native::sample_script(lang)).unwrap();
            assert!(s.design(&text));
            assert_eq!(s.troubles(), []);
        }
    }

    #[test]
    fn a_change_rebuilds_only_what_is_another_layer() {
        let first = json!([
            { "name": "a", "type": "color", "color": "#FF0000" },
            { "name": "b", "type": "clock" },
            { "name": "c", "type": "particles", "kind": "snow" }]);
        let folder = folder(
            "change",
            &[(native::FILE, &design(first)), ("script.js", "")],
        );
        let (mut s, to) = open(&folder, None);
        s.frame(&at(0.), &to).unwrap();
        let ids = |s: &Scene| {
            let parts = &s.own.as_ref().unwrap().parts;
            let ids = parts.iter().map(|p| (p.name.clone(), p.id));
            ids.collect::<HashMap<_, _>>()
        };
        let old = ids(&s);
        let second = json!([
            { "name": "b", "type": "clock", "x": 20, "size": 30 },
            { "name": "a", "type": "color", "color": "#00FF00" },
            { "name": "c", "type": "particles", "kind": "rain" }]);
        assert!(s.design(&design(second)));
        let new = ids(&s);
        assert_eq!((new["a"], new["b"]), (old["a"], old["b"]));
        assert_ne!(new["c"], old["c"]);
        s.frame(&at(0.1), &to).unwrap();
        // The clock is behind the colour now.
        assert_eq!(pixel(&s, &to, 64, 90), [0, 255, 0]);
        assert_eq!(s.layers.len(), 3);

        // What cannot be read changes nothing.
        assert!(!s.design("{ \"layers\": [ { ] }"));
        assert_eq!((s.troubles().len(), ids(&s)), (1, new));
        s.frame(&at(0.2), &to).unwrap();
        assert_eq!(pixel(&s, &to, 64, 90), [0, 255, 0]);
    }

    #[test]
    fn a_text_is_in_the_middle_of_its_box() {
        let layers = json!([{ "name": "a", "type": "text", "text": "H", "size": 50 }]);
        let text = json!({ "naptop": 1, "layers": layers }).to_string();
        let (mut s, to) = open(&folder("middle", &[(native::FILE, &text)]), None);
        s.frame(&at(0.), &to).unwrap();
        let all = gray(&s, &to);
        let ink = |y: &usize| all[y * 320..][..320].iter().any(|&g| g > 128);
        let rows: Vec<usize> = (0..180).filter(ink).collect();
        let middle = (rows[0] + rows[rows.len() - 1]) as f32 / 2.;
        assert!((middle - 90.).abs() < 9., "{middle}");
    }

    #[test]
    fn a_long_song_stays_on_the_screen() {
        let layers = json!([{ "name": "a", "type": "song" }, { "name": "b", "type": "song", "x": 75 },
            { "name": "c", "type": "song", "x": 0 }]);
        let text = json!({ "naptop": 1, "layers": layers }).to_string();
        let (mut s, to) = open(&folder("song", &[(native::FILE, &text)]), None);
        let mut wide = |title: String| {
            s.song(&Song {
                title,
                ..Default::default()
            });
            s.frame(&at(0.), &to).unwrap();
            [0, 1, 2].map(|i| s.boxes()[i].1[2])
        };
        let near = |found: [f32; 3], all: [f32; 3]| {
            let off = found.iter().zip(all).all(|(a, b)| (a - b).abs() < 4.);
            assert!(off, "{found:?} {all:?}");
        };
        near(wide("Một bài hát rất dài ".repeat(20)), [90., 50., 20.]);
        let short = wide("Ngắn".into());
        near(short, [short[0]; 3]);
        assert!(short[0] < 12., "{short:?}");
    }

    #[test]
    fn knows_where_its_layers_are() {
        let layers = json!([
            { "name": "a", "type": "color", "width": 30, "size": 20, "x": 40, "y": 70, "rotation": 15 },
            { "name": "b", "type": "dial", "size": 40,
              "react": [{ "to": "bass", "change": "size", "by": 100 }] },
            { "name": "c", "type": "text", "text": "" }]);
        let folder = folder(
            "boxes",
            &[(native::FILE, &design(layers)), ("script.js", "")],
        );
        let (mut s, to) = open(&folder, None);
        s.frame(&at(0.), &to).unwrap();
        let boxes = s.boxes();
        let near = |i: usize, name: &str, all: [f32; 5]| {
            let (n, found) = &boxes[i];
            assert_eq!(n, name);
            let off = found.iter().zip(all).all(|(a, b)| (a - b).abs() < 0.01);
            assert!(off, "{found:?} {all:?}");
        };
        near(0, "a", [40., 70., 30., 20., 15.]);
        // Half as large again at half the volume.
        near(1, "b", [50., 50., 60. * 180. / 320., 60., 0.]);
        assert_eq!(boxes.len(), 2);
    }

    #[test]
    fn a_picked_video_goes_to_the_back() {
        let with = |layers| Design::read(&design(layers)).unwrap();
        let own = Stage::new(Lang::Vi, Some("D:\\x.mp4".into()), false);
        let mut d =
            with(json!([{ "name": "a", "type": "color" }, { "name": "b", "type": "text" }]));
        own.put_back(&mut d);
        assert_eq!((d.layers.len(), d.layers[0].kind()), (2, "video"));
        assert_eq!(d.files(), ["D:\\x.mp4"]);
        let mut d = with(json!([{ "name": "b", "type": "text" }]));
        own.put_back(&mut d);
        assert_eq!((d.layers.len(), d.layers[0].kind()), (2, "video"));
        // On top of another wallpaper everything stays, whatever it is.
        let top = Stage::new(Lang::Vi, Some("D:\\x.mp4".into()), true);
        let mut d = with(json!([{ "name": "a", "type": "color" }]));
        top.put_back(&mut d);
        assert_eq!((d.layers.len(), d.layers[0].kind()), (2, "color"));
    }

    #[test]
    fn what_lies_behind_layers_on_top_shines_through() {
        let layers = json!([
            { "name": "a", "type": "color", "color": "#FF0000", "width": 25, "x": 12.5 },
            { "name": "b", "type": "color", "color": "#00FF00", "width": 50, "x": 25, "opacity": 50 },
            { "name": "c", "type": "particles", "kind": "stars" },
            { "name": "d", "type": "shader", "file": "same.hlsl", "size": 50, "y": 25 }]);
        // Shows again what is there: twice half a green is three quarters of it.
        let same = "float4 color(float2 uv) { return below(uv); }";
        let files = [
            (native::FILE, &*design(layers)),
            ("script.js", ""),
            ("same.hlsl", same),
        ];
        let folder = folder("over", &files);
        bmp(&folder.join("blue.bmp"), &[255, 0, 0, 255], 1, 1);
        for (smooth, back) in [
            (1, None),
            (4, None),
            (1, Some("blue.bmp")),
            (4, Some("blue.bmp")),
        ] {
            let start = Start {
                main: native::FILE.into(),
                over: true,
                back: back.map(Into::into),
                ..start(WIDE, smooth)
            };
            let (mut s, to) = load(folder.clone(), &start);
            s.frame(&at(0.), &to).unwrap();
            assert_eq!(s.troubles(), []);
            let all = s.gpu.read_with(&to.texture, |a| a).unwrap();
            let all = all.as_chunks::<4>().0;
            let mut stars = 0;
            for (i, [b, g, r, a]) in all.iter().enumerate() {
                let (x, upper) = (i % 320, i < 320 * 90);
                if x % 80 == 0 || i / 320 == 90 {
                    continue; // An edge can be half of each.
                }
                // How much of a pixel hides what is behind it: all of the red, half of the green alone.
                // The stars hide nothing, they only make it brighter.
                let hides: u8 = match (x / 80, upper) {
                    (0, _) => 255,
                    (1, true) => 191,
                    (1, false) => 128,
                    _ => 0,
                };
                let near = |a: u8, b: u8| a.abs_diff(b) < 3;
                let behind = if back.is_some() { 255 - hides } else { 0 };
                assert!(
                    near(*a, hides.max(behind.saturating_add(hides))),
                    "{x} {upper}: {a}"
                );
                assert!(*b >= behind.saturating_sub(2), "{x} {upper}: {b} is blue");
                if x / 80 == 1 {
                    // As dark as the pixel is thin. What is behind it is added to this.
                    assert!(*g >= hides - 2, "{x} {upper}: {g} is green");
                }
                stars += u32::from(hides == 0 && *r > 20);
            }
            assert!(stars > 20, "{stars}");
        }
    }
}
