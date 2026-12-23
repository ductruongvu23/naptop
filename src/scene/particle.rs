//! Particles: where each one is, how large and in which colour. Worked out on the processor.

use super::gpu::Vertex;
use super::value::{few, list, number, three};
use serde_json::Value;
use std::collections::VecDeque;
use std::f32::consts::{FRAC_PI_2, TAU};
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
    /// Without the swinging.
    base: V3,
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

/// What happens around the particles at this moment. The mouse in their own coordinates.
pub struct Now<'a> {
    pub mouse: V3,
    pub levels: &'a [f32; 128],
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
    duration: f32,
    point: usize,
    one_per_picture: bool,
    sound: Option<Sound>,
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
        scale: f32,
        offset: f32,
        pace: f32,
    },
    Angle(V3, V3),
    Spin(V3, V3),
    Offset(f32),
    Between {
        points: [usize; 2],
        count: f32,
        bend: f32,
        back: bool,
    },
    Ring {
        point: usize,
        count: f32,
        axis: V3,
        speed: V3,
    },
}

struct Range(f32, f32, f32);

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

struct Swing {
    speed: [f32; 2],
    scale: [f32; 2],
    phase: [f32; 2],
}

/// Turns something about a particle into something else.
struct Remap {
    of_life: bool,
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
    origin: V3,
    scale: V3,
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
    most: usize,
    start: f32,
    emitters: Vec<Emitter>,
    starts: Vec<Start>,
    changes: Vec<Change>,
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
            duration: number(&v["duration"], 0.),
            point: index(&v["controlpoint"]),
            one_per_picture: v["flags"].as_u64().unwrap_or(0) & 2 != 0,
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
                count: number(&v["count"], 32.).max(1.),
                bend: number(&v["arcamount"], 0.),
                back: v["limitbehavior"] == "mirror",
            },
            "mapsequencearoundcontrolpoint" => Start::Ring {
                point: index(&v["controlpoint"]),
                count: number(&v["count"], 32.).max(1.),
                axis: three(&v["axis"], [0., 0., 1.]),
                speed: three(&v["speedmin"], [0.; 3]),
            },
            _ => return None,
        })
    }
}

impl Change {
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
            of_life: !matches!(input, "runtime" | "time"),
            input: pair(v, ["inputrangemin", "inputrangemax"], [0., 1.]),
            wave: match v["transformfunction"].as_str().unwrap_or("") {
                "sine" | "cosine" => Wave::Sine,
                "simplexnoise" | "noise" => Wave::Noise,
                "fbmnoise" => Wave::Rough,
                _ => Wave::None,
            },
            scale: number(&v["transforminputscale"], 1.),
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

    fn apply(&self, p: &mut Particle, pace: &mut f32, time: f32) {
        let x = if self.of_life { p.age / p.life } else { time };
        let [a, b] = self.input;
        let x = (x - a) / (b - a).max(1e-6);
        let seed = p.luck[3] * 1000.;
        let t = match self.wave {
            Wave::None => x.clamp(0., 1.),
            Wave::Sine => (x * self.scale * TAU).sin() * 0.5 + 0.5,
            Wave::Noise => noise([x * self.scale, seed, 0.]) * 0.5 + 0.5,
            Wave::Rough => {
                let layer = |k: f32| noise([x * self.scale * k, seed, k]) / k;
                (layer(1.) + layer(2.) + layer(4.)) / 1.75 * 0.5 + 0.5
            }
        };
        let new = between(self.from, self.to, t);
        let put = |old: f32, new: f32| match self.how {
            How::Set => new,
            How::Times => old * new,
            How::Plus => old + new,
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
    /// Where it swings at this age, -1 to 1, and how far this particle swings.
    fn at(&self, p: &Particle) -> (f32, f32) {
        let speed = mix(self.speed[0], self.speed[1], p.luck[0]);
        let phase = mix(self.phase[0], self.phase[1], p.luck[2]);
        let far = mix(self.scale[0], self.scale[1], p.luck[1]);
        ((p.age * speed + phase).cos(), far)
    }

    fn factor(&self, p: &Particle) -> f32 {
        mix(self.scale[0], self.scale[1], self.at(p).0 * 0.5 + 0.5)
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
                    origin: three(&c["origin"], [0.; 3]),
                    scale: three(&c["scale"], [1.; 3]),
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
        let kind = Rc::new(Kind {
            material: v["material"].as_str().unwrap_or("").into(),
            look,
            random_frame: v["animationmode"] == "randomframe",
            rounds: number(&v["sequencemultiplier"], 1.),
            number: all.len(),
            most: (number(&v["maxcount"], 100.).max(1.) as usize).min(MOST),
            start: number(&v["starttime"], 0.).clamp(0., 20.),
            emitters: read(&v["emitter"], Emitter::read, unknown),
            starts: read(&v["initializer"], Start::read, unknown),
            changes: read(&v["operator"], Change::read, unknown),
            points,
            children,
        });
        all.push(kind.clone());
        Some(kind)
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
    dice: Dice,
    time: f32,
    begun: bool,
    /// Children stop sending particles when the one they follow is gone.
    ended: bool,
    born: u32,
    origin: V3,
    scale: V3,
    always: Vec<System>,
    events: Vec<Event>,
}

impl System {
    pub fn new(kind: &Rc<Kind>, seed: u32) -> System {
        let mut dice = Dice(seed.wrapping_mul(0x9e37_79b9) | 1);
        let always = kind.children.iter().filter(|c| c.when == When::Always);
        let always = always
            .map(|c| System {
                origin: c.origin,
                scale: c.scale,
                ..System::new(&c.kind, (dice.roll() * 1e6) as u32)
            })
            .collect();
        System {
            owed: vec![0.; kind.emitters.len()],
            kind: kind.clone(),
            list: Vec::new(),
            shown: 1.,
            pace: 1.,
            dice,
            time: 0.,
            begun: false,
            ended: false,
            born: 0,
            origin: [0.; 3],
            scale: [1.; 3],
            always,
            events: Vec::new(),
        }
    }

    fn point(&self, i: usize, tuning: &Tuning, now: &Now) -> V3 {
        let (offset, follows) = self.kind.points[i];
        let set = tuning.points.iter().find(|p| p.0 == i);
        let offset = set.map_or(offset, |p| p.1);
        if follows {
            plus(offset, now.mouse)
        } else {
            offset
        }
    }

    fn give_birth(&mut self, emitter: usize, tuning: &Tuning, now: &Now) {
        let kind = self.kind.clone();
        let e = &kind.emitters[emitter];
        let dice = &mut self.dice;
        let mut p = Particle {
            luck: [0; 4].map(|_| dice.roll()),
            color: [1.; 3],
            size: 20.,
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
            let mut way = [0.; 3];
            for _ in 0..8 {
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
            let far = dice.within(e.near, e.far)[0];
            let speed = dice.between(e.speed[0], e.speed[1]);
            p.at = way.map(|x| x * far);
            p.speed = way.map(|x| x * speed);
        }
        p.at = plus(p.at, e.origin);
        for start in &kind.starts {
            let dice = &mut self.dice;
            match start {
                Start::Life(r) => p.life = dice.range(r),
                Start::Size(r) => p.size = dice.range(r),
                Start::Alpha(r) => p.alpha = dice.range(r),
                Start::Color(a, b, power) => {
                    p.color = between(*a, *b, dice.roll().powf(*power)).map(|x| x / 255.);
                }
                Start::Hue { from, to } => p.color = rgb(dice.within(*from, *to)),
                Start::Colors(c) => p.color = c[(dice.roll() * c.len() as f32) as usize % c.len()],
                Start::Speed(a, b) => p.speed = plus(p.speed, dice.within(*a, *b)),
                Start::Drift {
                    speed,
                    scale,
                    offset,
                    pace,
                } => {
                    let wind = noise([self.time * pace * 0.5, p.luck[3] * 2., 7.5]);
                    let (sin, cos) = (offset + wind * scale * FRAC_PI_2).sin_cos();
                    let speed = dice.between(speed[0], speed[1]);
                    p.speed = plus(p.speed, [-sin * speed, cos * speed, 0.]);
                }
                Start::Angle(a, b) => p.angle = plus(p.angle, dice.within(*a, *b)),
                Start::Spin(a, b) => p.spin = plus(p.spin, dice.within(*a, *b)),
                Start::Offset(d) => {
                    p.at = plus(p.at, dice.within([-d, -d, 0.], [*d, *d, 0.]));
                }
                Start::Between {
                    points,
                    count,
                    bend,
                    back,
                } => {
                    let n = p.number as f32;
                    let mut t = (n % count) / (count - 1.).max(1.);
                    if *back && (n / count) as u32 % 2 == 1 {
                        t = 1. - t;
                    }
                    let [a, b] = points.map(|i| self.point(i, tuning, now));
                    let way = minus(b, a);
                    let up = [-way[1], way[0], 0.].map(|x| x * bend * (t - t * t) * 4.);
                    p.at = plus(p.at, plus(between(a, b, t), up));
                }
                Start::Ring {
                    point,
                    count,
                    axis,
                    speed,
                } => {
                    let (sin, cos) = (p.number as f32 / count * TAU).sin_cos();
                    let far = length(p.at);
                    // Around the given axis; most are flat on the screen.
                    let way = if axis[2].abs() >= 0.5 {
                        [cos, sin, 0.]
                    } else {
                        [cos, sin * axis[1].abs(), 0.]
                    };
                    p.at = plus(self.point(*point, tuning, now), way.map(|x| x * far));
                    p.speed = plus(p.speed, way.map(|x| x * speed[0]));
                }
            }
        }
        p.at = plus(times(p.at, self.scale), self.origin);
        if e.point != 0 || kind.points[0].1 || !tuning.points.is_empty() {
            p.at = plus(p.at, self.point(e.point, tuning, now));
        }
        p.life = (p.life * tuning.life).max(0.01);
        p.size *= tuning.size * self.scale[0].abs().max(self.scale[1].abs());
        p.alpha *= tuning.alpha;
        p.color = times(p.color, tuning.color);
        p.speed = times(p.speed, self.scale).map(|x| x * tuning.speed);
        p.first = (p.size, p.color, p.alpha);
        p.base = p.at;
        self.start_events(When::Birth, &p);
        self.start_events(When::Follow, &p);
        self.list.push(p);
    }

    fn start_events(&mut self, when: When, p: &Particle) {
        let kind = self.kind.clone();
        for (i, c) in kind.children.iter().enumerate() {
            let running = self.events.iter().filter(|e| e.child == i).count();
            if c.when == when && running < c.most && self.dice.roll() < c.chance {
                let mut system = System::new(&c.kind, (self.dice.roll() * 1e6) as u32);
                system.origin = plus(p.at, c.origin);
                system.scale = c.scale;
                self.events.push(Event {
                    child: i,
                    of: p.number,
                    system,
                });
            }
        }
    }

    /// Lets `step` seconds pass.
    pub fn step(&mut self, step: f32, tuning: &Tuning, now: &Now) {
        if !self.begun {
            self.begun = true;
            let steps = (self.kind.start / 0.1) as usize;
            for _ in 0..steps {
                self.pass(0.1, tuning, now);
            }
            for i in 0..self.kind.emitters.len() {
                self.owed[i] += self.kind.emitters[i].at_once;
            }
        }
        self.pass(step * self.pace, tuning, now);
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

    fn pass(&mut self, step: f32, tuning: &Tuning, now: &Now) {
        self.time += step;
        let kind = self.kind.clone();
        let most = ((kind.most as f32 * tuning.count) as usize).clamp(1, MOST);
        for (i, e) in kind.emitters.iter().enumerate() {
            if !self.ended && (e.duration <= 0. || self.time <= e.duration) {
                let loud = e.sound.as_ref().map_or(1., |s| s.strength(now.levels));
                self.owed[i] += e.rate * tuning.rate * tuning.count * loud * step;
            }
            let mut due = self.owed[i].floor().max(0.);
            self.owed[i] -= due;
            if e.one_per_picture {
                due = due.min(1.);
            }
            for _ in 0..(due as usize).min(most.saturating_sub(self.list.len())) {
                self.give_birth(i, tuning, now);
            }
        }
        let points: Vec<V3> = (0..8).map(|i| self.point(i, tuning, now)).collect();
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
        for s in &mut self.always {
            s.step(step, tuning, now);
        }
        for e in &mut self.events {
            let c = &kind.children[e.child];
            if c.when == When::Follow {
                match self.list.binary_search_by_key(&e.of, |p| p.number) {
                    Ok(i) => e.system.origin = plus(self.list[i].at, c.origin),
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
            e.system.step(step, &own, now);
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

    /// Goes through this system and all that belong to it.
    pub fn each(&self, visit: &mut dyn FnMut(&System)) {
        visit(self);
        for s in &self.always {
            s.each(visit);
        }
        for e in &self.events {
            e.system.each(visit);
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
    p.age += step;
    let t = (p.age / p.life).min(1.);
    (p.size, p.color, p.alpha) = p.first;
    let mut swing = [0.; 3];
    let mut pace = 1.;
    for c in &kind.changes {
        match c {
            Change::Move { gravity, drag } => {
                for i in 0..3 {
                    p.speed[i] += (gravity[i] * fast - p.speed[i] * drag) * step;
                    p.base[i] += p.speed[i] * pace * step;
                }
            }
            Change::Turn { force, drag } => {
                for i in 0..3 {
                    p.spin[i] += (force[i] - p.spin[i] * drag) * step;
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
            Change::SwingSize(s) => p.size *= s.factor(p),
            Change::SwingAlpha(s) => p.alpha *= s.factor(p),
            Change::SwingPlace(s, mask) => {
                let (at, far) = s.at(p);
                swing = plus(swing, mask.map(|m| m * at * far));
            }
            Change::Pull {
                point,
                origin,
                force,
                reach,
            } => {
                let way = minus(plus(points[*point], *origin), p.base);
                let far = length(way);
                if far < *reach && far > 1e-3 {
                    p.speed = plus(p.speed, way.map(|x| x / far * force * step));
                }
            }
            Change::Whirl {
                point,
                axis,
                offset,
                speed,
                reach,
            } => {
                let away = minus(p.base, plus(points[*point], *offset));
                let way = cross(*axis, away);
                let (far, long) = (length(away), length(way));
                if long > 1e-3 {
                    let x = (far - reach[0]) / (reach[1] - reach[0]).max(0.1);
                    let force = mix(speed[0], speed[1], x.clamp(0., 1.));
                    p.speed = minus(p.speed, way.map(|x| x / long * force * step));
                }
            }
            Change::Blow {
                speed,
                scale,
                pace,
                mask,
            } => {
                let place = p.base.map(|x| x * scale);
                let wind = |k: f32| noise([place[0], place[1] + k, time * pace * 0.1 + k]);
                let way = [wind(0.), wind(31.), wind(67.)];
                let force = mix(speed[0], speed[1], p.luck[3]) * step;
                let long = length(way).max(1e-3);
                p.speed = plus(p.speed, times(way, *mask).map(|x| x / long * force));
            }
            Change::Slow { point, reach, by } => {
                let far = length(minus(p.base, points[*point]));
                let x = (far - reach[0]) / (reach[1] - reach[0]).max(1e-3);
                let less = mix(by[0], by[1], x.clamp(0., 1.));
                p.speed = p.speed.map(|v| v * (1. - less * step).clamp(0., 1.));
            }
            Change::Limit(most) => {
                let now = length(p.speed);
                if now > *most {
                    p.speed = p.speed.map(|x| x / now * most);
                }
            }
            Change::Remap(r) => r.apply(p, &mut pace, time),
        }
    }
    if let Look::Trail { length } = kind.look {
        for past in &mut p.past {
            past.1 += step;
        }
        p.past.push_front((p.at, step));
        while p.past.len() > TRAIL || p.past.back().is_some_and(|x| x.1 > length) {
            p.past.pop_back();
        }
    }
    p.at = plus(p.base, swing);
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
        mouse: [0.; 3],
        levels: &[0.; 128],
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
            assert_eq!(s.list.len(), 15);
            assert!(
                s.list
                    .iter()
                    .all(|p| length(p.at) <= 175. && p.at != [0.; 3])
            );
            run(&mut s, 3., &Tuning::default(), &QUIET);
            assert!((19..=21).contains(&s.list.len()), "{}", s.list.len());
            let many = Tuning {
                rate: 100.,
                ..Default::default()
            };
            run(&mut s, 2., &many, &QUIET);
            assert!((48..=50).contains(&s.list.len()));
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
        assert!((p.alpha - 0.5).abs() < 1e-3 && (p.size - 15.).abs() < 1e-2);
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
                mouse: [x, 50., 0.],
                levels: &levels,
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
            s.each(&mut |s| {
                if s.kind.material.is_empty() && s.list.len() == 3 {
                    n = (n.0 + s.list.len(), s.list[0].at[0]);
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
