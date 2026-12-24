//! Wallpapers made in Naptop: what the file `naptop.json` says, and what to start from.

use super::Trouble;
use super::files::clean;
use crate::text::Lang;
use serde_json::{Map, Value, json};
use std::path::Path;
use std::{fs, io};

pub const FILE: &str = "naptop.json";
pub const MOST_LAYERS: usize = 32;
/// The newest way of writing the file that this version understands.
const VERSION: u64 = 1;

pub const KINDS: [&str; 12] = [
    "video",
    "picture",
    "color",
    "clock",
    "dial",
    "date",
    "text",
    "song",
    "bars",
    "ring",
    "particles",
    "shader",
];
/// What a layer can react to, and what it changes then.
pub const CAUSES: [&str; 8] = [
    "bass",
    "mid",
    "treble",
    "volume",
    "mouse x",
    "mouse y",
    "time of day",
    "second",
];
pub const CHANGES: [&str; 5] = ["size", "opacity", "x", "y", "rotation"];

#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub name: String,
    /// All that the file says about it, except for its name.
    pub json: Map<String, Value>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Design {
    pub title: String,
    /// From the back to the front.
    pub layers: Vec<Layer>,
    /// The name of its script, which lies in the same folder.
    pub script: Option<String>,
}

/// Everything that a layer of this kind can say, with what it means when it does not. An empty
/// colour is the one that belongs to the kind.
pub fn usual(kind: &str) -> Option<Map<String, Value>> {
    let own = match kind {
        "video" | "picture" | "shader" => json!({ "file": "", "width": 100, "size": 100 }),
        "color" => {
            json!({ "color": "#1B2A41", "color2": "", "angle": 0, "width": 100, "size": 100 })
        }
        "clock" => json!({ "format": "24", "seconds": false, "font": "Segoe UI Light",
            "color": "#FFFFFF", "size": 18 }),
        "dial" => json!({ "marks": "hours", "seconds": true, "color": "#FFFFFF", "size": 40 }),
        "date" => json!({ "format": "dddd, d MMMM", "font": "Segoe UI", "color": "#FFFFFF",
            "size": 4 }),
        "text" => json!({ "text": "", "font": "Segoe UI", "color": "#FFFFFF", "size": 6 }),
        "song" => json!({ "font": "Segoe UI", "color": "#FFFFFF", "size": 4 }),
        "bars" => json!({ "count": 48, "color": "#5CC8FF", "width": 60, "size": 18 }),
        "ring" => json!({ "count": 72, "height": 40, "color": "#5CC8FF", "size": 50 }),
        "particles" => json!({ "kind": "snow", "amount": 50, "speed": 50, "color": "",
            "size": 100 }),
        _ => return None,
    };
    let mut all = json!({ "x": 50, "y": 50, "rotation": 0, "opacity": 100, "visible": true });
    if let (Value::Object(all), Value::Object(own)) = (&mut all, own) {
        all.extend(own);
    }
    match all {
        Value::Object(all) => Some(all),
        _ => None,
    }
}

/// The words that a value can be, when only a few make sense.
pub fn choices(kind: &str, key: &str) -> &'static [&'static str] {
    match (kind, key) {
        ("clock", "format") => &["24", "12"],
        ("dial", "marks") => &["none", "quarters", "hours", "minutes"],
        ("particles", "kind") => &["snow", "rain", "stars", "fireflies"],
        _ => &[],
    }
}

/// Both guides, each with its examples and the language that they are written in.
#[cfg(test)]
pub fn guides() -> [(&'static str, Vec<(&'static str, &'static str)>); 2] {
    let guides = [
        include_str!("../../docs/tu-tao-hinh-nen.md"),
        include_str!("../../docs/make-a-wallpaper.md"),
    ];
    guides.map(|text| {
        let fenced = text.split("\n```").skip(1).step_by(2);
        let parts = fenced.filter_map(|e| e.split_once('\n'));
        (text, parts.map(|(kind, e)| (kind.trim(), e)).collect())
    })
}

/// Red, green and blue from 0 to 1 out of `#RRGGBB`.
pub fn color(text: &str) -> Option<[f32; 3]> {
    let digits = text.strip_prefix('#').filter(|d| d.len() == 6)?;
    if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let n = u32::from_str_radix(digits, 16).ok()?;
    Some([16, 8, 0].map(|by| (n >> by & 255) as f32 / 255.))
}

impl Layer {
    pub fn new(name: &str, json: Value) -> Layer {
        Layer {
            name: name.into(),
            json: json.as_object().cloned().unwrap_or_default(),
        }
    }

    pub fn text(&self, key: &str) -> &str {
        self.json.get(key).and_then(Value::as_str).unwrap_or("")
    }

    pub fn kind(&self) -> &str {
        self.text("type")
    }

    /// What it says about everything that it can say.
    pub fn values(&self) -> Map<String, Value> {
        let mut all = usual(self.kind()).unwrap_or_default();
        for (key, v) in &mut all {
            if let Some(own) = self.json.get(key) {
                v.clone_from(own);
            }
        }
        if all.get("color").is_some_and(|c| c == "") {
            let own = match all.get("kind").and_then(Value::as_str) {
                Some("rain") => "#BFD9FF",
                Some("fireflies") => "#FFE08A",
                _ => "#FFFFFF",
            };
            all.insert("color".into(), json!(own));
        }
        all
    }

    pub fn reactions(&self) -> Vec<Reaction> {
        let list = self.json.get("react").and_then(Value::as_array);
        let one = |r: &Value| {
            let place = |key: &str, all: &[&str]| {
                let v = r[key].as_str()?;
                all.iter().position(|a| *a == v)
            };
            let by = r["by"].as_f64()? as f32;
            Some((place("to", &CAUSES)?, place("change", &CHANGES)?, by))
        };
        list.into_iter().flatten().filter_map(one).collect()
    }

    /// What is wrong with it, in words for its author.
    fn check(&self) -> Result<(), String> {
        let kind = self.kind();
        let usual = usual(kind).ok_or_else(|| {
            format!(
                "\"{kind}\" is no type of layer, there is only {}",
                KINDS.join(", ")
            )
        })?;
        for (key, u) in &usual {
            let Some(v) = self.json.get(key) else {
                continue;
            };
            let one_of = choices(kind, key);
            let (fits, wanted) = match u {
                Value::Number(_) => (v.is_number(), "a number".into()),
                Value::Bool(_) => (v.is_boolean(), "true or false".into()),
                _ if key.starts_with("color") => (
                    v.as_str()
                        .is_some_and(|c| color(c).is_some() || (c.is_empty() && u == "")),
                    "a color like \"#FFC48A\"".into(),
                ),
                _ if !one_of.is_empty() => (
                    v.as_str().is_some_and(|v| one_of.contains(&v)),
                    format!("one of {}", one_of.join(", ")),
                ),
                _ => (v.is_string(), "a text".into()),
            };
            if !fits {
                return Err(format!("\"{key}\" has to be {wanted}"));
            }
        }
        let react = self.json.get("react").unwrap_or(&Value::Null);
        if !react.is_null() && !react.is_array() {
            return Err("\"react\" has to be a list".into());
        }
        for r in react.as_array().into_iter().flatten() {
            for (key, all) in [("to", &CAUSES[..]), ("change", &CHANGES[..])] {
                if !r[key].as_str().is_some_and(|v| all.contains(&v)) {
                    return Err(format!(
                        "\"{key}\" in \"react\" has to be one of {}",
                        all.join(", ")
                    ));
                }
            }
            if !r["by"].is_number() {
                return Err("\"by\" in \"react\" has to be a number".into());
            }
        }
        Ok(())
    }
}

impl Design {
    pub fn read(text: &str) -> Result<Design, Trouble> {
        let trouble = |line, text: String| Trouble {
            file: FILE.into(),
            line,
            text,
        };
        // The last place where a layer is named, which is the wrong one of two.
        let line = |name: &str| {
            let at = text.rfind(&json!(name).to_string());
            at.map_or(0, |at| 1 + text[..at].matches('\n').count() as u32)
        };
        let v: Value = serde_json::from_str(text).map_err(|e| {
            let why = e.to_string();
            let why = why.split(" at line ").next().unwrap_or("");
            trouble(e.line() as u32, why.into())
        })?;
        if v["naptop"].as_u64().unwrap_or(VERSION) > VERSION {
            return Err(trouble(0, "made with a newer version of Naptop".into()));
        }
        let Some(list) = v["layers"].as_array() else {
            return Err(trouble(0, "\"layers\" has to be a list".into()));
        };
        if list.len() > MOST_LAYERS {
            let why = format!(
                "{} layers are too many, {MOST_LAYERS} is the most",
                list.len()
            );
            return Err(trouble(0, why));
        }
        let mut layers: Vec<Layer> = Vec::new();
        for (i, l) in list.iter().enumerate() {
            let name = l["name"].as_str().filter(|n| !n.trim().is_empty());
            let Some(name) = name else {
                return Err(trouble(0, format!("layer {} has no \"name\"", i + 1)));
            };
            if layers.iter().any(|l| l.name == name) {
                let why = format!("two layers have the name \"{name}\"");
                return Err(trouble(line(name), why));
            }
            let mut layer = Layer::new(name, l.clone());
            layer.json.shift_remove("name");
            layer
                .check()
                .map_err(|why| trouble(line(name), format!("layer \"{name}\": {why}")))?;
            layers.push(layer);
        }
        let script = v["script"].as_str().filter(|s| !s.is_empty());
        if script.is_some_and(|s| clean(s).is_none()) {
            return Err(trouble(
                0,
                "\"script\" has to be a file in the same folder".into(),
            ));
        }
        Ok(Design {
            title: v["title"].as_str().unwrap_or("").into(),
            layers,
            script: script.map(Into::into),
        })
    }

    pub fn text(&self) -> String {
        let layers = self.layers.iter().map(|l| {
            let mut all = Map::from_iter([("name".to_string(), json!(l.name))]);
            all.extend(l.json.clone());
            Value::Object(all)
        });
        let mut all = json!({ "naptop": VERSION, "title": self.title,
            "layers": layers.collect::<Vec<_>>() });
        if let Some(s) = &self.script {
            all["script"] = json!(s);
        }
        format!("{all:#}\n")
    }

    /// The videos, pictures and shaders that it uses.
    pub fn files(&self) -> Vec<String> {
        let files = self.layers.iter().map(|l| l.text("file"));
        files.filter(|f| !f.is_empty()).map(Into::into).collect()
    }
}

/// A day on the calendar. Weekday 0 is Sunday.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Date {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    pub weekday: u16,
}

/// Whole seconds since midnight, from a part of a day. The little on top is for parts that a number
/// cannot hold exactly.
pub fn seconds(day: f64) -> u32 {
    (day * 86400. + 1e-4) as u32 % 86400
}

pub fn clock(day: f64, twelve: bool, with_seconds: bool) -> String {
    let s = seconds(day);
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    let start = match twelve {
        true => format!("{}:{m:02}", (h + 11) % 12 + 1),
        false => format!("{h:02}:{m:02}"),
    };
    if with_seconds {
        format!("{start}:{s:02}")
    } else {
        start
    }
}

/// Writes a date the way `pattern` says: `d`, `dd`, `ddd`, `dddd`, `M` to `MMMM`, `yy` and `yyyy`.
/// Everything else stays, and so does what stands between two `'`.
pub fn date(pattern: &str, d: &Date, lang: Lang) -> String {
    const DAYS: [[&str; 7]; 2] = [
        [
            "Chủ Nhật",
            "Thứ Hai",
            "Thứ Ba",
            "Thứ Tư",
            "Thứ Năm",
            "Thứ Sáu",
            "Thứ Bảy",
        ],
        [
            "Sunday",
            "Monday",
            "Tuesday",
            "Wednesday",
            "Thursday",
            "Friday",
            "Saturday",
        ],
    ];
    const SHORT: [&str; 7] = ["CN", "T2", "T3", "T4", "T5", "T6", "T7"];
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let vi = lang == Lang::Vi;
    let weekday = usize::from(d.weekday % 7);
    let month = MONTHS[usize::from(d.month.clamp(1, 12)) - 1];
    let day = DAYS[usize::from(!vi)][weekday];
    let mut out = String::new();
    let mut rest = pattern;
    while let Some(c) = rest.chars().next() {
        let n = match c {
            'd' | 'M' | 'y' => rest.len() - rest.trim_start_matches(c).len(),
            _ => c.len_utf8(),
        };
        match (c, n) {
            ('d', 1) => out += &d.day.to_string(),
            ('d', 2) => out += &format!("{:02}", d.day),
            ('d', 3) => out += if vi { SHORT[weekday] } else { &day[..3] },
            ('d', _) => out += day,
            ('M', 1) => out += &d.month.to_string(),
            ('M', 2) => out += &format!("{:02}", d.month),
            ('M', 3) if vi => out += &format!("thg {}", d.month),
            ('M', _) if vi => out += &format!("tháng {}", d.month),
            ('M', 3) => out += &month[..3],
            ('M', _) => out += month,
            ('y', 1 | 2) => out += &format!("{:02}", d.year % 100),
            ('y', _) => out += &d.year.to_string(),
            ('\'', _) => {
                let (inside, after) = rest[1..].split_once('\'').unwrap_or((&rest[1..], ""));
                out += inside;
                rest = after;
                continue;
            }
            _ => out.push(c),
        }
        rest = &rest[n..];
    }
    out
}

/// The first `n` of 128 numbers: how loud it is in as many steps from low to high, both sides together.
pub fn spectrum(levels: &[f32; 128], n: usize) -> Vec<f32> {
    let n = n.clamp(1, 128);
    let both = |i: usize| (levels[i.min(63)] + levels[64 + i.min(63)]) / 2.;
    let mut out = vec![0.; 128];
    for (i, x) in out.iter_mut().enumerate().take(n) {
        let (from, to) = (i * 64 / n, (i + 1) * 64 / n);
        *x = if n <= 64 {
            (from..to).map(both).fold(0., f32::max)
        } else {
            let at = ((i as f32 + 0.5) * 64. / n as f32 - 0.5).max(0.);
            let part = at.fract();
            both(at as usize) * (1. - part) + both(at as usize + 1) * part
        };
    }
    out
}

/// What layers and scripts can react to at this moment.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Moment {
    /// In the order of `CAUSES`. The mouse goes from -1 to 1 with 0 in the middle, the rest from
    /// 0 to 1.
    pub all: [f32; 8],
}

impl Moment {
    pub fn new(levels: &[f32; 128], mouse: [f32; 2], day: f64) -> Moment {
        // The bands go from 40 to 16000 Hz. Low is below 200 and high above 2000 Hz.
        let loudest = |from: usize, to: usize| {
            let side = |by: usize| {
                levels[from + by..to + by]
                    .iter()
                    .copied()
                    .fold(0., f32::max)
            };
            (side(0) + side(64)) / 2.
        };
        let (bass, mid, treble) = (loudest(0, 17), loudest(17, 42), loudest(42, 64));
        let minute = (day * 1440.).fract() as f32;
        Moment {
            all: [
                bass,
                mid,
                treble,
                (bass + mid + treble) / 3.,
                mouse[0] * 2. - 1.,
                mouse[1] * 2. - 1.,
                day as f32,
                minute,
            ],
        }
    }
}

/// One line of `react`: which cause, which change, and how much in per cent.
pub type Reaction = (usize, usize, f32);

/// How a layer stands after its reactions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stand {
    /// In per cent of the screen, from the top left corner.
    pub x: f32,
    pub y: f32,
    /// Times its size.
    pub grown: f32,
    /// 0 to 1.
    pub opacity: f32,
    /// In degrees, clockwise.
    pub rotation: f32,
}

impl Stand {
    pub fn new(values: &Map<String, Value>, react: &[Reaction], now: &Moment) -> Stand {
        let get = |key: &str| values.get(key).and_then(Value::as_f64).unwrap_or(0.) as f32;
        let mut s = Stand {
            x: get("x"),
            y: get("y"),
            grown: 1.,
            opacity: get("opacity") / 100.,
            rotation: get("rotation"),
        };
        for &(cause, change, by) in react {
            let by = now.all.get(cause).copied().unwrap_or(0.) * by;
            match CHANGES.get(change) {
                Some(&"size") => s.grown *= (1. + by / 100.).max(0.),
                Some(&"opacity") => s.opacity *= (1. + by / 100.).max(0.),
                Some(&"x") => s.x += by,
                Some(&"y") => s.y += by,
                Some(_) => s.rotation += by / 100. * 360.,
                None => {}
            }
        }
        s.opacity = s.opacity.clamp(0., 1.);
        s
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Template {
    ClockOnVideo,
    SoundWave,
    Snow,
    Empty,
}

pub fn template(which: Template, lang: Lang) -> Design {
    let say = |vi: &'static str, en: &'static str| if lang == Lang::Vi { vi } else { en };
    let night = |a: &str, b: &str| {
        let json = json!({ "type": "color", "color": a, "color2": b });
        Layer::new(say("Nền", "Background"), json)
    };
    let (title, layers) = match which {
        Template::ClockOnVideo => (
            say("Đồng hồ trên video", "Clock on a video"),
            vec![
                Layer::new("Video", json!({ "type": "video", "file": "" })),
                Layer::new(
                    say("Đồng hồ", "Clock"),
                    json!({ "type": "clock", "format": "24", "y": 40 }),
                ),
                Layer::new(say("Ngày", "Date"), json!({ "type": "date", "y": 53 })),
            ],
        ),
        Template::SoundWave => (
            say("Sóng nhạc", "Sound wave"),
            vec![
                night("#12122B", "#4B2A63"),
                Layer::new(
                    say("Thanh nhạc", "Bars"),
                    json!({ "type": "bars", "y": 60, "size": 40 }),
                ),
                Layer::new(
                    say("Tên bài hát", "Song"),
                    json!({ "type": "song", "y": 88, "size": 3 }),
                ),
            ],
        ),
        Template::Snow => (
            say("Tuyết rơi", "Snow"),
            vec![
                night("#0B1026", "#3A4A78"),
                Layer::new(
                    say("Tuyết", "Snow"),
                    json!({ "type": "particles", "kind": "snow" }),
                ),
            ],
        ),
        Template::Empty => (
            say("Nền mới", "New wallpaper"),
            vec![Layer::new(
                say("Màu", "Colour"),
                json!({ "type": "color", "color": "#1B2A41" }),
            )],
        ),
    };
    Design {
        title: title.into(),
        layers,
        script: None,
    }
}

macro_rules! sample {
    ($lang:expr, $name:literal) => {
        match $lang {
            Lang::Vi => include_str!(concat!("../templates/vi/", $name)),
            Lang::En => include_str!(concat!("../templates/en/", $name)),
        }
    };
}

/// A script and a shader to start from.
pub fn sample_script(lang: Lang) -> &'static str {
    sample!(lang, "script.js")
}

/// Another one for on top of a wallpaper, where the first one would find nothing to work on.
pub fn sample_shader(lang: Lang, over: bool) -> &'static str {
    match over {
        true => sample!(lang, "light.hlsl"),
        false => sample!(lang, "shader.hlsl"),
    }
}

/// Writes a web page that works at once, in the form that Lively uses as well.
pub fn page_template(folder: &Path, title: &str, lang: Lang) -> io::Result<()> {
    let safe = title.replace('&', "&amp;").replace('<', "&lt;");
    let page = sample!(lang, "index.html").replacen("TITLE", &safe, 1);
    let about = json!({ "AppVersion": "2.0.0.0", "Title": title, "Desc": "", "Author": "",
        "License": "", "Contact": "", "Type": 2, "FileName": "index.html", "Arguments": "" });
    fs::create_dir_all(folder)?;
    fs::write(folder.join("index.html"), page)?;
    fs::write(folder.join("LivelyInfo.json"), format!("{about:#}\n"))?;
    fs::write(
        folder.join("LivelyProperties.json"),
        sample!(lang, "LivelyProperties.json"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: &str = r##"{
  "naptop": 1,
  "title": "Đồng hồ trên biển",
  "layers": [
    { "name": "bien", "type": "video", "file": "D:\\Video\\bien.mp4" },
    { "name": "tuyet", "type": "particles", "kind": "snow", "amount": 40, "speed": 50 },
    { "name": "thanh-nhac", "type": "bars", "count": 48, "color": "#5CC8FF", "x": 50, "y": 88, "width": 60, "size": 18 },
    { "name": "dong-ho", "type": "clock", "format": "24", "font": "Segoe UI Light", "color": "#FFFFFF",
      "x": 50, "y": 40, "size": 18, "rotation": 0, "opacity": 100,
      "react": [{ "to": "bass", "change": "size", "by": 10 }] }
  ],
  "script": "script.js"
}"##;

    #[test]
    fn reads_the_example_and_writes_it_again() {
        let d = Design::read(EXAMPLE).unwrap();
        assert_eq!((d.title.as_str(), d.layers.len()), ("Đồng hồ trên biển", 4));
        assert_eq!(d.script.as_deref(), Some("script.js"));
        assert_eq!(d.files(), ["D:\\Video\\bien.mp4"]);
        assert_eq!(Design::read(&d.text()).unwrap(), d);
        assert_eq!(
            serde_json::from_str::<Value>(&d.text()).unwrap(),
            serde_json::from_str::<Value>(EXAMPLE).unwrap()
        );
        // What the file does not say has its usual value.
        let v = d.layers[1].values();
        assert_eq!((&v["y"], &v["visible"]), (&json!(50), &json!(true)));
        assert_eq!((&v["amount"], &v["color"]), (&json!(40), &json!("#FFFFFF")));
    }

    #[test]
    fn writes_times_and_dates() {
        let at = |h: u32, m: u32, s: u32| f64::from(h * 3600 + m * 60 + s) / 86400.;
        assert_eq!(clock(at(7, 42, 5), false, false), "07:42");
        assert_eq!(clock(at(7, 42, 5), true, true), "7:42:05");
        assert_eq!(clock(at(0, 0, 0), true, false), "12:00");
        assert_eq!(clock(at(12, 5, 0), true, false), "12:05");
        assert_eq!(clock(at(23, 59, 59), true, true), "11:59:59");
        for s in 0..86400 {
            assert_eq!(seconds(f64::from(s) / 86400.), s);
        }
        let d = Date {
            year: 2026,
            month: 12,
            day: 3,
            weekday: 4,
        };
        for (pattern, vi, en) in [
            (
                "dddd, d MMMM",
                "Thứ Năm, 3 tháng 12",
                "Thursday, 3 December",
            ),
            ("ddd dd/MM/yy", "T5 03/12/26", "Thu 03/12/26"),
            ("MMM yyyy", "thg 12 2026", "Dec 2026"),
            ("'ngày' d", "ngày 3", "ngày 3"),
            ("'d", "d", "d"),
            ("Năm: yyyy", "Năm: 2026", "Năm: 2026"),
        ] {
            assert_eq!(date(pattern, &d, Lang::Vi), vi);
            assert_eq!(date(pattern, &d, Lang::En), en);
        }
    }

    #[test]
    fn reacts_by_the_right_amount() {
        let mut levels = [0.; 128];
        (levels[2], levels[66]) = (1., 0.5);
        levels[50] = 0.4;
        let now = Moment::new(&levels, [0.75, 0.], 0.5 + 15. / 86400.);
        let near = |a: f32, b: f32| assert!((a - b).abs() < 1e-3, "{a} {b}");
        for (a, b) in now
            .all
            .iter()
            .zip([0.75, 0., 0.2, 0.95 / 3., 0.5, -1., 0.5, 0.25])
        {
            near(*a, b);
        }
        let base = json!({ "type": "text", "x": 40, "y": 60, "opacity": 50, "rotation": 10 });
        let mut l = Layer::new("a", base);
        let mut stand = |to: &str, change: &str, by: f64| {
            let react = json!([{ "to": to, "change": change, "by": by }]);
            l.json.insert("react".into(), react);
            assert_eq!(l.check(), Ok(()));
            Stand::new(&l.values(), &l.reactions(), &now)
        };
        let still = stand("mid", "size", 50.);
        assert_eq!((still.x, still.y, still.grown), (40., 60., 1.));
        assert_eq!((still.opacity, still.rotation), (0.5, 10.));
        near(stand("bass", "size", 20.).grown, 1.15);
        near(stand("bass", "size", -200.).grown, 0.);
        near(stand("bass", "opacity", 100.).opacity, 0.875);
        near(stand("bass", "opacity", 900.).opacity, 1.);
        near(stand("mouse x", "x", 4.).x, 42.);
        near(stand("mouse y", "y", 4.).y, 56.);
        near(stand("second", "rotation", 100.).rotation, 100.);
        near(stand("time of day", "rotation", 100.).rotation, 190.0625);
    }

    #[test]
    fn sorts_sound_into_any_number_of_steps() {
        let mut levels = [0.; 128];
        (levels[0], levels[64], levels[63]) = (1., 1., 0.5);
        for n in [1, 8, 48, 64, 100, 128] {
            let s = spectrum(&levels, n);
            assert_eq!(s.len(), 128);
            assert_eq!(s[0], 1., "{n}");
            assert!(s[n - 1] >= 0.25 && s[n..].iter().all(|x| *x == 0.), "{n}");
        }
    }

    fn with(layers: &str) -> Trouble {
        Design::read(&format!("{{\n\"layers\": [\n{layers}\n]}}")).unwrap_err()
    }

    #[test]
    fn says_clearly_what_is_wrong() {
        let many: Vec<String> = (0..33)
            .map(|i| format!(r#"{{"name":"{i}","type":"text"}}"#))
            .collect();
        for (layers, line, text) in [
            (many.join(",\n"), 0, "33 layers are too many"),
            (
                "{\"name\":\"a\",\"type\":\"text\"},\n{\"name\":\"a\",\"type\":\"dial\"}".into(),
                4,
                "two layers have the name \"a\"",
            ),
            (
                r#"{"name":"b","type":"movie"}"#.into(),
                3,
                "layer \"b\": \"movie\" is no type of layer",
            ),
            (r#"{"type":"text"}"#.into(), 0, "layer 1 has no \"name\""),
            (
                r#"{"name":"c","type":"clock","size":"big"}"#.into(),
                3,
                "layer \"c\": \"size\" has to be a number",
            ),
            (
                r#"{"name":"c","type":"clock","color":"red"}"#.into(),
                3,
                "a color like",
            ),
            (
                r#"{"name":"c","type":"clock","format":"13"}"#.into(),
                3,
                "one of 24, 12",
            ),
            (
                r#"{"name":"c","type":"text","react":[{"to":"moon","change":"x","by":1}]}"#.into(),
                3,
                "\"to\" in \"react\"",
            ),
            (r#"{"name":"c","type":"text",}"#.into(), 3, ""),
        ] {
            let t = with(&layers);
            assert_eq!((t.file.as_str(), t.line), (FILE, line), "{t:?}");
            assert!(t.text.contains(text), "{t:?}");
            assert!(!t.text.contains("at line"), "{t:?}");
        }
        for bad in [
            "[]",
            "{}",
            r#"{"naptop":2,"layers":[]}"#,
            r#"{"layers":[],"script":"../x.js"}"#,
        ] {
            assert!(Design::read(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn templates_are_right() {
        for lang in [Lang::Vi, Lang::En] {
            for which in [
                Template::ClockOnVideo,
                Template::SoundWave,
                Template::Snow,
                Template::Empty,
            ] {
                let d = template(which, lang);
                assert_eq!(Design::read(&d.text()).unwrap(), d);
            }
        }
        for kind in KINDS {
            let l = Layer::new("a", json!({ "type": kind }));
            assert_eq!(l.check(), Ok(()), "{kind}");
            let whole = Layer::new("a", Value::Object(l.values()));
            assert!(
                color(whole.text("color")).is_some() == l.values().contains_key("color"),
                "{kind}"
            );
        }
        assert_eq!(color("#FF8000"), Some([1., 128. / 255., 0.]));
        assert_eq!(
            [color("FF8000"), color("#FF80"), color("#GG8000")],
            [None; 3]
        );
    }

    #[test]
    fn the_page_is_one_that_naptop_opens() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-files/page");
        let _ = fs::remove_dir_all(&folder);
        for lang in [Lang::Vi, Lang::En] {
            page_template(&folder, "Nền <1> & \"2\"", lang).unwrap();
            let page = fs::read_to_string(folder.join("index.html")).unwrap();
            assert!(page.contains("<title>Nền &lt;1> &amp; \"2\"</title>"));
            let s = crate::source::open(&folder, lang).unwrap();
            assert_eq!(s.kind, crate::source::Kind::Web);
            assert_eq!(s.title, "Nền <1> & \"2\"");
            assert_eq!(s.items.len(), 2, "{:?}", s.items);
        }
    }
}
