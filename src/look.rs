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
/// `smooth` is the number of samples per pixel or 0, `auto` lowers `size` on a weak card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    pub fps: u32,
    pub size: u32,
    pub smooth: u32,
    pub auto: bool,
}

impl Default for Look {
    fn default() -> Self {
        Look {
            fps: 30,
            size: 100,
            smooth: 0,
            auto: false,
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
    pub sound: bool,
    pub sensitivity: u32,
    pub update_check: bool,
}

impl Default for General {
    fn default() -> Self {
        General {
            only_that_display: false,
            battery: Battery::default(),
            level: Level::default(),
            custom: Look::default(),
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
    pub back: Option<String>,
    pub net: bool,
    pub set: Map<String, Value>,
}

impl Adjust {
    pub fn read(text: &str) -> Adjust {
        let v: Value = serde_json::from_str(text).unwrap_or_default();
        Adjust {
            fit: Fit::from_name(v["fit"].as_str().unwrap_or_default()),
            level: v["level"].as_u64().map(|n| Level::from_number(n as u32)),
            back: v["back"].as_str().filter(|s| !s.is_empty()).map(Into::into),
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
        if let Some(back) = &self.back {
            o.insert("back".into(), json!(back));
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
        self.level.unwrap_or(general.level).look(general.custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_match_the_table() {
        let custom = Look {
            fps: 15,
            size: 50,
            smooth: 4,
            auto: true,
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
            back: Some(r"D:\Video\Biển #1.mp4".into()),
            net: true,
            set: Map::new(),
        };
        a.set.insert("màu chữ".into(), json!("1 0.5 0"));
        assert_eq!(Adjust::read(&a.text()), a);
        assert_eq!(a.look(&General::default()).smooth, 4);
        assert_eq!(Adjust::default().look(&General::default()).fps, 30);
    }
}
