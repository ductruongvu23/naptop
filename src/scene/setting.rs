//! One value of a wallpaper. It is fixed, follows what the person picked in the settings, or moves
//! along key frames.

use super::value::{Few, few, list, number, yes};
use serde_json::{Map, Value};
use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// What the person picked, by the wallpaper's own names.
pub type User = Map<String, Value>;

/// Where an animation is. Scripts keep the same numbers and work out the same frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clock {
    pub frame: f64,
    pub since: f64,
    pub rate: f64,
    pub on: bool,
}

impl Clock {
    pub const START: Clock = Clock {
        frame: 0.,
        since: 0.,
        rate: 1.,
        on: true,
    };

    pub fn at(&self, time: f64, fps: f64) -> f64 {
        if self.on {
            self.frame + (time - self.since) * fps * self.rate
        } else {
            self.frame
        }
    }

    /// From what a script sends: its key, then frame, start, rate and whether it plays.
    pub fn read(v: &[Value]) -> Option<Clock> {
        Some(Clock {
            frame: v.first()?.as_f64()?,
            since: v.get(1)?.as_f64()?,
            rate: v.get(2)?.as_f64()?,
            on: v.get(3)?.as_bool()?,
        })
    }
}

/// The clocks of all animations of a scene, by their number.
pub type Clocks = RefCell<Vec<Rc<Cell<Clock>>>>;

/// A key frame. The handles say how the curve leaves and reaches it: `x` as a share of a third of the
/// way to the next key, `y` in units of the value.
#[derive(Clone, Copy)]
struct Key {
    at: f64,
    value: f64,
    back: [f64; 2],
    front: [f64; 2],
}

impl Key {
    fn read(v: &Value) -> Key {
        let number = |v: &Value| v.as_f64().filter(|x| x.is_finite()).unwrap_or(0.);
        let handle = |v: &Value| {
            if v["enabled"] == true {
                [number(&v["x"]).abs().min(3.), number(&v["y"])]
            } else {
                [0.; 2]
            }
        };
        Key {
            at: number(&v["frame"]),
            value: number(&v["value"]),
            back: handle(&v["back"]),
            front: handle(&v["front"]),
        }
    }

    fn towards(&self, next: &Key, frame: f64) -> f64 {
        let x = ((frame - self.at) / (next.at - self.at).max(1e-6)).clamp(0., 1.);
        let bend = |a: f64, b: f64, t: f64| {
            let s = 1. - t;
            3. * s * s * t * a + 3. * s * t * t * b + t * t * t
        };
        let (a, b) = (self.front[0] / 3., 1. - next.back[0] / 3.);
        // The curve is given by a third number, so the one that belongs to this frame is searched.
        let (mut low, mut high) = (0., 1.);
        for _ in 0..20 {
            let t = (low + high) / 2.;
            if bend(a, b, t) < x { low = t } else { high = t }
        }
        let (t, s) = ((low + high) / 2., 1. - (low + high) / 2.);
        s * s * s * self.value
            + 3. * s * s * t * (self.value + self.front[1])
            + 3. * s * t * t * (next.value + next.back[1])
            + t * t * t * next.value
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Once,
    Loop,
    Mirror,
}

struct Moving {
    clock: Rc<Cell<Clock>>,
    fps: f64,
    length: f64,
    mode: Mode,
    /// One for each number of the value.
    tracks: Vec<Vec<Key>>,
    /// Goes on top of the value.
    relative: bool,
}

/// What a script has to know about an animation.
pub fn timeline(a: &Value) -> Value {
    let o = &a["options"];
    let mode = o["mode"].as_str().unwrap_or("loop");
    serde_json::json!({
        "name": o["name"].as_str().unwrap_or(""),
        "fps": number(&o["fps"], 30.).clamp(0.01, 1000.),
        "length": number(&o["length"], 1.).max(1.),
        "mode": mode,
        "paused": o["startpaused"] == true,
    })
}

impl Moving {
    fn read(a: &Value, clocks: &Clocks) -> Option<Moving> {
        let o = &a["options"];
        let about = timeline(a);
        let (fps, length) = (about["fps"].as_f64()?, about["length"].as_f64()?);
        let mode = match about["mode"].as_str()? {
            "single" => Mode::Once,
            "mirror" => Mode::Mirror,
            _ => Mode::Loop,
        };
        let mut tracks: Vec<Vec<Key>> = Vec::new();
        for name in ["c0", "c1", "c2", "c3"] {
            let mut keys: Vec<Key> = list(&a[name]).iter().map(Key::read).collect();
            let (Some(&first), Some(&last)) = (keys.first(), keys.last()) else {
                break;
            };
            if o["wraploop"] == true && mode == Mode::Loop && last.at < length {
                keys.push(Key {
                    at: length + first.at,
                    ..first
                });
            }
            tracks.push(keys);
        }
        let clock = a["clock"].as_u64()? as usize;
        Some(Moving {
            clock: clocks.borrow().get(clock)?.clone(),
            fps,
            length,
            mode,
            tracks: (!tracks.is_empty()).then_some(tracks)?,
            relative: a["relative"] == true || o["relative"] == true,
        })
    }

    fn few(&self, base: Few, time: f64) -> Few {
        let (at, n) = (self.clock.get().at(time, self.fps), self.length);
        let frame = match self.mode {
            Mode::Once => at.clamp(0., n),
            Mode::Loop => at.rem_euclid(n),
            Mode::Mirror => n - (at.rem_euclid(n * 2.) - n).abs(),
        };
        let mut out = base;
        for (i, keys) in self.tracks.iter().enumerate() {
            let next = keys.iter().position(|k| k.at > frame);
            let value = match next {
                Some(0) => keys[0].value,
                Some(k) => keys[k - 1].towards(&keys[k], frame),
                None => keys[keys.len() - 1].value,
            };
            out.x[i] = value as f32 + if self.relative { base.x[i] } else { 0. };
        }
        out.n = out.n.max(self.tracks.len());
        out
    }
}

pub struct Setting {
    from: Value,
    value: Value,
    few: Few,
    moving: Option<Moving>,
}

/// The value behind an object such as `{"user": "name", "value": 1}`.
pub fn settle(v: &Value, user: &User) -> Value {
    let Value::Object(m) = v else {
        return v.clone();
    };
    let usual = || m.get("value").map_or(Value::Null, |x| settle(x, user));
    match m.get("user") {
        Some(Value::String(name)) => user.get(name).cloned().unwrap_or_else(usual),
        Some(Value::Object(u)) => {
            let picked = u.get("name").and_then(Value::as_str);
            let picked = picked.and_then(|n| user.get(n));
            let text = |v: &Value| v.as_str().map_or_else(|| v.to_string(), Into::into);
            match (picked, u.get("condition")) {
                (Some(p), Some(c)) => Value::Bool(text(p) == text(c)),
                (Some(p), None) => p.clone(),
                _ => usual(),
            }
        }
        _ => usual(),
    }
}

/// The names of what the person can pick that this value follows.
pub fn follows<'a>(v: &'a Value, out: &mut Vec<&'a str>) {
    if let Value::Object(m) = v {
        match m.get("user") {
            Some(Value::String(name)) => out.push(name),
            Some(Value::Object(u)) => out.extend(u.get("name").and_then(Value::as_str)),
            _ => {}
        }
        if let Some(v) = m.get("value") {
            follows(v, out);
        }
    }
}

impl Setting {
    pub fn read(from: &Value, user: &User, clocks: &Clocks) -> Setting {
        let value = settle(from, user);
        let moving = match &from["animation"] {
            Value::Null => None,
            a => Moving::read(a, clocks),
        };
        let mut names = Vec::new();
        follows(from, &mut names);
        Setting {
            few: few(&value),
            value,
            moving,
            // Only needed when it can change later.
            from: if names.is_empty() {
                Value::Null
            } else {
                from.clone()
            },
        }
    }

    pub fn fixed(value: Value) -> Setting {
        Setting {
            from: Value::Null,
            few: few(&value),
            value,
            moving: None,
        }
    }

    /// The person picked something else for `name`. True when this value follows it.
    pub fn renew(&mut self, name: &str, user: &User) -> bool {
        let mut names = Vec::new();
        follows(&self.from, &mut names);
        if !names.contains(&name) {
            return false;
        }
        self.value = settle(&self.from, user);
        self.few = few(&self.value);
        true
    }

    /// A script gave a new value. That ends an animation, but the person can still change it.
    pub fn put(&mut self, value: Value) {
        self.few = few(&value);
        self.value = value;
        self.moving = None;
    }

    pub fn value(&self) -> &Value {
        &self.value
    }

    pub fn few(&self, time: f64) -> Few {
        match &self.moving {
            Some(m) => m.few(self.few, time),
            None => self.few,
        }
    }

    pub fn number(&self, time: f64, usual: f32) -> f32 {
        self.few(time).one().unwrap_or(usual)
    }

    pub fn yes(&self, time: f64) -> bool {
        match &self.moving {
            Some(_) => self.few(time).x[0] != 0.,
            None => yes(&self.value),
        }
    }

    /// The value as text. Numbers become text as well.
    pub fn text(&self) -> Cow<'_, str> {
        match &self.value {
            Value::String(s) => s.into(),
            Value::Null | Value::Bool(_) => "".into(),
            v => v.to_string().into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn user() -> User {
        json!({ "size": 3, "mode": 1, "tone": "1 0 0" })
            .as_object()
            .unwrap()
            .clone()
    }

    #[test]
    fn follows_what_the_person_picks() {
        let clocks = Clocks::default();
        let read = |v: Value| Setting::read(&v, &user(), &clocks);
        assert_eq!(read(json!("1 2 3")).few(0.).three([0.; 3]), [1., 2., 3.]);
        assert_eq!(
            read(json!({ "user": "size", "value": 1 })).number(0., 0.),
            3.
        );
        assert_eq!(
            read(json!({ "user": "gone", "value": 1 })).number(0., 0.),
            1.
        );
        let when = |c: &str| {
            read(json!({ "user": { "name": "mode", "condition": c }, "value": true })).yes(0.)
        };
        assert!(when("1") && !when("2"));
        let mut s = read(json!({ "script": "…", "value": { "user": "size", "value": 1 } }));
        s.put(json!(9));
        assert!(!s.renew("tone", &user()) && s.renew("size", &user()));
        assert_eq!(s.number(0., 0.), 3.);
    }

    #[test]
    fn moves_along_its_keys() {
        let clock = Rc::new(Cell::new(Clock::START));
        let clocks = Clocks::new(vec![clock.clone()]);
        let key = |frame: i32, value: i32, on: bool| json!({ "frame": frame, "value": value, "back": { "enabled": on, "x": -1, "y": 0 }, "front": { "enabled": on, "x": 1, "y": 0 } });
        let make = |mode: &str, on: bool, relative: bool| {
            let v = json!({ "value": 5, "animation": { "clock": 0, "relative": relative, "c0": [key(0, 0, on), key(10, 100, on)],
                "options": { "fps": 10, "length": 20, "mode": mode } } });
            Setting::read(&v, &User::new(), &clocks)
        };
        let near = |a: f32, b: f32| assert!((a - b).abs() < 0.01, "{a} {b}");
        near(make("loop", false, false).number(0.25, 0.), 25.);
        near(make("loop", true, false).number(0.25, 0.), 15.625);
        near(make("loop", true, false).number(0.5, 0.), 50.);
        near(make("loop", true, true).number(2., 0.), 5.);
        near(make("single", true, false).number(9., 0.), 100.);
        near(make("mirror", false, false).number(3.5, 0.), 50.);
        clock.set(Clock {
            frame: 5.,
            on: false,
            ..Clock::START
        });
        near(make("loop", false, false).number(7., 0.), 50.);
    }

    #[test]
    fn a_loop_can_lead_back_to_its_start() {
        let clocks = Clocks::new(vec![Rc::new(Cell::new(Clock::START))]);
        let v = json!({ "animation": { "clock": 0, "c0": [{ "frame": 0, "value": 0 }, { "frame": 5, "value": 10 }],
            "options": { "fps": 10, "length": 10, "mode": "loop", "wraploop": true } }, "value": 0 });
        let s = Setting::read(&v, &User::new(), &clocks);
        assert!((s.number(0.75, 0.) - 5.).abs() < 0.01);
    }
}
