//! What kind of wallpaper a file or folder is, and what its author lets people change.

use crate::text::Lang;
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Video,
    Scene,
    Web,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Maker {
    Plain,
    Engine,
    Lively,
    Naptop,
}

#[derive(Clone, Debug)]
pub struct Source {
    /// The file the library remembers: a video, project.json, LivelyInfo.json, naptop.json or .html.
    pub path: PathBuf,
    pub kind: Kind,
    pub maker: Maker,
    pub title: String,
    /// The folder its files come from, and the main file in it, written with `/`.
    pub dir: PathBuf,
    pub file: String,
    /// The same as `dir`. For a preset of another wallpaper, the folder of the preset itself.
    pub own: PathBuf,
    pub preview: Option<PathBuf>,
    pub items: Vec<Item>,
}

/// Why a wallpaper cannot be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    Missing,
    ThreeD,
    Program,
    Address,
    Unsupported,
    NeedsEngine,
    NeedsBase(String),
    NeedsWebView,
    NeedsCodec(String),
    Unreadable,
    Broken(String),
}

/// One thing the author lets people change.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub key: String,
    pub label: String,
    pub control: Control,
    pub default: Value,
    pub condition: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Control {
    Heading,
    Note,
    Switch,
    Slider { min: f64, max: f64, step: f64 },
    List(Vec<(String, Value)>),
    Color,
    Text,
    File(FileKind),
    Folder,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    Any,
    Picture,
    Video,
    PictureOrVideo,
}

impl Source {
    pub fn main_file(&self) -> PathBuf {
        self.dir.join(&self.file)
    }

    /// The value of every item: what the person chose, or else the author's own.
    pub fn values(&self, chosen: &Map<String, Value>) -> Map<String, Value> {
        self.items
            .iter()
            .filter(|i| !matches!(i.control, Control::Heading | Control::Note))
            .map(|i| {
                let value = chosen.get(&i.key).unwrap_or(&i.default);
                (i.key.clone(), value.clone())
            })
            .collect()
    }
}

pub fn open(_path: &Path, _lang: Lang) -> Result<Source, Problem> {
    todo!()
}

/// Whether an item is shown. `value` gives the current value of another item.
pub fn shown(_condition: &str, _value: &dyn Fn(&str) -> Option<Value>) -> bool {
    todo!()
}

pub fn color(_value: &Value) -> [u8; 3] {
    todo!()
}

/// A colour the way this maker writes it.
pub fn color_value(_maker: Maker, _rgb: [u8; 3]) -> Value {
    todo!()
}
