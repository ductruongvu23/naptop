//! Particles: where each one is, how large and in which colour. Worked out on the processor.

use super::gpu::Vertex;
use super::math::{IDENTITY, Matrix, back, land, moved, multiply, placed, turn};
use super::value::{few, list, number, three};
use serde_json::Value;
use std::collections::VecDeque;
use std::f32::consts::{LN_2, PI, TAU};
use std::rc::Rc;

type V3 = [f32; 3];

/// Whatever a wallpaper asks for, one system never has more than this.
const MOST: usize = 20_000;
/// Points that a trail remembers.
const TRAIL: usize = 128;

#[derive(Clone, Default)]
pub struct Particle {
    pub at: V3,
    pub speed: V3,
    pub angle: V3,
    pub size: f32,
    pub color: V3,
    pub alpha: f32,
    pub age: f32,
    pub life: f32,
    /// Stays the same for its whole life: which frame it shows, how it swings and so on.
    pub luck: [f32; 4],
    spin: V3,
    /// Before the changes of this moment.
    first: (f32, V3, f32),
    /// Where it was, newest first, with the time since then.
    past: VecDeque<(V3, f32)>,
    number: u32,
}

/// What the wallpaper changes on a system from outside.
#[derive(Clone)]
pub struct Tuning {
    pub alpha: f32,
    pub size: f32,
    pub life: f32,
    pub rate: f32,
    pub speed: f32,
    pub count: f32,
    pub color: V3,
    pub points: Vec<(usize, V3)>,
}

impl Default for Tuning {
    fn default() -> Tuning {
        Tuning {
            alpha: 1.,
            size: 1.,
            life: 1.,
            rate: 1.,
            speed: 1.,
            count: 1.,
            color: [1.; 3],
            points: Vec::new(),
        }
    }
}

/// What happens around the particles at this moment.
pub struct Now<'a> {
    /// In the units of the scene.
    pub mouse: [f32; 2],
    pub levels: &'a [f32; 128],
    /// From the units of the layer to those of the scene.
    pub frame: Matrix,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Look {
    Sprite,
    /// A sprite stretched along its way.
    Streak {
        length: f32,
        most: f32,
        least: f32,
    },
    /// One ribbon through all particles.
    Rope {
        steps: usize,
    },
    /// A ribbon behind each particle, as long as it flies in this time.
    Trail {
        length: f32,
    },
}

struct Emitter {
    square: bool,
    rate: f32,
    at_once: f32,
    origin: V3,
    near: V3,
    far: V3,
    directions: V3,
    sign: V3,
    speed: [f32; 2],
    delay: f32,
    duration: f32,
    point: usize,
    one_per_picture: bool,
    bursts: Option<Bursts>,
    sound: Option<Sound>,
}

/// Makes an emitter send for a while, wait for a while and so on.
struct Bursts {
    length: [f32; 2],
    pause: [f32; 2],
    most: f32,
}

/// Where an emitter is in that. One without bursts sends for ever once it has begun.
#[derive(Clone, Default)]
struct Burst {
    waits: bool,
    until: f32,
    sent: f32,
}

/// Makes an emitter follow the music.
struct Sound {
    sides: [bool; 2],
    bands: [usize; 2],
    power: f32,
    limits: [f32; 2],
}

/// Picks something for a new particle.
enum Start {
    Life(Range),
    Size(Range),
    Alpha(Range),
    Color(V3, V3, f32),
    Hue {
        from: V3,
        to: V3,
    },
    Colors(Vec<V3>),
    Speed(V3, V3),
    Drift {
        speed: [f32; 2],
        phase: [f32; 2],
        scale: f32,
        offset: f32,
        pace: f32,
    },
    Angle(V3, V3),
    Spin(V3, V3),
    Offset(f32),
    Between {
        points: [usize; 2],
        row: Row,
        bend: f32,
        /// Both ends lie exactly on the points, or get no size.
        exact: bool,
        thin: bool,
    },
    Ring {
        point: usize,
        row: Row,
        bounds: [f32; 2],
        axis: V3,
        speed: [V3; 2],
    },
}

struct Range(f32, f32, f32);

/// Puts one particle after the other.
struct Row {
    count: f32,
    back: bool,
}

/// Changes a particle at every step.
enum Change {
    Move {
        gravity: V3,
        drag: f32,
    },
    Turn {
        force: V3,
        drag: f32,
    },
    Fade(f32, f32),
    Size(Ramp),
    Alpha(Ramp),
    Color {
        ramp: Ramp,
        from: V3,
        to: V3,
    },
    SwingSize(Swing),
    SwingAlpha(Swing),
    SwingPlace(Swing, V3),
    Pull {
        point: usize,
        origin: V3,
        force: f32,
        reach: f32,
    },
    Whirl {
        point: usize,
        axis: V3,
        offset: V3,
        speed: [f32; 2],
        reach: [f32; 2],
    },
    Blow {
        speed: [f32; 2],
        phase: [f32; 2],
        scale: f32,
        pace: f32,
        mask: V3,
    },
    Slow {
        point: usize,
        reach: [f32; 2],
        by: [f32; 2],
    },
    Limit(f32),
    Remap(Remap),
}

/// Goes from one value to another between two moments of a life.
struct Ramp {
    start: f32,
    end: f32,
    from: f32,
    to: f32,
}

/// The part of a life in which a change counts: from where to where it comes, and goes.
struct Blend([f32; 4]);

struct Swing {
    speed: [f32; 2],
    scale: [f32; 2],
    phase: [f32; 2],
}

/// Turns something about a particle into something else.
struct Remap {
    of_life: bool,
    /// Never beyond the ends of its range.
    ends: bool,
    input: [f32; 2],
    wave: Wave,
    scale: f32,
    from: V3,
    to: V3,
    output: Output,
    how: How,
}

enum Wave {
    None,
    Sine,
    Saw,
    Triangle,
    Square,
    Noise,
    /// Several layers of noise.
    Rough,
}

enum Output {
    Speed,
    Pace,
    Size,
    Alpha,
    Color,
}

enum How {
    Set,
    Times,
    Plus,
}

#[derive(Clone, Copy, PartialEq)]
enum When {
    Always,
    Follow,
    Birth,
    Death,
}

struct Child {
    kind: Rc<Kind>,
    when: When,
    /// Where it stands in its parent.
    place: Matrix,
    most: usize,
    chance: f32,
}

/// One particle file, read once.
pub struct Kind {
    pub material: String,
    pub look: Look,
    pub random_frame: bool,
    /// How often a moving picture runs through in one life.
    pub rounds: f32,
    /// Its place in the list that `read` fills.
    pub number: usize,
    /// Its particles live in the scene. They do not move, turn or grow with their layer.
    pub world: bool,
    /// What is nearer looks larger.
    pub deep: bool,
    most: usize,
    start: f32,
    emitters: Vec<Emitter>,
    starts: Vec<Start>,
    changes: Vec<(Change, Blend)>,
    points: Vec<(V3, bool)>,
    children: Vec<Child>,
}

fn pair(v: &Value, names: [&str; 2], usual: [f32; 2]) -> [f32; 2] {
    [
        number(&v[names[0]], usual[0]),
        number(&v[names[1]], usual[1]),
    ]
}

fn index(v: &Value) -> usize {
    v.as_u64().unwrap_or(0).min(7) as usize
}

impl Emitter {
    fn read(v: &Value) -> Option<Emitter> {
        let square = match v["name"].as_str()? {
            "boxrandom" => true,
            "sphererandom" => false,
            _ => return None,
        };
        let flags = v["flags"].as_u64().unwrap_or(0);
        let mode = v["audioprocessingmode"].as_u64().unwrap_or(0);
        let band = |k: &str, usual| (number(&v[k], usual) as usize).min(15);
        let limits = few(&v["audioprocessingbounds"]);
        Some(Emitter {
            square,
            rate: number(&v["rate"], 5.).max(0.),
            at_once: number(&v["instantaneous"], 0.),
            origin: three(&v["origin"], [0.; 3]),
            near: three(&v["distancemin"], [0.; 3]),
            far: three(&v["distancemax"], [256.; 3]),
            directions: three(&v["directions"], [1., 1., 0.]),
            sign: three(&v["sign"], [0.; 3]),
            speed: pair(v, ["speedmin", "speedmax"], [0., 0.]),
            delay: number(&v["delay"], 0.),
            duration: number(&v["duration"], 0.),
            point: index(&v["controlpoint"]),
            one_per_picture: flags & 2 != 0,
            bursts: (flags & 4 != 0).then(|| Bursts {
                length: pair(v, ["minperiodicduration", "maxperiodicduration"], [1.; 2]),
                pause: pair(v, ["minperiodicdelay", "maxperiodicdelay"], [1.; 2]),
                most: number(&v["maxtoemitperperiod"], f32::INFINITY),
            }),
            sound: (mode > 0).then(|| Sound {
                sides: [mode != 2, mode != 1],
                bands: [
                    band("audioprocessingfrequencystart", 0.),
                    band("audioprocessingfrequencyend", 15.),
                ],
                power: number(&v["audioprocessingexponent"], 1.),
                limits: if limits.n == 2 {
                    [limits.x[0], limits.x[1]]
                } else {
                    [0., 1.]
                },
            }),
        })
    }
}

impl Sound {
    fn strength(&self, levels: &[f32; 128]) -> f32 {
        let (from, to) = (self.bands[0] * 4, (self.bands[1] + 1) * 4);
        let side = |i: usize| levels[i * 64..][..64].get(from..to).unwrap_or(&[]).iter();
        let loudest = (0..2)
            .filter(|&i| self.sides[i])
            .flat_map(side)
            .fold(0f32, |a, &b| a.max(b));
        let [a, b] = self.limits;
        ((loudest - a) / (b - a).max(1e-3))
            .clamp(0., 1.)
            .powf(self.power)
    }
}

impl Row {
    fn read(v: &Value) -> Row {
        Row {
            count: number(&v["count"], 32.).max(1.),
            back: v["limitbehavior"] == "mirror",
        }
    }

    /// The place of a particle, from 0 to 1. The last one in a ring stands before the end.
    fn at(&self, number: u32, ring: bool) -> f32 {
        let number = number as f32;
        let t = match ring {
            true => number / self.count % 1.,
            false => number % self.count / (self.count - 1.).max(1.),
        };
        match self.back && (number / self.count) as u32 % 2 == 1 {
            true => 1. - t,
            false => t,
        }
    }
}

impl Start {
    fn read(v: &Value) -> Option<Start> {
        let range = |a, b| {
            Range(
                number(&v["min"], a),
                number(&v["max"], b),
                number(&v["exponent"], 1.),
            )
        };
        let both = |a, b| (three(&v["min"], a), three(&v["max"], b));
        let flags = v["flags"].as_u64().unwrap_or(0);
        Some(match v["name"].as_str()? {
            "lifetimerandom" => Start::Life(range(0., 1.)),
            "sizerandom" => Start::Size(range(0., 20.)),
            "alpharandom" => Start::Alpha(range(0.05, 1.)),
            "colorrandom" => {
                let (a, b) = both([0.; 3], [255.; 3]);
                Start::Color(a, b, number(&v["exponent"], 1.))
            }
            "hsvcolorrandom" => {
                let get = |k: [&str; 3], usual| [0, 1, 2].map(|i| number(&v[k[i]], usual));
                Start::Hue {
                    from: get(["huemin", "saturationmin", "valuemin"], 0.),
                    to: get(["huemax", "saturationmax", "valuemax"], 1.),
                }
            }
            "colorlist" => {
                let colors: Vec<V3> = list(&v["colors"])
                    .iter()
                    .map(|c| three(c, [1.; 3]))
                    .collect();
                if colors.is_empty() {
                    return None;
                }
                Start::Colors(colors)
            }
            "velocityrandom" => {
                let (a, b) = both([-32., -32., 0.], [32., 32., 0.]);
                Start::Speed(a, b)
            }
            "turbulentvelocityrandom" => Start::Drift {
                speed: pair(v, ["speedmin", "speedmax"], [100., 250.]),
                phase: pair(v, ["phasemin", "phasemax"], [0., 0.1]),
                scale: number(&v["scale"], 1.),
                offset: number(&v["offset"], 0.),
                pace: number(&v["timescale"], 1.),
            },
            "rotationrandom" => {
                let (a, b) = both([0.; 3], [0., 0., TAU]);
                Start::Angle(a, b)
            }
            "angularvelocityrandom" => {
                let (a, b) = both([0., 0., -5.], [0., 0., 5.]);
                Start::Spin(a, b)
            }
            "positionoffsetrandom" => Start::Offset(number(&v["distance"], 0.)),
            "mapsequencebetweencontrolpoints" => Start::Between {
                points: [
                    index(&v["controlpointstart"]),
                    v["controlpointend"].as_u64().unwrap_or(1).min(7) as usize,
                ],
                row: Row::read(v),
                bend: match flags & 8 {
                    0 => 0.,
                    _ => number(&v["arcamount"], 0.3),
                },
                exact: flags & 1 != 0,
                thin: flags & 4 != 0,
            },
            "mapsequencearoundcontrolpoint" => Start::Ring {
                point: index(&v["controlpoint"]),
                row: Row::read(v),
                bounds: match few(&v["bounds"]) {
                    b if b.n == 2 => [b.x[0], b.x[1]],
                    _ => [0., 1.],
                },
                axis: three(&v["axis"], [0., 0., 1.]),
                speed: [&v["speedmin"], &v["speedmax"]].map(|v| three(v, [0.; 3])),
            },
            _ => return None,
        })
    }
}

impl Blend {
    fn at(&self, t: f32) -> f32 {
        let [a, b, c, d] = self.0;
        let part = |from: f32, to: f32| match to > from {
            true => ((t - from) / (to - from)).clamp(0., 1.),
            false => f32::from(u8::from(t >= from)),
        };
        part(a, b) * (1. - part(c, d))
    }
}

impl Change {
    fn blended(v: &Value) -> Option<(Change, Blend)> {
        let [a, b] = pair(v, ["blendinstart", "blendinend"], [0.; 2]);
        let [c, d] = pair(v, ["blendoutstart", "blendoutend"], [1.; 2]);
        Some((Change::read(v)?, Blend([a, b, c, d])))
    }

    fn read(v: &Value) -> Option<Change> {
        let point = index(&v["controlpoint"]);
        let ramp = || Ramp {
            start: number(&v["starttime"], 0.),
            end: number(&v["endtime"], 1.),
            from: number(&v["startvalue"], 1.),
            to: number(&v["endvalue"], 0.),
        };
        let swing = |speed, scale| Swing {
            speed: pair(v, ["frequencymin", "frequencymax"], [0., speed]),
            scale: pair(v, ["scalemin", "scalemax"], scale),
            phase: pair(v, ["phasemin", "phasemax"], [0., TAU]),
        };
        Some(match v["name"].as_str()? {
            "movement" => Change::Move {
                gravity: three(&v["gravity"], [0.; 3]),
                drag: number(&v["drag"], 0.),
            },
            "angularmovement" => Change::Turn {
                force: three(&v["force"], [0.; 3]),
                drag: number(&v["drag"], 0.),
            },
            "alphafade" => Change::Fade(
                number(&v["fadeintime"], 0.5),
                number(&v["fadeouttime"], 0.5),
            ),
            "sizechange" => Change::Size(ramp()),
            "alphachange" => Change::Alpha(ramp()),
            "colorchange" => Change::Color {
                ramp: Ramp {
                    from: 0.,
                    to: 1.,
                    ..ramp()
                },
                from: three(&v["startvalue"], [1.; 3]),
                to: three(&v["endvalue"], [0.; 3]),
            },
            "oscillatesize" => Change::SwingSize(swing(10., [0.8, 1.2])),
            "oscillatealpha" => Change::SwingAlpha(swing(10., [0., 1.])),
            "oscillateposition" => {
                Change::SwingPlace(swing(5., [0., 1.]), three(&v["mask"], [1., 1., 0.]))
            }
            "controlpointattract" => Change::Pull {
                point,
                origin: three(&v["origin"], [0.; 3]),
                force: number(&v["scale"], 512.),
                reach: number(&v["threshold"], 512.),
            },
            "vortex" | "vortex_v2" => Change::Whirl {
                point,
                axis: three(&v["axis"], [0., 0., 1.]),
                offset: three(&v["offset"], [0.; 3]),
                speed: pair(v, ["speedinner", "speedouter"], [2500., 0.]),
                reach: pair(v, ["distanceinner", "distanceouter"], [500., 650.]),
            },
            "turbulence" => Change::Blow {
                speed: pair(v, ["speedmin", "speedmax"], [500., 1000.]),
                phase: pair(v, ["phasemin", "phasemax"], [0.; 2]),
                scale: number(&v["scale"], 0.01),
                pace: number(&v["timescale"], 1.),
                mask: three(&v["mask"], [1., 1., 0.]),
            },
            "reducemovementnearcontrolpoint" => Change::Slow {
                point,
                reach: pair(v, ["distanceinner", "distanceouter"], [0., 256.]),
                by: pair(v, ["reductioninner", "reductionouter"], [1., 0.]),
            },
            "capvelocity" => Change::Limit(number(&v["maxspeed"], 1000.)),
            "remapvalue" => Change::Remap(Remap::read(v)?),
            _ => return None,
        })
    }
}

impl Remap {
    fn read(v: &Value) -> Option<Remap> {
        let output = match v["output"].as_str()? {
            "velocity" => Output::Speed,
            "speed" => Output::Pace,
            "size" => Output::Size,
            "alpha" | "opacity" => Output::Alpha,
            "color" => Output::Color,
            _ => return None,
        };
        let input = v["input"].as_str().unwrap_or("");
        Some(Remap {
            of_life: !matches!(input, "particlesystemtime" | "runtime" | "time"),
            ends: v["flags"].as_u64().unwrap_or(1) & 1 != 0,
            input: pair(v, ["inputrangemin", "inputrangemax"], [0., 1.]),
            wave: match v["transformfunction"].as_str().unwrap_or("") {
                "sine" => Wave::Sine,
                "saw" => Wave::Saw,
                "triangle" => Wave::Triangle,
                "square" => Wave::Square,
                "simplexnoise" | "noise" => Wave::Noise,
                "fbmnoise" => Wave::Rough,
                _ => Wave::None,
            },
            scale: number(&v["transforminputscale"], 2.),
            from: three(&v["outputrangemin"], [0.; 3]),
            to: three(&v["outputrangemax"], [1.; 3]),
            output,
            how: match v["operation"].as_str().unwrap_or("multiply") {
                "remap" | "set" => How::Set,
                "add" => How::Plus,
                _ => How::Times,
            },
        })
    }

    fn apply(&self, p: &mut Particle, pace: &mut f32, time: f32, part: f32) {
        let x = if self.of_life { p.age / p.life } else { time };
        let [a, b] = self.input;
        let x = (x - a) / (b - a).max(1e-6);
        let x = if self.ends { x.clamp(0., 1.) } else { x };
        let turns = x * self.scale;
        let layer = |k: f32| noise([turns * k, p.luck[3] * 1000., k]) / k;
        let wide = |x: f32| (x * 1.6).clamp(-1., 1.) * 0.5 + 0.5;
        let t = match self.wave {
            Wave::None => x,
            Wave::Sine => 0.5 - 0.5 * (turns * PI).cos(),
            Wave::Saw => turns.rem_euclid(1.),
            Wave::Triangle => 1. - (turns.rem_euclid(1.) * 2. - 1.).abs(),
            Wave::Square => turns.rem_euclid(1.).round(),
            Wave::Noise => wide(layer(1.)),
            Wave::Rough => wide((layer(1.) + layer(2.) + layer(4.)) / 1.75),
        };
        let new = between(self.from, self.to, t);
        let put = |old: f32, new: f32| {
            let new = match self.how {
                How::Set => new,
                How::Times => old * new,
                How::Plus => old + new,
            };
            mix(old, new, part)
        };
        match self.output {
            Output::Speed => p.speed = [0, 1, 2].map(|i| put(p.speed[i], new[i])),
            // Drops on a window slow down and stop, they do not climb.
            Output::Pace => *pace = put(*pace, new[0]).max(0.),
            Output::Size => p.size = put(p.size, new[0]).max(0.),
            Output::Alpha => p.alpha = put(p.alpha, new[0]).clamp(0., 1.),
            Output::Color => p.color = [0, 1, 2].map(|i| put(p.color[i], new[i])),
        }
    }
}

impl Ramp {
    fn at(&self, t: f32) -> f32 {
        let x = (t - self.start) / (self.end - self.start).max(1e-3);
        self.from + (self.to - self.from) * x.clamp(0., 1.)
    }
}

impl Swing {
    fn speed(&self, p: &Particle) -> f32 {
        mix(self.speed[0], self.speed[1], p.luck[0])
    }

    fn far(&self, p: &Particle) -> f32 {
        mix(self.scale[0], self.scale[1], p.luck[1])
    }

    /// Swings between the least there is and the most that this particle reaches.
    fn factor(&self, p: &Particle) -> f32 {
        let phase = mix(self.phase[0], self.phase[1], p.luck[2]);
        let x = ((p.age + phase) * self.speed(p)).sin();
        mix(self.scale[0], self.far(p), x * 0.5 + 0.5)
    }

    /// How far it goes in the last `step` of a swing that began anywhere.
    fn way(&self, p: &Particle, step: f32) -> f32 {
        let at = |age: f32| (p.luck[2] * TAU + age * self.speed(p)).sin();
        self.far(p) * (at(p.age) - at(p.age - step))
    }
}

impl Kind {
    /// Reads a particle file and the files it names. `open` gives their content, `all` gets every one
    /// of them, `unknown` the names of what Naptop does not do.
    pub fn read(
        name: &str,
        open: &dyn Fn(&str) -> Option<Value>,
        all: &mut Vec<Rc<Kind>>,
        unknown: &mut Vec<String>,
        depth: usize,
    ) -> Option<Rc<Kind>> {
        let v = open(name)?;
        fn read<T>(v: &Value, to: fn(&Value) -> Option<T>, unknown: &mut Vec<String>) -> Vec<T> {
            let mut out = Vec::new();
            for x in list(v) {
                match to(x) {
                    Some(x) => out.push(x),
                    None => unknown.push(format!("particle {}", x["name"])),
                }
            }
            out
        }
        let r = &v["renderer"][0];
        let look = match r["name"].as_str().unwrap_or("sprite") {
            "spritetrail" => Look::Streak {
                length: number(&r["length"], 0.05),
                most: number(&r["maxlength"], 10.),
                least: number(&r["minlength"], 0.),
            },
            "rope" => Look::Rope {
                steps: (number(&r["subdivision"], 3.) as usize).clamp(1, 16),
            },
            "ropetrail" => Look::Trail {
                length: number(&r["length"], 0.5).clamp(0.01, 10.),
            },
            _ => Look::Sprite,
        };
        let mut children = Vec::new();
        for c in list(&v["children"]) {
            let when = match c["type"].as_str().unwrap_or("static") {
                "static" => When::Always,
                "eventfollow" => When::Follow,
                "eventspawn" => When::Birth,
                "eventdeath" => When::Death,
                _ => continue,
            };
            let Some(name) = c["name"].as_str().filter(|_| depth < 3) else {
                continue;
            };
            match Kind::read(name, open, all, unknown, depth + 1) {
                Some(kind) => children.push(Child {
                    kind,
                    when,
                    place: placed(
                        three(&c["origin"], [0.; 3]),
                        three(&c["angles"], [0.; 3]),
                        three(&c["scale"], [1.; 3]),
                    ),
                    most: number(&c["maxcount"], 20.).clamp(1., 256.) as usize,
                    chance: number(&c["probability"], 1.),
                }),
                None => unknown.push(format!("missing {name}")),
            }
        }
        let mut points = vec![([0.; 3], false); 8];
        for p in list(&v["controlpoint"]) {
            let follows = p["flags"].as_u64().unwrap_or(0) & 1 != 0 || p["locktopointer"] == true;
            points[index(&p["id"])] = (three(&p["offset"], [0.; 3]), follows);
        }
        let flags = v["flags"].as_u64().unwrap_or(0);
        let kind = Rc::new(Kind {
            material: v["material"].as_str().unwrap_or("").into(),
            look,
            random_frame: v["animationmode"] == "randomframe",
            rounds: number(&v["sequencemultiplier"], 1.),
            number: all.len(),
            world: flags & 1 != 0,
            deep: flags & 4 != 0,
            most: (number(&v["maxcount"], 100.).max(1.) as usize).min(MOST),
            start: number(&v["starttime"], 0.).clamp(0., 20.),
            emitters: read(&v["emitter"], Emitter::read, unknown),
            starts: read(&v["initializer"], Start::read, unknown),
            changes: read(&v["operator"], Change::blended, unknown),
            points,
            children,
        });
        all.push(kind.clone());
        Some(kind)
    }

    /// The children that run all the time.
    fn always(&self) -> impl Iterator<Item = &Child> {
        self.children.iter().filter(|c| c.when == When::Always)
    }

    /// From the units of a child at one of these particles to those of the scene.
    fn around(&self, c: &Child, at: V3, frame: &Matrix) -> Matrix {
        let there = multiply(&c.place, &moved(at[0], at[1], at[2]));
        if self.world {
            there
        } else {
            multiply(&there, frame)
        }
    }

    /// Whether a control point follows the mouse here or in a child.
    pub fn follows_mouse(&self) -> bool {
        self.points.iter().any(|p| p.1) || self.children.iter().any(|c| c.kind.follows_mouse())
    }

    pub fn follows_sound(&self) -> bool {
        self.emitters.iter().any(|e| e.sound.is_some())
            || self.children.iter().any(|c| c.kind.follows_sound())
    }
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn between(a: V3, b: V3, t: f32) -> V3 {
    [0, 1, 2].map(|i| mix(a[i], b[i], t))
}

fn plus(a: V3, b: V3) -> V3 {
    [0, 1, 2].map(|i| a[i] + b[i])
}

fn minus(a: V3, b: V3) -> V3 {
    [0, 1, 2].map(|i| a[i] - b[i])
}

fn times(a: V3, b: V3) -> V3 {
    [0, 1, 2].map(|i| a[i] * b[i])
}

fn dot(a: V3, b: V3) -> f32 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

/// Makes a way 1 long, or takes the other one if it leads nowhere.
fn unit(a: V3, or: V3) -> V3 {
    match length(a) {
        long if long > 1e-3 => a.map(|x| x / long),
        _ => or,
    }
}

/// Where the middle of a frame lies in the scene.
fn middle(frame: &Matrix) -> V3 {
    [frame[3][0], frame[3][1], frame[3][2]]
}

fn length(a: V3) -> f32 {
    a.iter().map(|x| x * x).sum::<f32>().sqrt()
}

fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// Smooth random numbers from -1 to 1 that depend only on the place.
fn noise(at: V3) -> f32 {
    let cell = at.map(f32::floor);
    let corner = |i: usize| {
        let c = [0, 1, 2].map(|k| cell[k] as i32 + (i >> k & 1) as i32);
        let h = c.iter().zip([0x8da6_b343u32, 0xd816_3841, 0xcb1a_b31f]);
        let mut h = h.fold(0u32, |h, (c, k)| h ^ (*c as u32).wrapping_mul(k));
        h = (h ^ h >> 15).wrapping_mul(0x2c1b_3c6d);
        h ^= h >> 12;
        // Points into one of 12 directions.
        let away = [0, 1, 2].map(|k| at[k] - c[k] as f32);
        let (u, v) = match h % 12 / 4 {
            0 => (away[0], away[1]),
            1 => (away[0], away[2]),
            _ => (away[1], away[2]),
        };
        (if h & 1 == 0 { u } else { -u }) + if h & 2 == 0 { v } else { -v }
    };
    let f = [0, 1, 2].map(|k| {
        let t = at[k] - cell[k];
        t * t * t * (t * (t * 6. - 15.) + 10.)
    });
    let line = |i| mix(corner(i), corner(i + 1), f[0]);
    let face = |i| mix(line(i), line(i + 2), f[1]);
    mix(face(0), face(4), f[2]).clamp(-1., 1.)
}

struct Dice(u32);

impl Dice {
    /// From 0 up to 1.
    fn roll(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / (1 << 24) as f32
    }

    fn between(&mut self, a: f32, b: f32) -> f32 {
        mix(a, b, self.roll())
    }

    fn within(&mut self, a: V3, b: V3) -> V3 {
        [0, 1, 2].map(|i| self.between(a[i], b[i]))
    }

    fn range(&mut self, r: &Range) -> f32 {
        mix(r.0, r.1, self.roll().powf(r.2))
    }
}

/// A child that runs for one particle of its parent.
struct Event {
    child: usize,
    of: u32,
    /// Where that one is, or was at its end.
    at: V3,
    system: System,
}

/// The living particles of one file, and those of its children.
pub struct System {
    pub kind: Rc<Kind>,
    pub list: Vec<Particle>,
    /// The part of them that is drawn, and how fast time goes for them. 1 except in wallpapers made in
    /// Naptop, where both can change at any moment.
    pub shown: f32,
    pub pace: f32,
    owed: Vec<f32>,
    bursts: Vec<Burst>,
    dice: Dice,
    /// Lets every system drift another way.
    seed: f32,
    time: f32,
    begun: bool,
    /// Children stop sending particles when the one they follow is gone.
    ended: bool,
    born: u32,
    always: Vec<System>,
    events: Vec<Event>,
}

impl System {
    pub fn new(kind: &Rc<Kind>, seed: u32) -> System {
        let mut dice = Dice(seed.wrapping_mul(0x9e37_79b9) | 1);
        let always = (kind.always())
            .map(|c| System::new(&c.kind, (dice.roll() * 1e6) as u32))
            .collect();
        System {
            owed: vec![0.; kind.emitters.len()],
            bursts: vec![Burst::default(); kind.emitters.len()],
            seed: dice.roll() * 1000.,
            kind: kind.clone(),
            list: Vec::new(),
            shown: 1.,
            pace: 1.,
            dice,
            time: 0.,
            begun: false,
            ended: false,
            born: 0,
            always,
            events: Vec::new(),
        }
    }

    /// The control points, in the units of the particles.
    fn points(&self, tuning: &Tuning, now: &Now, frame: &Matrix) -> [V3; 8] {
        let world = self.kind.world;
        let mouse = if world {
            IDENTITY
        } else {
            back(frame).unwrap_or(IDENTITY)
        };
        let mouse = land(&mouse, [now.mouse[0], now.mouse[1], 0.]);
        std::array::from_fn(|i| {
            let (offset, follows) = self.kind.points[i];
            let set = tuning.points.iter().find(|p| p.0 == i);
            let offset = set.map_or(offset, |p| p.1);
            match (follows, world) {
                (true, _) => plus(offset, [mouse[0], mouse[1], 0.]),
                (false, true) => plus(turn(frame, offset), middle(frame)),
                (false, false) => offset,
            }
        })
    }

    fn send(&mut self, i: usize, count: usize, tuning: &Tuning, points: &[V3; 8], frame: &Matrix) {
        for _ in 0..count.min(self.kind.most.saturating_sub(self.list.len())) {
            self.give_birth(i, tuning, points, frame);
        }
    }

    fn give_birth(&mut self, emitter: usize, tuning: &Tuning, points: &[V3; 8], frame: &Matrix) {
        let kind = self.kind.clone();
        let e = &kind.emitters[emitter];
        let dice = &mut self.dice;
        let mut p = Particle {
            luck: [0; 4].map(|_| dice.roll()),
            color: [1.; 3],
            size: 10.,
            alpha: 1.,
            life: 1.,
            number: self.born,
            ..Default::default()
        };
        self.born = self.born.wrapping_add(1);
        if e.square {
            let far = dice.within(e.near, e.far);
            p.at = far.map(|x| if dice.roll() < 0.5 { -x } else { x });
        } else {
            // Anywhere in a ball. How far out of its middle also says how far away.
            let mut way = [0.; 3];
            for _ in 0..20 {
                way = dice.within([-1.; 3], [1.; 3]);
                if (1e-2..=1.).contains(&length(way)) {
                    break;
                }
            }
            way = times(way, e.directions);
            let long = length(way).max(1e-4);
            way = way.map(|x| x / long);
            for (x, s) in way.iter_mut().zip(e.sign) {
                if s != 0. {
                    *x = x.abs() * s.signum();
                }
            }
            let far = mix(e.near[0], e.far[0], long);
            let speed = dice.between(e.speed[0], e.speed[1]);
            p.at = way.map(|x| x * far);
            p.speed = way.map(|x| x * speed);
        }
        if kind.world {
            p.at = turn(frame, p.at);
        }
        p.at = plus(p.at, e.origin);
        let mut from = if e.point != 0 || kind.points[0].1 || !tuning.points.is_empty() {
            points[e.point]
        } else if kind.world {
            middle(frame)
        } else {
            [0.; 3]
        };
        for start in &kind.starts {
            let dice = &mut self.dice;
            match start {
                Start::Life(r) => p.life = dice.range(r),
                // Wallpaper Engine means half of it.
                Start::Size(r) => p.size = dice.range(r) / 2.,
                Start::Alpha(r) => p.alpha = dice.range(r),
                Start::Color(a, b, power) => {
                    p.color = between(*a, *b, dice.roll().powf(*power)).map(|x| x / 255.);
                }
                Start::Hue { from, to } => p.color = rgb(dice.within(*from, *to)),
                Start::Colors(c) => p.color = c[(dice.roll() * c.len() as f32) as usize % c.len()],
                Start::Speed(a, b) => p.speed = plus(p.speed, dice.within(*a, *b)),
                // Those that start one after the other fly almost the same way.
                Start::Drift {
                    speed,
                    phase,
                    scale,
                    offset,
                    pace,
                } => {
                    let when = self.time * pace + dice.between(phase[0], phase[1]);
                    let wind = noise([when * 1.2, self.seed, 7.5]) * 2.;
                    let (sin, cos) = (offset + wind.clamp(-1., 1.) * scale * 2.3).sin_cos();
                    let speed = dice.between(speed[0], speed[1]);
                    p.speed = plus(p.speed, [-sin * speed, cos * speed, 0.]);
                }
                Start::Angle(a, b) => p.angle = plus(p.angle, dice.within(*a, *b)),
                Start::Spin(a, b) => p.spin = plus(p.spin, dice.within(*a, *b)),
                Start::Offset(d) => {
                    p.at = plus(p.at, dice.within([-d, -d, 0.], [*d, *d, 0.]));
                }
                Start::Between {
                    points: ends,
                    row,
                    bend,
                    exact,
                    thin,
                } => {
                    let t = row.at(p.number, false);
                    let bow = (t - t * t) * 4.;
                    from = [0.; 3];
                    let [a, b] = ends.map(|i| points[i]);
                    let way = minus(b, a);
                    let along = dot(p.at, way) / dot(way, way).max(1e-6);
                    let mut beside = minus(p.at, way.map(|x| x * along));
                    if *exact {
                        beside = beside.map(|x| x * bow);
                    }
                    if *thin {
                        p.size *= bow;
                    }
                    let up = [-way[1], way[0], 0.].map(|x| x * bend * bow);
                    p.at = plus(between(a, b, t), plus(beside, up));
                }
                Start::Ring {
                    point,
                    row,
                    bounds,
                    axis,
                    speed,
                } => {
                    let turns = mix(bounds[0], bounds[1], row.at(p.number, true));
                    let (sin, cos) = (turns * TAU).sin_cos();
                    let axis = unit(*axis, [0., 0., 1.]);
                    let u = unit(cross(axis, [1., 0., 0.]), [0., 0., -1.]);
                    let v = cross(u, axis);
                    let out = [0, 1, 2].map(|i| u[i] * cos + v[i] * sin);
                    let ahead = [0, 1, 2].map(|i| v[i] * cos - u[i] * sin);
                    let along = dot(p.at, axis);
                    let far = length(minus(p.at, axis.map(|x| x * along)));
                    from = [0.; 3];
                    let speed = dice.within(speed[0], speed[1]);
                    for i in 0..3 {
                        p.at[i] = points[*point][i] + axis[i] * along + out[i] * far;
                        p.speed[i] += ahead[i] * speed[0] + out[i] * speed[1] + axis[i] * speed[2];
                    }
                }
            }
        }
        p.at = plus(p.at, from);
        p.life = (p.life * tuning.life).max(0.01);
        p.size *= tuning.size;
        p.alpha *= tuning.alpha;
        p.color = times(p.color, tuning.color);
        if kind.world {
            p.speed = turn(frame, p.speed);
        }
        p.speed = p.speed.map(|x| x * tuning.speed);
        p.first = (p.size, p.color, p.alpha);
        self.start_events(When::Birth, &p);
        self.start_events(When::Follow, &p);
        self.list.push(p);
    }

    fn start_events(&mut self, when: When, p: &Particle) {
        let kind = self.kind.clone();
        for (i, c) in kind.children.iter().enumerate() {
            let running = self.events.iter().filter(|e| e.child == i).count();
            if c.when == when && running < c.most && self.dice.roll() < c.chance {
                let system = System::new(&c.kind, (self.dice.roll() * 1e6) as u32);
                self.events.push(Event {
                    child: i,
                    of: p.number,
                    at: p.at,
                    system,
                });
            }
        }
    }

    /// Lets `step` seconds pass.
    pub fn step(&mut self, step: f32, tuning: &Tuning, now: &Now) {
        // More of them at once also move faster: all of its time does.
        let step = step * self.pace * tuning.rate.clamp(0., 100.);
        let parts = (step / 0.1).ceil().clamp(1., 10.);
        for _ in 0..parts as usize {
            self.go_on(step / parts, tuning, now, &now.frame);
        }
    }

    fn go_on(&mut self, step: f32, tuning: &Tuning, now: &Now, frame: &Matrix) {
        if !std::mem::replace(&mut self.begun, true) {
            for _ in 0..(self.kind.start / 0.1) as usize {
                self.pass(0.1, tuning, now, frame);
            }
        }
        self.pass(step, tuning, now, frame);
    }

    /// Draws only this part of the particles, always the same ones.
    pub fn show(&mut self, part: f32) {
        self.shown = part;
        self.always.iter_mut().for_each(|s| s.show(part));
    }

    /// Whether this one belongs to the part that is drawn. Steps of the golden ratio spread evenly.
    pub fn shows(&self, p: &Particle) -> bool {
        self.shown >= 1. || (f64::from(p.number) * 0.618_033_988_75).fract() < f64::from(self.shown)
    }

    fn pass(&mut self, step: f32, tuning: &Tuning, now: &Now, frame: &Matrix) {
        self.time += step;
        let kind = self.kind.clone();
        let points = self.points(tuning, now, frame);
        let levels = now.levels;
        for (i, e) in kind.emitters.iter().enumerate() {
            let time = self.time - e.delay;
            if !self.ended && time > 0. && (e.duration <= 0. || time <= e.duration) {
                let now = &mut self.bursts[i];
                let turns = time >= now.until;
                if turns {
                    // It begins by sending.
                    now.waits = now.until > 0. && !now.waits;
                    now.until = e.bursts.as_ref().map_or(f32::INFINITY, |b| {
                        let [least, most] = if now.waits { b.pause } else { b.length };
                        time + self.dice.between(least, most).max(0.01)
                    });
                    now.sent = 0.;
                }
                if !now.waits {
                    if turns {
                        // The rate has to catch up with what comes at once, as in Wallpaper Engine.
                        let count = e.at_once.max(0.) as usize;
                        self.owed[i] = self.owed[i].max(0.) - count as f32;
                        self.send(i, count, tuning, &points, frame);
                    }
                    let loud = e.sound.as_ref().map_or(1., |s| s.strength(levels));
                    self.owed[i] += e.rate * tuning.count * loud * step;
                }
            }
            let mut due = self.owed[i].floor().max(0.);
            self.owed[i] -= due;
            if e.one_per_picture {
                due = due.min(1.);
            }
            if let Some(b) = &e.bursts {
                due = due.min(b.most - self.bursts[i].sent);
                self.bursts[i].sent += due;
            }
            self.send(i, due as usize, tuning, &points, frame);
        }
        let time = self.time;
        for p in &mut self.list {
            change(p, &kind, step, time, &points, tuning.speed);
        }
        let mut dead = Vec::new();
        self.list.retain(|p| {
            let alive = p.age < p.life;
            if !alive {
                dead.push(p.clone());
            }
            alive
        });
        for p in &dead {
            self.start_events(When::Death, p);
        }
        for (s, c) in self.always.iter_mut().zip(kind.always()) {
            s.go_on(step, tuning, now, &multiply(&c.place, frame));
        }
        for e in &mut self.events {
            let c = &kind.children[e.child];
            if c.when == When::Follow {
                match self.list.binary_search_by_key(&e.of, |p| p.number) {
                    Ok(i) => e.at = self.list[i].at,
                    Err(_) => e.system.ended = true,
                }
            } else {
                // Without a duration of its own it is one burst.
                e.system.ended |= e.system.time > 1.;
            }
            let own = Tuning {
                points: Vec::new(),
                ..tuning.clone()
            };
            e.system
                .go_on(step, &own, now, &kind.around(c, e.at, frame));
        }
        self.events
            .retain(|e| !e.system.ended || !e.system.list.is_empty());
    }

    /// Makes more particles at once, because a script wants them.
    pub fn emit(&mut self, count: f32) {
        if let Some(owed) = self.owed.first_mut() {
            *owed += count.clamp(0., MOST as f32);
        }
    }

    /// Goes through this system and all that belong to it, each with the way from its own units to
    /// those of the scene.
    pub fn each(&self, frame: &Matrix, visit: &mut dyn FnMut(&System, &Matrix)) {
        visit(self, frame);
        for (s, c) in self.always.iter().zip(self.kind.always()) {
            s.each(&multiply(&c.place, frame), visit);
        }
        for e in &self.events {
            let c = &self.kind.children[e.child];
            e.system.each(&self.kind.around(c, e.at, frame), visit);
        }
    }

    /// The ribbons of a rope or of trails, as squares in a row. The picture runs from the newest end
    /// to the oldest.
    pub fn ribbons(&self) -> Vec<Vertex> {
        let mut out = Vec::new();
        match self.kind.look {
            Look::Rope { steps } => {
                let knots: Vec<Knot> = self.list.iter().rev().map(Knot::of).collect();
                ribbon(&knots, steps, &mut out);
            }
            Look::Trail { .. } => {
                for p in &self.list {
                    let past = p.past.iter().map(|(at, _)| Knot {
                        at: *at,
                        ..Knot::of(p)
                    });
                    let knots: Vec<Knot> = std::iter::once(Knot::of(p)).chain(past).collect();
                    ribbon(&knots, 1, &mut out);
                }
            }
            _ => {}
        }
        out
    }
}

fn change(p: &mut Particle, kind: &Kind, step: f32, time: f32, points: &[V3], fast: f32) {
    let before = p.at;
    p.age += step;
    let t = (p.age / p.life).min(1.);
    (p.size, p.color, p.alpha) = p.first;
    let mut pace = 1.;
    for (c, blend) in &kind.changes {
        let part = blend.at(t);
        match c {
            // With a drag of 1 half of the speed is left after a second.
            Change::Move { gravity, drag } => {
                let left = (-drag * step).exp2();
                for i in 0..3 {
                    p.speed[i] = (p.speed[i] + gravity[i] * fast * step) * left;
                    p.at[i] += p.speed[i] * pace * step;
                }
            }
            Change::Turn { force, drag } => {
                let left = (-drag * step).exp2();
                for i in 0..3 {
                    p.spin[i] = (p.spin[i] + force[i] * step) * left;
                    p.angle[i] += p.spin[i] * step;
                }
            }
            Change::Fade(until, from) => {
                if t < *until {
                    p.alpha *= t / until;
                }
                if t > *from && *from < 1. {
                    p.alpha *= (1. - t) / (1. - from);
                }
            }
            Change::Size(r) => p.size *= r.at(t),
            Change::Alpha(r) => p.alpha *= r.at(t),
            Change::Color { ramp, from, to } => {
                p.color = times(p.color, between(*from, *to, ramp.at(t)));
            }
            Change::SwingSize(s) => p.size *= mix(1., s.factor(p), part),
            Change::SwingAlpha(s) => p.alpha *= mix(1., s.factor(p), part),
            Change::SwingPlace(s, mask) => {
                let far = s.way(p, step) * part;
                p.at = plus(p.at, mask.map(|m| m * far));
            }
            Change::Pull {
                point,
                origin,
                force,
                reach,
            } => {
                let way = minus(plus(points[*point], *origin), p.at);
                let far = length(way);
                if far < *reach && far > 1e-3 {
                    let force = force * LN_2 * (1. - far / reach) * part * step;
                    p.speed = plus(p.speed, way.map(|x| x / far * force));
                }
            }
            Change::Whirl {
                point,
                axis,
                offset,
                speed,
                reach,
            } => {
                let away = minus(p.at, plus(points[*point], *offset));
                let way = cross(*axis, away);
                let (far, long) = (length(away), length(way));
                if long > 1e-3 {
                    let x = (far - reach[0]) / (reach[1] - reach[0]).max(0.1);
                    let force = mix(speed[0], speed[1], x.clamp(0., 1.)) * LN_2;
                    p.speed = minus(p.speed, way.map(|x| x / long * force * step));
                }
            }
            Change::Blow {
                speed,
                phase,
                scale,
                pace,
                mask,
            } => {
                let phase = mix(phase[0], phase[1], p.luck[2]) + time * pace;
                let place = plus(p.at, [phase, 0., 0.]).map(|x| x * scale * 1.7);
                let wind = |k: usize| {
                    noise(plus(
                        place,
                        [[0., 32.7, 7.1], [13.3, 0., 57.9], [41.1, 97.3, 0.]][k],
                    ))
                };
                let force = mix(speed[0], speed[1], p.luck[3]) * LN_2 * 1.5 * part * step;
                p.speed = [0, 1, 2].map(|i| p.speed[i] + wind(i) * mask[i] * force);
            }
            Change::Slow { point, reach, by } => {
                let far = length(minus(p.at, points[*point]));
                let x = (far - reach[0]) / (reach[1] - reach[0]).max(1e-3);
                let less = mix(by[0], by[1], x.clamp(0., 1.));
                p.speed = p.speed.map(|v| v * (1. - less * step).clamp(0., 1.));
            }
            Change::Limit(most) => {
                let now = length(p.speed);
                if now > *most {
                    p.speed = p.speed.map(|x| x * mix(1., most / now, part));
                }
            }
            Change::Remap(r) => r.apply(p, &mut pace, time, part),
        }
    }
    if let Look::Trail { length } = kind.look {
        for past in &mut p.past {
            past.1 += step;
        }
        p.past.push_front((before, step));
        while p.past.len() > TRAIL || p.past.back().is_some_and(|x| x.1 > length) {
            p.past.pop_back();
        }
    }
}

/// Red, green and blue from hue, saturation and value, all from 0 to 1.
pub fn rgb([h, s, v]: V3) -> V3 {
    [1., 2. / 3., 1. / 3.].map(|k| {
        let x = ((h + k).rem_euclid(1.) * 6. - 3.).abs();
        v * (1. + ((x - 1.).clamp(0., 1.) - 1.) * s)
    })
}

#[derive(Clone, Copy)]
struct Knot {
    at: V3,
    size: f32,
    color: [f32; 4],
}

impl Knot {
    fn of(p: &Particle) -> Knot {
        Knot {
            at: p.at,
            size: p.size,
            color: [p.color[0], p.color[1], p.color[2], p.alpha],
        }
    }
}

/// A band through the knots, with `steps` pieces between two of them on a soft curve.
fn ribbon(knots: &[Knot], steps: usize, out: &mut Vec<Vertex>) {
    let mut soft: Vec<Knot> = Vec::new();
    for i in 0..knots.len().saturating_sub(1) {
        let at = |k: usize| knots[k.min(knots.len() - 1)].at;
        let (a, b, c, d) = (at(i.saturating_sub(1)), at(i), at(i + 1), at(i + 2));
        for s in 0..steps {
            let t = s as f32 / steps as f32;
            let curve = |k: usize| {
                let (a, b, c, d) = (a[k], b[k], c[k], d[k]);
                b + 0.5
                    * t
                    * (c - a + t * (2. * a - 5. * b + 4. * c - d + t * (3. * (b - c) + d - a)))
            };
            soft.push(Knot {
                at: [0, 1, 2].map(curve),
                size: mix(knots[i].size, knots[i + 1].size, t),
                color: [0, 1, 2, 3].map(|k| mix(knots[i].color[k], knots[i + 1].color[k], t)),
            });
        }
    }
    soft.extend(knots.last());
    // Two knots at the same place have no direction.
    soft.dedup_by(|a, b| length(minus(a.at, b.at)) < 1e-3);
    if soft.len() < 2 {
        return;
    }
    let last = soft.len() - 1;
    let edge = |i: usize| {
        let k = soft[i];
        let way = minus(soft[(i + 1).min(last)].at, soft[i.saturating_sub(1)].at);
        let long = way[0].hypot(way[1]).max(1e-6);
        let side = [-way[1] / long * k.size, way[0] / long * k.size];
        [-1., 1.].map(|s: f32| Vertex {
            at: [k.at[0] + side[0] * s, k.at[1] + side[1] * s, k.at[2], 1.],
            uv: [s * 0.5 + 0.5, i as f32 / last as f32, 0., 1.],
            color: k.color,
            ..Default::default()
        })
    };
    let mut from = edge(0);
    for i in 1..=last {
        let to = edge(i);
        out.extend([from[0], from[1], to[0], to[1]]);
        from = to;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const QUIET: Now = Now {
        mouse: [0.; 2],
        levels: &[0.; 128],
        frame: IDENTITY,
    };

    fn system(files: &[(&str, Value)]) -> (System, Vec<String>) {
        let open = |name: &str| files.iter().find(|f| f.0 == name).map(|f| f.1.clone());
        let mut unknown = Vec::new();
        let kind = Kind::read(files[0].0, &open, &mut Vec::new(), &mut unknown, 0).unwrap();
        (System::new(&kind, 7), unknown)
    }

    fn run(s: &mut System, seconds: f32, tuning: &Tuning, now: &Now) {
        for _ in 0..(seconds * 20.).round() as usize {
            s.step(0.05, tuning, now);
        }
    }

    #[test]
    fn as_many_as_the_rate_says() {
        let life = json!([{ "name": "lifetimerandom", "min": 2, "max": 2 }]);
        for shape in ["sphererandom", "boxrandom"] {
            let (mut s, _) = system(&[(
                "a",
                json!({ "maxcount": 50, "initializer": life,
                    "emitter": [{ "name": shape, "rate": 10, "instantaneous": 5, "distancemax": 100 }] }),
            )]);
            run(&mut s, 1., &Tuning::default(), &QUIET);
            assert_eq!(s.list.len(), 10);
            assert!(
                s.list
                    .iter()
                    .all(|p| length(p.at) <= 175. && p.at != [0.; 3])
            );
            run(&mut s, 3., &Tuning::default(), &QUIET);
            assert!((19..=21).contains(&s.list.len()), "{}", s.list.len());
            let many = Tuning {
                count: 100.,
                ..Default::default()
            };
            run(&mut s, 2., &many, &QUIET);
            assert!((48..=50).contains(&s.list.len()));
            // This one lets the time run faster: they come and go as fast as each other.
            let fast = Tuning {
                rate: 2.,
                ..Default::default()
            };
            run(&mut s, 2., &fast, &QUIET);
            assert!((19..=21).contains(&s.list.len()), "{}", s.list.len());
        }
    }

    #[test]
    fn falls_fades_and_grows() {
        let (mut s, unknown) = system(&[(
            "a",
            json!({
                "emitter": [{ "name": "sphererandom", "rate": 0, "instantaneous": 1, "distancemax": 0 }],
                "initializer": [{ "name": "lifetimerandom", "min": 2, "max": 2 }, { "name": "sizerandom", "min": 10, "max": 10 }],
                "operator": [{ "name": "movement", "gravity": "0 -10 0" }, { "name": "alphafade", "fadeintime": 0.5, "fadeouttime": 1 },
                    { "name": "sizechange", "startvalue": 1, "endvalue": 3 }, { "name": "boids" }],
            }),
        )]);
        assert_eq!(unknown, ["particle \"boids\""]);
        run(&mut s, 0.5, &Tuning::default(), &QUIET);
        let p = &s.list[0];
        assert!((p.alpha - 0.5).abs() < 1e-3 && (p.size - 7.5).abs() < 1e-2);
        assert!(
            (p.at[1] + 1.25).abs() < 0.2 && p.speed[1] < -4.9,
            "{:?}",
            p.at
        );
        run(&mut s, 1.6, &Tuning::default(), &QUIET);
        assert!(s.list.is_empty());
    }

    #[test]
    fn follows_the_mouse_and_the_music() {
        let (mut s, _) = system(&[(
            "a",
            json!({ "controlpoint": [{ "id": 0, "flags": 1 }], "renderer": [{ "name": "rope" }],
                "initializer": [{ "name": "lifetimerandom", "min": 9, "max": 9 }],
                "emitter": [{ "name": "sphererandom", "rate": 20, "distancemax": 0,
                    "audioprocessingmode": 3, "audioprocessingfrequencyend": 3 }] }),
        )]);
        assert!(s.kind.follows_mouse() && s.kind.follows_sound());
        run(&mut s, 1., &Tuning::default(), &QUIET);
        assert!(s.list.is_empty());
        let mut levels = [0.; 128];
        levels[5] = 1.;
        for x in [100., 200., 300.] {
            let now = Now {
                mouse: [x, 50.],
                levels: &levels,
                ..QUIET
            };
            s.step(0.05, &Tuning::default(), &now);
        }
        let xs: Vec<f32> = s.list.iter().map(|p| p.at[0]).collect();
        assert_eq!(xs, [100., 200., 300.]);
        let band = s.ribbons();
        // Starts at the newest one, across the way it goes, and ends at the oldest.
        assert_eq!((band[0].at[0], band[0].uv[1]), (300., 0.));
        let last = band.last().unwrap();
        assert_eq!((last.at[0], last.uv[1]), (100., 1.));
        assert!((band[1].at[1] - band[0].at[1]).abs() > 1.);
        assert_eq!(band.len() % 4, 0);
    }

    #[test]
    fn children_follow_and_burst() {
        let child = json!({ "maxcount": 5, "initializer": [{ "name": "lifetimerandom", "min": 0.2, "max": 0.2 }],
            "emitter": [{ "name": "sphererandom", "rate": 0, "instantaneous": 3, "distancemax": 0 }] });
        let parent = |kind: &str| {
            json!({ "children": [{ "name": "b", "type": kind }],
                "initializer": [{ "name": "lifetimerandom", "min": 1, "max": 1 }, { "name": "velocityrandom", "min": "100 0 0", "max": "100 0 0" }],
                "operator": [{ "name": "movement" }],
                "emitter": [{ "name": "sphererandom", "rate": 0, "instantaneous": 1, "distancemax": 0 }] })
        };
        let count = |s: &System| {
            let mut n = (0, 0.);
            s.each(&IDENTITY, &mut |s, frame| {
                if s.kind.material.is_empty() && s.list.len() == 3 {
                    n = (n.0 + s.list.len(), land(frame, s.list[0].at)[0]);
                }
            });
            n
        };
        let (mut s, _) = system(&[("a", parent("eventspawn")), ("b", child.clone())]);
        s.step(0.05, &Tuning::default(), &QUIET);
        assert_eq!(count(&s).0, 3);
        let (mut s, _) = system(&[("a", parent("eventdeath")), ("b", child)]);
        run(&mut s, 0.9, &Tuning::default(), &QUIET);
        assert_eq!(count(&s).0, 0);
        run(&mut s, 0.2, &Tuning::default(), &QUIET);
        let (n, x) = count(&s);
        assert!(n == 3 && x > 90., "{n} {x}");
        run(&mut s, 2., &Tuning::default(), &QUIET);
        assert!(s.events.is_empty());
    }

    /// One system of particles that stay, with these keys on top.
    fn still(more: Value) -> System {
        let mut v = json!({ "initializer": [{ "name": "lifetimerandom", "min": 99, "max": 99 }],
            "emitter": [{ "name": "sphererandom", "rate": 0, "instantaneous": 1, "distancemax": 0 }] });
        for (k, new) in more.as_object().unwrap() {
            match v[k].as_array_mut() {
                Some(old) if k != "emitter" => old.extend(new.as_array().unwrap().clone()),
                _ => v[k] = new.clone(),
            }
        }
        let (s, unknown) = system(&[("a", v)]);
        assert!(unknown.is_empty(), "{unknown:?}");
        s
    }

    fn near(a: &[f32], b: &[f32]) {
        let same = a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.6);
        assert!(same, "{a:?} {b:?}");
    }

    #[test]
    fn stays_in_the_scene_or_goes_with_its_layer() {
        let frame = placed([100., 50., 0.], [0.; 3], [2., 2., 1.]);
        for (flags, x, wide) in [(1, 110., 1.), (0, 120., 2.)] {
            let mut s = still(json!({ "flags": flags,
                "emitter": [{ "name": "sphererandom", "rate": 0, "instantaneous": 1, "origin": "10 0 0", "distancemax": 0 }] }));
            s.step(0.05, &Tuning::default(), &Now { frame, ..QUIET });
            let to = if s.kind.world { IDENTITY } else { frame };
            let at = land(&to, s.list[0].at);
            near(&[at[0], at[1], to[0][0]], &[x, 50., wide]);
        }
        // The distance follows the place in the ball, so none is nearer than it may be.
        let mut s = still(
            json!({ "maxcount": 200, "emitter": [{ "name": "sphererandom", "rate": 0,
            "instantaneous": 200, "distancemin": 50, "distancemax": 100, "directions": "1 0.5 0" }] }),
        );
        s.step(0.05, &Tuning::default(), &QUIET);
        let far = s.list.iter().map(|p| length(p.at));
        let (least, most) = far.fold((99f32, 0f32), |a, x| (a.0.min(x), a.1.max(x)));
        assert!(
            least >= 49.9 && most > 85. && most <= 100.1,
            "{least} {most}"
        );
    }

    #[test]
    fn slows_down_swings_and_is_pulled() {
        let go = json!({ "name": "velocityrandom", "min": "100 0 0", "max": "100 0 0" });
        let mut s =
            still(json!({ "initializer": [go], "operator": [{ "name": "movement", "drag": 1 }] }));
        run(&mut s, 1., &Tuning::default(), &QUIET);
        assert!((s.list[0].speed[0] - 50.).abs() < 0.1);
        let swing = json!({ "name": "oscillateposition", "frequencymin": 3, "frequencymax": 3, "scalemin": 10, "scalemax": 10, "mask": "1 0 0" });
        let fade = json!({ "name": "oscillatealpha", "frequencymin": 1, "frequencymax": 1, "phasemin": 0, "phasemax": 0, "scalemin": 0.5, "scalemax": 0.5 });
        let mut s = still(json!({ "operator": [swing, fade] }));
        s.step(0.001, &Tuning::default(), &QUIET);
        near(&s.list[0].at, &[0.; 3]);
        let mut most = 0f32;
        for _ in 0..50 {
            s.step(0.05, &Tuning::default(), &QUIET);
            most = most.max(s.list[0].at[0].abs());
            assert_eq!(s.list[0].alpha, 0.5);
        }
        assert!((9.9..=20.1).contains(&most), "{most}");
        // Halfway to the end of its reach the pull is half as strong.
        let mut s = still(json!({ "controlpoint": [{ "id": 0, "offset": "50 0 0" }],
            "operator": [{ "name": "movement" }, { "name": "controlpointattract", "controlpoint": 0, "scale": 20, "threshold": 100 }],
            "emitter": [{ "name": "sphererandom", "rate": 0, "instantaneous": 1, "distancemax": 0, "controlpoint": 1 }] }));
        run(&mut s, 0.5, &Tuning::default(), &QUIET);
        assert!((s.list[0].speed[0] - 10. * LN_2 * 0.5).abs() < 0.2);
    }

    #[test]
    fn stands_in_rows_and_rings_and_comes_in_bursts() {
        let send = |n: u32, far: u32| {
            json!([{ "name": "sphererandom", "rate": 0, "instantaneous": n,
            "directions": "0 1 0", "sign": "0 1 0", "distancemin": far, "distancemax": far }])
        };
        let points = json!([{ "id": 1, "offset": "200 0 0" }]);
        for (flags, ys, middle) in [
            (0, [40., 40., 40.], 10.),
            (5, [0., 40., 0.], 10.),
            (8, [40., 100., 40.], 10.),
        ] {
            let mut s = still(json!({ "controlpoint": points, "emitter": send(3, 40),
                "initializer": [{ "name": "mapsequencebetweencontrolpoints", "count": 3, "flags": flags }] }));
            s.step(0.05, &Tuning::default(), &QUIET);
            near(
                &s.list.iter().map(|p| p.at[0]).collect::<Vec<_>>(),
                &[0., 100., 200.],
            );
            near(&s.list.iter().map(|p| p.at[1]).collect::<Vec<_>>(), &ys);
            near(
                &[s.list[1].size, s.list[0].size],
                &[middle, if flags == 5 { 0. } else { 10. }],
            );
        }
        let mut s = still(json!({ "emitter": send(4, 60),
            "initializer": [{ "name": "mapsequencearoundcontrolpoint", "count": 4, "speedmin": "5 7 0", "speedmax": "5 7 0" }] }));
        s.step(0.05, &Tuning::default(), &QUIET);
        let flat = |x: fn(&Particle) -> V3| -> Vec<f32> {
            s.list.iter().flat_map(|p| [x(p)[0], x(p)[1]]).collect()
        };
        near(&flat(|p| p.at), &[0., 60., 60., 0., 0., -60., -60., 0.]);
        near(&flat(|p| p.speed), &[5., 7., 7., -5., -5., -7., -7., 5.]);
        let mut s = still(
            json!({ "maxcount": 99, "emitter": [{ "name": "sphererandom", "rate": 100, "flags": 4, "delay": 0.5,
            "maxtoemitperperiod": 8, "minperiodicduration": 1, "maxperiodicduration": 1, "minperiodicdelay": 1, "maxperiodicdelay": 1 }] }),
        );
        for (wait, count) in [(0.45, 0), (1.5, 8), (1.5, 16)] {
            run(&mut s, wait, &Tuning::default(), &QUIET);
            assert!(
                (count..=count + 2).contains(&s.list.len()),
                "{} {count}",
                s.list.len()
            );
        }
        // What comes at once comes again each time, and the rate has to catch up with it.
        let mut s = still(
            json!({ "maxcount": 99, "emitter": [{ "name": "sphererandom", "rate": 10, "instantaneous": 5, "flags": 4,
            "maxtoemitperperiod": 6, "minperiodicduration": 1, "maxperiodicduration": 1, "minperiodicdelay": 1, "maxperiodicdelay": 1 }] }),
        );
        // Only what the rate sends counts for the limit.
        for (wait, count) in [(0.4, 5), (1.4, 10), (0.6, 15), (1.4, 20)] {
            run(&mut s, wait, &Tuning::default(), &QUIET);
            assert!(
                s.list.len().abs_diff(count) <= 1,
                "{} {count}",
                s.list.len()
            );
        }
    }

    #[test]
    fn what_comes_at_once_waits_for_the_delay() {
        let mut s = still(json!({ "maxcount": 99,
            "emitter": [{ "name": "sphererandom", "rate": 0, "instantaneous": 4, "delay": 0.5 }] }));
        for (wait, count) in [(0.4, 0), (0.2, 4), (2., 4)] {
            run(&mut s, wait, &Tuning::default(), &QUIET);
            assert_eq!(s.list.len(), count);
        }
    }

    #[test]
    fn some_changes_count_only_in_a_part_of_a_life() {
        let swing = json!({ "name": "oscillateposition", "frequencymin": 3, "frequencymax": 3,
            "scalemin": 10, "scalemax": 10, "mask": "1 0 0", "blendoutstart": 0.5, "blendoutend": 0.5 });
        let fade = json!({ "name": "oscillatealpha", "frequencymin": 0, "frequencymax": 0,
            "scalemin": 0.5, "scalemax": 0.5, "blendinstart": 0.2, "blendinend": 0.6, "blendoutstart": 0.8 });
        let mut s = still(json!({ "operator": [swing, fade],
            "initializer": [{ "name": "lifetimerandom", "min": 10, "max": 10 }] }));
        let mut at = Vec::new();
        for (wait, alpha) in [(1., 1.), (3., 0.75), (3., 0.5), (2., 0.75)] {
            run(&mut s, wait, &Tuning::default(), &QUIET);
            assert!(
                (s.list[0].alpha - alpha).abs() < 0.02,
                "{} {alpha}",
                s.list[0].alpha
            );
            at.push(s.list[0].at[0]);
        }
        // What swings stays where it is when that ends.
        assert!(at[0] != at[1] && at[2] == at[3], "{at:?}");
    }

    #[test]
    fn noise_is_smooth_and_moves() {
        let line: Vec<f32> = (0..1000)
            .map(|i| noise([i as f32 * 0.01, 3.3, 0.5]))
            .collect();
        assert!(line.windows(2).all(|w| (w[0] - w[1]).abs() < 0.05));
        let (low, high) = line
            .iter()
            .fold((0f32, 0f32), |a, &b| (a.0.min(b), a.1.max(b)));
        assert!(low < -0.2 && high > 0.2, "{low} {high}");
        assert_eq!(rgb([0., 1., 1.]).map(f32::round), [1., 0., 0.]);
    }
}
