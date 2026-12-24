//! How wallpapers are drawn: graphics levels, how a picture covers the screen, and what the person
//! changed for one wallpaper.

use serde_json::{Map, Value, json};

/// Used when Windows does not say how often the display refreshes.
const USUAL_REFRESH: u32 = 60;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Level {
    Saving,
    #[default]
    Balanced,
    Nice,
    Max,
    Custom,
}

/// What a level means. `fps` 0 follows the display, `size` is a part of the screen in percent,
/// `smooth` is the number of samples per pixel or 0, `auto` lowers `size` on a weak card. With two
/// samples or more, wallpapers that ask for it also glow in colours brighter than white. `share` is
/// not part of a level: the most of the graphics card's time in percent, or 0 for all of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    pub fps: u32,
    pub size: u32,
    pub smooth: u32,
    pub auto: bool,
    pub share: u32,
}

impl Default for Look {
    fn default() -> Self {
        Look {
            fps: 30,
            size: 100,
            smooth: 0,
            auto: false,
            share: 0,
        }
    }
}

impl Level {
    pub const ALL: [Level; 5] = [
        Level::Saving,
        Level::Balanced,
        Level::Nice,
        Level::Max,
        Level::Custom,
    ];

    pub fn from_number(n: u32) -> Level {
        Level::ALL.get(n as usize).copied().unwrap_or_default()
    }

    pub fn number(self) -> u32 {
        self as u32
    }

    pub fn look(self, custom: Look) -> Look {
        let fixed = |fps, size, smooth, auto| Look {
            fps,
            size,
            smooth,
            auto,
            share: 0,
        };
        match self {
            Level::Saving => fixed(24, 75, 0, false),
            Level::Balanced => fixed(30, 100, 0, true),
            Level::Nice => fixed(60, 100, 2, false),
            Level::Max => fixed(0, 100, 4, false),
            Level::Custom => Look {
                auto: false,
                ..custom
            },
        }
    }
}

impl Look {
    pub const FPS: [u32; 5] = [15, 24, 30, 60, 0];
    pub const SIZE: [u32; 3] = [100, 75, 50];
    pub const SMOOTH: [u32; 3] = [0, 2, 4];

    /// Pictures per second on a display that refreshes `display` times.
    pub fn rate(self, display: u32) -> u32 {
        let display = if display == 0 { USUAL_REFRESH } else { display };
        if self.fps == 0 {
            display
        } else {
            self.fps.min(display)
        }
    }

    pub fn pixels(self, (w, h): (u32, u32)) -> (u32, u32) {
        let part = |x: u32| ((u64::from(x) * u64::from(self.size) + 50) / 100).max(1) as u32;
        (part(w), part(h))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fit {
    #[default]
    Cover,
    Contain,
    Stretch,
}

impl Fit {
    pub const ALL: [Fit; 3] = [Fit::Cover, Fit::Contain, Fit::Stretch];

    pub fn name(self) -> &'static str {
        match self {
            Fit::Cover => "cover",
            Fit::Contain => "contain",
            Fit::Stretch => "stretch",
        }
    }

    pub fn from_name(name: &str) -> Fit {
        Fit::ALL
            .into_iter()
            .find(|f| f.name() == name)
            .unwrap_or_default()
    }
}

/// The part of a video or picture that is left when it covers the whole screen: left, top, right and
/// bottom, from 0 to 1.
pub fn cover_crop(video: (u32, u32), screen: (u32, u32)) -> [f32; 4] {
    if video.0 == 0 || video.1 == 0 || screen.0 == 0 || screen.1 == 0 {
        return [0.0, 0.0, 1.0, 1.0];
    }
    let (lhs, rhs) = (
        u64::from(video.0) * u64::from(screen.1),
        u64::from(screen.0) * u64::from(video.1),
    );
    if lhs == rhs {
        [0.0, 0.0, 1.0, 1.0]
    } else if lhs > rhs {
        let m = (1.0 - rhs as f64 / lhs as f64) * 0.5;
        [m as f32, 0.0, (1.0 - m) as f32, 1.0]
    } else {
        let m = (1.0 - lhs as f64 / rhs as f64) * 0.5;
        [0.0, m as f32, 1.0, (1.0 - m) as f32]
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Battery {
    Run,
    #[default]
    Saver,
    Stop,
}

impl Battery {
    pub const ALL: [Battery; 3] = [Battery::Run, Battery::Saver, Battery::Stop];
}

/// The settings of the whole app that change how wallpapers play.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct General {
    /// A full-screen app stops only the display it is on.
    pub only_that_display: bool,
    pub battery: Battery,
    pub level: Level,
    pub custom: Look,
    pub limits: Limits,
    /// The graphics card for all wallpapers, as `cards.rs` names it. None is that of each display.
    pub card: Option<String>,
    pub sound: bool,
    pub sensitivity: u32,
    pub update_check: bool,
}

/// The most that Naptop may take of the PC. 0 is no limit, and for `memory` what Naptop finds right.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Limits {
    /// Threads of the processor, for all of Naptop together.
    pub threads: u32,
    /// Megabytes for each wallpaper.
    pub memory: u32,
    /// Per cent of the graphics card's time for each wallpaper.
    pub share: u32,
}

impl Limits {
    pub const MEMORY: [u32; 5] = [0, 512, 1024, 2048, 4096];
    pub const SHARE: [u32; 6] = [0, 75, 50, 30, 20, 10];

    /// What a person can pick on a processor with so many threads: each is half of the one before.
    pub fn threads_of(all: u32) -> Vec<u32> {
        let halves = std::iter::successors(Some(all / 2), |n| Some(n / 2));
        [0].into_iter()
            .chain(halves.take_while(|n| *n > 0))
            .collect()
    }
}

impl Default for General {
    fn default() -> Self {
        General {
            only_that_display: false,
            battery: Battery::default(),
            level: Level::default(),
            custom: Look::default(),
            limits: Limits::default(),
            card: None,
            sound: true,
            sensitivity: 100,
            update_check: true,
        }
    }
}

/// What the person changed for one wallpaper. `set` holds the author's own options.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Adjust {
    pub fit: Fit,
    pub level: Option<Level>,
    /// Another graphics card than for all wallpapers. An empty one is that of the display.
    pub card: Option<String>,
    pub back: Option<String>,
    /// The `naptop.json` with the layers that lie on top of it.
    pub top: Option<String>,
    pub net: bool,
    pub set: Map<String, Value>,
}

impl Adjust {
    pub fn read(text: &str) -> Adjust {
        let v: Value = serde_json::from_str(text).unwrap_or_default();
        let file = |v: &Value| v.as_str().filter(|s| !s.is_empty()).map(Into::into);
        Adjust {
            fit: Fit::from_name(v["fit"].as_str().unwrap_or_default()),
            level: v["level"].as_u64().map(|n| Level::from_number(n as u32)),
            card: v["card"].as_str().map(Into::into),
            back: file(&v["back"]),
            top: file(&v["top"]),
            net: v["net"].as_bool().unwrap_or(false),
            set: v["set"].as_object().cloned().unwrap_or_default(),
        }
    }

    /// Only what differs from the default, so an untouched wallpaper gives `{}`.
    pub fn text(&self) -> String {
        let mut o = Map::new();
        if self.fit != Fit::default() {
            o.insert("fit".into(), json!(self.fit.name()));
        }
        if let Some(level) = self.level {
            o.insert("level".into(), json!(level.number()));
        }
        if let Some(card) = &self.card {
            o.insert("card".into(), json!(card));
        }
        if let Some(back) = &self.back {
            o.insert("back".into(), json!(back));
        }
        if let Some(top) = &self.top {
            o.insert("top".into(), json!(top));
        }
        if self.net {
            o.insert("net".into(), json!(true));
        }
        if !self.set.is_empty() {
            o.insert("set".into(), Value::Object(self.set.clone()));
        }
        Value::Object(o).to_string()
    }

    pub fn look(&self, general: &General) -> Look {
        Look {
            share: general.limits.share,
            ..self.level.unwrap_or(general.level).look(general.custom)
        }
    }

    /// The card that a person picked for it, or None for that of the display.
    pub fn card<'a>(&'a self, general: &'a General) -> Option<&'a str> {
        let card = self.card.as_deref().or(general.card.as_deref());
        card.filter(|c| !c.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_shape_is_not_cropped() {
        assert_eq!(cover_crop((1920, 1080), (1920, 1080)), [0.0, 0.0, 1.0, 1.0]);
    }

    #[test]
    fn wide_video_loses_equal_left_and_right() {
        let [l, t, r, b] = cover_crop((1920, 1080), (1920, 1200));
        assert!((l - 0.05).abs() < 1e-6 && (r - 0.95).abs() < 1e-6 && t == 0.0 && b == 1.0);
    }

    #[test]
    fn portrait_video_loses_equal_top_and_bottom() {
        let [l, t, r, b] = cover_crop((1080, 1920), (1920, 1080));
        assert!(
            (t - 0.341_796_88).abs() < 1e-6
                && (b - 0.658_203_1).abs() < 1e-6
                && l == 0.0
                && r == 1.0
        );
    }

    #[test]
    fn unknown_size_is_shown_whole() {
        assert_eq!(cover_crop((0, 0), (1920, 1080)), [0.0, 0.0, 1.0, 1.0]);
    }

    #[test]
    fn levels_match_the_table() {
        let custom = Look {
            fps: 15,
            size: 50,
            smooth: 4,
            auto: true,
            share: 0,
        };
        let short = |l: Level| {
            let k = l.look(custom);
            (k.fps, k.size, k.smooth, k.auto)
        };
        assert_eq!(short(Level::Saving), (24, 75, 0, false));
        assert_eq!(short(Level::Balanced), (30, 100, 0, true));
        assert_eq!(short(Level::Nice), (60, 100, 2, false));
        assert_eq!(short(Level::Max), (0, 100, 4, false));
        assert_eq!(short(Level::Custom), (15, 50, 4, false));
        for l in Level::ALL {
            assert_eq!(Level::from_number(l.number()), l);
        }
        assert_eq!(Level::from_number(99), Level::Balanced);
    }

    #[test]
    fn rate_never_exceeds_the_display() {
        let at = |fps, display| {
            Look {
                fps,
                ..Look::default()
            }
            .rate(display)
        };
        assert_eq!((at(0, 120), at(30, 120), at(60, 50)), (120, 30, 50));
        assert_eq!((at(0, 0), at(60, 0)), (60, 60));
    }

    #[test]
    fn a_smaller_size_keeps_the_shape() {
        let at = |size, px| {
            Look {
                size,
                ..Look::default()
            }
            .pixels(px)
        };
        assert_eq!(at(75, (1920, 1200)), (1440, 900));
        assert_eq!(at(50, (1366, 768)), (683, 384));
        assert_eq!(at(100, (3840, 2160)), (3840, 2160));
        assert_eq!(at(50, (1, 0)), (1, 1));
    }

    #[test]
    fn changes_of_a_wallpaper_come_back() {
        assert_eq!(Adjust::default().text(), "{}");
        for junk in [
            "",
            "rác",
            "[1]",
            "null",
            r#"{"fit":3,"level":"x","set":[1]}"#,
        ] {
            assert_eq!(Adjust::read(junk), Adjust::default(), "{junk}");
        }
        let mut a = Adjust {
            fit: Fit::Contain,
            level: Some(Level::Max),
            card: Some(String::new()),
            back: Some(r"D:\Video\Biển #1.mp4".into()),
            top: Some(r"D:\Lớp #1\naptop.json".into()),
            net: true,
            set: Map::new(),
        };
        a.set.insert("màu chữ".into(), json!("1 0.5 0"));
        assert_eq!(Adjust::read(&a.text()), a);
        assert_eq!(a.look(&General::default()).smooth, 4);
        assert_eq!(Adjust::default().look(&General::default()).fps, 30);
    }

    #[test]
    fn a_card_for_one_wallpaper_goes_before_that_for_all() {
        let card = |one: Option<&str>, all: Option<&str>| {
            let general = General {
                card: all.map(Into::into),
                ..General::default()
            };
            let adjust = Adjust {
                card: one.map(Into::into),
                ..Adjust::default()
            };
            adjust.card(&general).map(String::from)
        };
        assert_eq!(card(None, None), None);
        assert_eq!(card(None, Some("a")).as_deref(), Some("a"));
        assert_eq!(card(Some("b"), Some("a")).as_deref(), Some("b"));
        assert_eq!(card(Some(""), Some("a")), None);
    }

    #[test]
    fn a_limit_is_half_of_the_one_before() {
        assert_eq!(Limits::threads_of(16), [0, 8, 4, 2, 1]);
        assert_eq!(Limits::threads_of(12), [0, 6, 3, 1]);
        assert_eq!(Limits::threads_of(1), [0]);
    }
}
