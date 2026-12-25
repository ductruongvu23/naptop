//! What kind of wallpaper a file or folder is, and what its author lets people change.

use crate::dialogs::is_one_of;
use crate::scene::files::{Files, clean, from_folders, plain};
use crate::text::Lang;
use serde_json::{Map, Value};
use std::fs;
use std::io::ErrorKind;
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

pub fn open(path: &Path, lang: Lang) -> Result<Source, Problem> {
    open_with(path, lang, &|| crate::library::engine().is_some())
}

/// The file that makes a folder a wallpaper. The first one there counts.
const MANIFESTS: [&str; 4] = [
    "project.json",
    "naptop.json",
    "LivelyInfo.json",
    "index.html",
];

pub fn is_wallpaper(folder: &Path) -> bool {
    MANIFESTS.iter().any(|name| folder.join(name).is_file())
}

/// The title and the picture of a wallpaper of Wallpaper Engine, also of one that cannot be used.
pub fn label(folder: &Path) -> (String, Option<PathBuf>) {
    let project = read_json(&folder.join("project.json"), "").unwrap_or_default();
    let Some(obj) = project.as_object() else {
        return (folder_name(folder), None);
    };
    let preview = obj.get("preview").and_then(Value::as_str);
    let preview = preview.and_then(|p| existing_inside(folder, p));
    (title_or_dir(obj, "title", folder), preview)
}

fn open_with(path: &Path, lang: Lang, has_engine: &dyn Fn() -> bool) -> Result<Source, Problem> {
    let path = abs_path(path)?;
    if path.is_dir() {
        let manifest = MANIFESTS.iter().map(|name| path.join(name));
        return match manifest.enumerate().find(|(_, m)| m.is_file()) {
            Some((0, m)) => open_engine(&m, lang, has_engine, true),
            Some((1, m)) => open_naptop(&m),
            Some((2, m)) => open_lively(&m),
            Some((_, m)) => open_plain_html(&m),
            None => Err(Problem::Missing),
        };
    }
    if !path.is_file() {
        return Err(Problem::Missing);
    }

    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    if name.eq_ignore_ascii_case("project.json") {
        open_engine(&path, lang, has_engine, true)
    } else if name.eq_ignore_ascii_case("naptop.json") {
        open_naptop(&path)
    } else if name.eq_ignore_ascii_case("LivelyInfo.json") {
        open_lively(&path)
    } else if path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("html"))
    {
        open_html_or_manifest(&path, name, lang, has_engine)
    } else {
        open_plain_video(&path)
    }
}

fn strip_verbatim(path: PathBuf) -> PathBuf {
    let Some(s) = path.to_str() else {
        return path;
    };
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path
    }
}

fn abs_path(path: &Path) -> Result<PathBuf, Problem> {
    if !path.exists() {
        return Err(Problem::Missing);
    }
    let resolved = path
        .canonicalize()
        .or_else(|_| std::path::absolute(path))
        .map_err(|_| Problem::Unreadable)?;
    Ok(strip_verbatim(resolved))
}

fn read_json(path: &Path, label: &str) -> Result<Value, Problem> {
    let bytes = fs::read(path).map_err(|e| {
        if e.kind() == ErrorKind::NotFound {
            Problem::Missing
        } else {
            Problem::Unreadable
        }
    })?;
    serde_json::from_str(&plain(&bytes)).map_err(|_| Problem::Broken(label.to_string()))
}

fn folder_name(dir: &Path) -> String {
    dir.file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Naptop".to_string())
}

fn title_or_dir(obj: &Map<String, Value>, key: &str, dir: &Path) -> String {
    obj.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| folder_name(dir))
}

fn existing_inside(dir: &Path, raw: &str) -> Option<PathBuf> {
    let rel = clean(raw)?;
    let root = dir.canonicalize().ok()?;
    let full = root.join(Path::new(&rel)).canonicalize().ok()?;
    (full.starts_with(&root) && full.is_file()).then(|| strip_verbatim(full))
}

fn check_loose_file(dir: &Path, rel: &str) -> Result<(), Problem> {
    let candidate = dir.join(Path::new(rel));
    if !candidate.exists() {
        return Err(Problem::Missing);
    }
    let root = dir.canonicalize().map_err(|_| Problem::Missing)?;
    let full = candidate.canonicalize().map_err(|_| Problem::Missing)?;
    if !full.starts_with(&root) || !full.is_file() {
        return Err(Problem::Broken(rel.to_string()));
    }
    Ok(())
}

fn open_plain_video(path: &Path) -> Result<Source, Problem> {
    let dir = path.parent().unwrap_or(Path::new("")).to_path_buf();
    let file = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let title = path
        .file_stem()
        .or_else(|| path.file_name())
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    Ok(Source {
        path: path.to_path_buf(),
        kind: Kind::Video,
        maker: Maker::Plain,
        title,
        own: dir.clone(),
        dir,
        file,
        preview: None,
        items: Vec::new(),
    })
}

fn open_plain_html(path: &Path) -> Result<Source, Problem> {
    let dir = path.parent().unwrap_or(Path::new("")).to_path_buf();
    let file = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let title = if file.eq_ignore_ascii_case("index.html") {
        folder_name(&dir)
    } else {
        path.file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| folder_name(&dir))
    };
    Ok(Source {
        path: path.to_path_buf(),
        kind: Kind::Web,
        maker: Maker::Plain,
        title,
        own: dir.clone(),
        dir,
        file,
        preview: None,
        items: Vec::new(),
    })
}

fn manifest_names_file(path: &Path, field: &str, file_name: &str) -> bool {
    let Ok(val) = read_json(path, "") else {
        return false;
    };
    val.get(field)
        .and_then(Value::as_str)
        .and_then(clean)
        .is_some_and(|f| f.eq_ignore_ascii_case(file_name))
}

fn open_html_or_manifest(
    path: &Path,
    file_name: &str,
    lang: Lang,
    has_engine: &dyn Fn() -> bool,
) -> Result<Source, Problem> {
    if let Some(dir) = path.parent() {
        let project = dir.join("project.json");
        if project.is_file() && manifest_names_file(&project, "file", file_name) {
            return open_engine(&project, lang, has_engine, true);
        }
        let lively = dir.join("LivelyInfo.json");
        if lively.is_file() && manifest_names_file(&lively, "FileName", file_name) {
            return open_lively(&lively);
        }
    }
    open_plain_html(path)
}

fn open_naptop(path: &Path) -> Result<Source, Problem> {
    let val = read_json(path, "naptop.json")?;
    let Some(obj) = val.as_object() else {
        return Err(Problem::Broken("naptop.json".into()));
    };
    if !obj.get("layers").is_some_and(Value::is_array) {
        return Err(Problem::Broken("naptop.json".into()));
    }
    let dir = path.parent().unwrap_or(Path::new("")).to_path_buf();
    let preview = existing_inside(&dir, "preview.jpg");
    Ok(Source {
        path: path.to_path_buf(),
        kind: Kind::Scene,
        maker: Maker::Naptop,
        title: title_or_dir(obj, "title", &dir),
        own: dir.clone(),
        dir,
        file: "naptop.json".to_string(),
        preview,
        items: Vec::new(),
    })
}

fn dependency_id(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => {
            let t = s.trim();
            (!t.is_empty()).then(|| t.to_string())
        }
        Value::Number(n) => n.as_u64().map(|u| u.to_string()),
        _ => None,
    }
}

fn pkg_for(main_file: &str) -> String {
    Path::new(main_file)
        .with_extension("pkg")
        .to_string_lossy()
        .replace('\\', "/")
}

/// The `project.json` of a package of Wallpaper Engine, when it still lies next to it.
pub fn project_of(package: &Path) -> Option<PathBuf> {
    let project = package.with_file_name("project.json");
    let main = package.with_extension("json");
    let theirs = is_one_of(package, "*.pkg")
        && manifest_names_file(&project, "file", main.file_name()?.to_str()?);
    theirs.then_some(project)
}

fn open_engine(
    path: &Path,
    lang: Lang,
    has_engine: &dyn Fn() -> bool,
    allow_preset: bool,
) -> Result<Source, Problem> {
    let val = read_json(path, "project.json")?;
    let Some(obj) = val.as_object() else {
        return Err(Problem::Broken("project.json".into()));
    };
    let dir = path.parent().unwrap_or(Path::new("")).to_path_buf();

    let has_type = obj
        .get("type")
        .and_then(Value::as_str)
        .is_some_and(|s| !s.trim().is_empty());
    if !has_type
        && let Some(raw_dep) = obj.get("dependency")
        && let Some(preset) = obj.get("preset").and_then(Value::as_object)
    {
        if !allow_preset {
            return Err(Problem::Broken("preset".into()));
        }
        let Some(id) = dependency_id(raw_dep) else {
            return Err(Problem::Broken("dependency".into()));
        };
        if clean(&id).is_none() || id.contains(['/', '\\']) {
            return Err(Problem::Broken("dependency".into()));
        }
        let base_project = dir
            .parent()
            .map(|p| p.join(&id).join("project.json"))
            .filter(|p| p.is_file())
            .ok_or_else(|| Problem::NeedsBase(id.clone()))?;
        let mut base = open_engine(&base_project, lang, has_engine, false)?;
        base.path = path.to_path_buf();
        base.own = dir.clone();
        base.title = title_or_dir(obj, "title", &dir);
        base.preview = obj
            .get("preview")
            .and_then(Value::as_str)
            .and_then(|p| existing_inside(&dir, p));
        for item in &mut base.items {
            if let Some(override_val) = preset.get(&item.key)
                && !override_val.is_null()
            {
                item.default = coerce_value(&item.control, override_val, Maker::Engine);
            }
        }
        return Ok(base);
    }

    let kind_str = obj
        .get("type")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_default();
    let kind = match kind_str.as_str() {
        "video" => Kind::Video,
        "scene" => Kind::Scene,
        "web" => Kind::Web,
        "application" => return Err(Problem::Program),
        _ => return Err(Problem::Unsupported),
    };

    let raw_file = obj
        .get("file")
        .and_then(Value::as_str)
        .ok_or_else(|| Problem::Broken("file".into()))?;
    let file = clean(raw_file).ok_or_else(|| Problem::Broken(raw_file.to_string()))?;

    if kind == Kind::Scene {
        let mut files = Files::new(from_folders(vec![dir.clone()]));
        let pkg = pkg_for(&file);
        files.mount(&pkg).map_err(|_| Problem::Broken(pkg))?;
        if !files.has(&file) {
            return Err(Problem::Missing);
        }
        let scene_json = files
            .json(&file)
            .ok_or_else(|| Problem::Broken(file.clone()))?;
        let is_2d = scene_json
            .get("general")
            .and_then(|g| g.get("orthogonalprojection"))
            .is_some_and(|v| !v.is_null() && *v != false);
        if !is_2d {
            return Err(Problem::ThreeD);
        }
        if !has_engine() {
            return Err(Problem::NeedsEngine);
        }
    } else {
        check_loose_file(&dir, &file)?;
    }

    let preview = obj
        .get("preview")
        .and_then(Value::as_str)
        .and_then(|p| existing_inside(&dir, p));
    let items = parse_engine_items(obj, lang);

    Ok(Source {
        path: path.to_path_buf(),
        kind,
        maker: Maker::Engine,
        title: title_or_dir(obj, "title", &dir),
        own: dir.clone(),
        dir,
        file,
        preview,
        items,
    })
}

fn parse_engine_items(root: &Map<String, Value>, lang: Lang) -> Vec<Item> {
    let Some(general) = root.get("general").and_then(Value::as_object) else {
        return Vec::new();
    };
    let Some(props) = general.get("properties").and_then(Value::as_object) else {
        return Vec::new();
    };
    let loc = general.get("localization").and_then(Value::as_object);

    let mut entries: Vec<(f64, f64, usize, Item)> = Vec::new();
    for (written, (key, raw)) in props.iter().enumerate() {
        let Some(prop) = raw.as_object() else {
            continue;
        };
        let Some(kind) = prop.get("type").and_then(Value::as_str) else {
            continue;
        };
        let raw_text = prop.get("text").and_then(Value::as_str).unwrap_or("");
        let resolved_label = clean_text(&localize(raw_text, loc, lang));
        let condition = prop
            .get("condition")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();

        let (control, default) = match kind.trim().to_ascii_lowercase().as_str() {
            "bool" => {
                let val = prop.get("value").and_then(as_bool).unwrap_or(false);
                (Control::Switch, Value::Bool(val))
            }
            "slider" => {
                let min = prop.get("min").and_then(as_f64).unwrap_or(0.0);
                let max = prop.get("max").and_then(as_f64).unwrap_or(100.0).max(min);
                let step = slider_step(prop);
                let control = Control::Slider { min, max, step };
                let default = prop
                    .get("value")
                    .and_then(as_json_number)
                    .unwrap_or_else(|| default_slider_value(prop.get("min"), min, max));
                (control, default)
            }
            "combo" => {
                let options = parse_combo_options(prop, loc, lang);
                let control = Control::List(options);
                let default = prop
                    .get("value")
                    .filter(|v| !v.is_null())
                    .map(|v| coerce_value(&control, v, Maker::Engine))
                    .unwrap_or_else(|| first_option(&control));
                (control, default)
            }
            "color" => {
                let default = prop
                    .get("value")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .map(|s| Value::String(s.to_string()))
                    .unwrap_or_else(|| Value::String("1 1 1".into()));
                (Control::Color, default)
            }
            "textinput" => (Control::Text, value_or_empty_string(prop.get("value"))),
            "text" => {
                if resolved_label.is_empty() {
                    continue;
                }
                (Control::Note, Value::Null)
            }
            "group" => (Control::Heading, Value::Null),
            "file" => {
                let file_kind = if prop
                    .get("fileType")
                    .and_then(Value::as_str)
                    .is_some_and(|t| t.eq_ignore_ascii_case("video"))
                {
                    FileKind::Video
                } else {
                    FileKind::Picture
                };
                (
                    Control::File(file_kind),
                    value_or_empty_string(prop.get("value")),
                )
            }
            "scenetexture" => (
                Control::File(FileKind::PictureOrVideo),
                value_or_empty_string(prop.get("value")),
            ),
            "directory" => (Control::Folder, value_or_empty_string(prop.get("value"))),
            _ => continue,
        };

        let label = if resolved_label.is_empty() {
            key.clone()
        } else {
            resolved_label
        };
        let order = prop.get("order").and_then(as_f64).unwrap_or(f64::INFINITY);
        let index = prop.get("index").and_then(as_f64).unwrap_or(f64::INFINITY);
        entries.push((
            order,
            index,
            written,
            Item {
                key: key.clone(),
                label,
                control,
                default,
                condition,
            },
        ));
    }

    entries.sort_by(|a, b| {
        a.0.total_cmp(&b.0)
            .then_with(|| a.1.total_cmp(&b.1))
            .then_with(|| a.2.cmp(&b.2))
    });
    entries.into_iter().map(|(_, _, _, item)| item).collect()
}

fn slider_step(prop: &Map<String, Value>) -> f64 {
    if let Some(step) = prop.get("step").and_then(as_f64).filter(|&s| s > 0.0) {
        return step;
    }
    if prop.get("fraction").and_then(as_bool).unwrap_or(false) {
        let precision = prop
            .get("precision")
            .and_then(as_f64)
            .unwrap_or(2.0)
            .clamp(0.0, 9.0)
            .round() as i32;
        return 10_f64.powi(-precision);
    }
    1.0
}

fn default_slider_value(raw_min: Option<&Value>, min: f64, max: f64) -> Value {
    if min <= 0.0 && 0.0 <= max {
        Value::from(0)
    } else if let Some(n) = raw_min.and_then(as_json_number) {
        n
    } else {
        json_number(min)
    }
}

fn parse_combo_options(
    prop: &Map<String, Value>,
    loc: Option<&Map<String, Value>>,
    lang: Lang,
) -> Vec<(String, Value)> {
    let Some(arr) = prop.get("options").and_then(Value::as_array) else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|opt| {
            let o = opt.as_object()?;
            let value = o
                .get("value")
                .cloned()
                .unwrap_or_else(|| Value::String(String::new()));
            let raw_label = o.get("label").and_then(Value::as_str).unwrap_or("");
            let label = clean_text(&localize(raw_label, loc, lang));
            let label = if label.is_empty() {
                value_display(&value)
            } else {
                label
            };
            Some((label, value))
        })
        .collect()
}

fn value_display(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn first_option(control: &Control) -> Value {
    if let Control::List(opts) = control
        && let Some((_, v)) = opts.first()
    {
        return v.clone();
    }
    Value::String(String::new())
}

fn value_or_empty_string(v: Option<&Value>) -> Value {
    match v {
        Some(Value::Null) | None => Value::String(String::new()),
        Some(other) => other.clone(),
    }
}

fn coerce_value(control: &Control, v: &Value, maker: Maker) -> Value {
    match control {
        Control::Switch => Value::Bool(as_bool(v).unwrap_or(false)),
        Control::Slider { min, max, .. } => {
            as_json_number(v).unwrap_or_else(|| default_slider_value(None, *min, *max))
        }
        Control::List(opts) => opts
            .iter()
            .find(|(_, ov)| loose_eq(v, ov))
            .map(|(_, ov)| ov.clone())
            .or_else(|| opts.first().map(|(_, ov)| ov.clone()))
            .unwrap_or_else(|| Value::String(String::new())),
        Control::Color => match v {
            Value::String(s) if !s.trim().is_empty() => Value::String(s.clone()),
            _ => Value::String(if maker == Maker::Engine {
                "1 1 1".into()
            } else {
                "#ffffff".into()
            }),
        },
        Control::Text | Control::File(_) | Control::Folder => match v {
            Value::Null => Value::String(String::new()),
            other => other.clone(),
        },
        Control::Heading | Control::Note => Value::Null,
    }
}

fn lookup_loc<'a>(loc: &'a Map<String, Value>, code: &str, key: &str) -> Option<&'a str> {
    let table = loc
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(code))
        .and_then(|(_, v)| v.as_object())?;
    table
        .get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
}

fn localize(raw: &str, loc: Option<&Map<String, Value>>, lang: Lang) -> String {
    let key = raw.trim();
    if key.is_empty() {
        return String::new();
    }
    let primary = match lang {
        Lang::Vi => "vi-vn",
        Lang::En => "en-us",
    };
    if let Some(table) = loc
        && let Some(found) = lookup_loc(table, primary, key)
    {
        return found.to_string();
    }
    if key == "ui_browse_properties_scheme_color" {
        return match lang {
            Lang::Vi => "Màu chủ đạo".to_string(),
            Lang::En => "Scheme color".to_string(),
        };
    }
    if lang == Lang::Vi
        && let Some(table) = loc
        && let Some(found) = lookup_loc(table, "en-us", key)
    {
        return found.to_string();
    }
    if key.starts_with("ui_") {
        return humanize_ui_key(key);
    }
    raw.to_string()
}

fn humanize_ui_key(key: &str) -> String {
    let tail = key
        .find("properties_")
        .map(|i| &key[i + "properties_".len()..])
        .unwrap_or_else(|| key.strip_prefix("ui_").unwrap_or(key));
    let spaced = tail.replace('_', " ");
    let mut chars = spaced.trim().chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

fn clean_text(raw: &str) -> String {
    let mut no_tags = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(lt) = rest.find('<') {
        no_tags.push_str(&rest[..lt]);
        let after = &rest[lt + 1..];
        let starts_tag = after
            .as_bytes()
            .first()
            .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'/' || *b == b'!');
        if starts_tag && let Some(gt) = after.find('>') {
            let inside = &after[..gt];
            let tag = inside
                .trim_start_matches('/')
                .split(|c: char| c.is_ascii_whitespace() || c == '/')
                .next()
                .unwrap_or("");
            if matches!(
                tag.to_ascii_lowercase().as_str(),
                "br" | "p" | "div" | "hr" | "li" | "tr" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6"
            ) {
                no_tags.push(' ');
            }
            rest = &after[gt + 1..];
        } else {
            no_tags.push('<');
            rest = after;
        }
    }
    no_tags.push_str(rest);

    let mut decoded = String::with_capacity(no_tags.len());
    let mut s = no_tags.as_str();
    while let Some(amp) = s.find('&') {
        decoded.push_str(&s[..amp]);
        let tail = &s[amp..];
        let entities = [
            ("&nbsp;", " "),
            ("&amp;", "&"),
            ("&lt;", "<"),
            ("&gt;", ">"),
            ("&quot;", "\""),
            ("&#39;", "'"),
        ];
        if let Some((pat, rep)) = entities.iter().find(|(p, _)| tail.starts_with(p)) {
            decoded.push_str(rep);
            s = &tail[pat.len()..];
        } else {
            decoded.push('&');
            s = &tail[1..];
        }
    }
    decoded.push_str(s);
    decoded.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn lively_kind(v: Option<&Value>) -> Result<Kind, Problem> {
    let code = match v {
        Some(Value::Number(n)) => n.as_i64(),
        Some(Value::String(s)) => {
            let t = s.trim();
            if let Ok(n) = t.parse::<i64>() {
                Some(n)
            } else {
                return match t.to_ascii_lowercase().as_str() {
                    "web" | "webaudio" | "web_audio" | "web audio" => Ok(Kind::Web),
                    "video" => Ok(Kind::Video),
                    "url" | "videostream" | "video_stream" | "stream" => Err(Problem::Address),
                    "app" | "bizhawk" | "unity" | "godot" | "unityaudio" | "unity_audio" => {
                        Err(Problem::Program)
                    }
                    _ => Err(Problem::Unsupported),
                };
            }
        }
        _ => None,
    };
    match code {
        Some(1 | 2) => Ok(Kind::Web),
        Some(7) => Ok(Kind::Video),
        Some(3 | 10) => Err(Problem::Address),
        Some(0 | 4 | 5 | 6 | 9) => Err(Problem::Program),
        _ => Err(Problem::Unsupported),
    }
}

fn open_lively(path: &Path) -> Result<Source, Problem> {
    let val = read_json(path, "LivelyInfo.json")?;
    let Some(obj) = val.as_object() else {
        return Err(Problem::Broken("LivelyInfo.json".into()));
    };
    let kind = lively_kind(obj.get("Type"))?;
    if obj.get("IsAbsolutePath").and_then(as_bool).unwrap_or(false) {
        return Err(Problem::Unsupported);
    }

    let dir = path.parent().unwrap_or(Path::new("")).to_path_buf();
    let raw_file = obj
        .get("FileName")
        .and_then(Value::as_str)
        .ok_or_else(|| Problem::Broken("FileName".into()))?;
    let file = clean(raw_file).ok_or_else(|| Problem::Broken(raw_file.to_string()))?;
    check_loose_file(&dir, &file)?;

    let preview = obj
        .get("Thumbnail")
        .and_then(Value::as_str)
        .and_then(|p| existing_inside(&dir, p))
        .or_else(|| {
            obj.get("Preview")
                .and_then(Value::as_str)
                .and_then(|p| existing_inside(&dir, p))
        });
    let items = parse_lively_items(&dir);

    Ok(Source {
        path: path.to_path_buf(),
        kind,
        maker: Maker::Lively,
        title: title_or_dir(obj, "Title", &dir),
        own: dir.clone(),
        dir,
        file,
        preview,
        items,
    })
}

fn parse_lively_items(dir: &Path) -> Vec<Item> {
    let prop_path = dir.join("LivelyProperties.json");
    let Ok(Value::Object(props)) = read_json(&prop_path, "LivelyProperties.json") else {
        return Vec::new();
    };
    let mut items = Vec::new();
    for (key, raw) in &props {
        let Some(prop) = raw.as_object() else {
            continue;
        };
        let Some(kind) = prop.get("type").and_then(Value::as_str) else {
            continue;
        };
        let text_label = clean_text(prop.get("text").and_then(Value::as_str).unwrap_or(""));
        let (control, default, label) = match kind.trim().to_ascii_lowercase().as_str() {
            "slider" => {
                let min = prop.get("min").and_then(as_f64).unwrap_or(0.0);
                let max = prop.get("max").and_then(as_f64).unwrap_or(100.0).max(min);
                let step = prop
                    .get("step")
                    .and_then(as_f64)
                    .filter(|&s| s > 0.0)
                    .unwrap_or(1.0);
                let default = prop
                    .get("value")
                    .and_then(as_json_number)
                    .unwrap_or_else(|| default_slider_value(prop.get("min"), min, max));
                (Control::Slider { min, max, step }, default, text_label)
            }
            "textbox" => (
                Control::Text,
                value_or_empty_string(prop.get("value")),
                text_label,
            ),
            "dropdown" => {
                let options: Vec<(String, Value)> = prop
                    .get("items")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .enumerate()
                            .map(|(i, item)| (value_display(item), Value::from(i)))
                            .collect()
                    })
                    .unwrap_or_default();
                let idx = prop
                    .get("value")
                    .and_then(as_f64)
                    .filter(|&n| n >= 0.0 && n < options.len() as f64)
                    .map(|n| n as usize)
                    .unwrap_or(0);
                (Control::List(options), Value::from(idx), text_label)
            }
            "folderdropdown" => {
                let options = list_folder_dropdown(
                    dir,
                    prop.get("folder").and_then(Value::as_str),
                    prop.get("filter").and_then(Value::as_str),
                );
                let chosen = prop
                    .get("value")
                    .and_then(Value::as_str)
                    .and_then(|v| {
                        let name = Path::new(v)
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or(v);
                        options
                            .iter()
                            .find(|(opt, _)| opt.eq_ignore_ascii_case(name))
                            .map(|(_, val)| val.clone())
                    })
                    .or_else(|| options.first().map(|(_, val)| val.clone()))
                    .unwrap_or_else(|| Value::String(String::new()));
                (Control::List(options), chosen, text_label)
            }
            "color" => {
                let default = prop
                    .get("value")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .map(|s| Value::String(s.to_string()))
                    .unwrap_or_else(|| Value::String("#ffffff".into()));
                (Control::Color, default, text_label)
            }
            "checkbox" => (
                Control::Switch,
                Value::Bool(prop.get("value").and_then(as_bool).unwrap_or(false)),
                text_label,
            ),
            "label" => {
                let note = clean_text(prop.get("value").and_then(Value::as_str).unwrap_or(""));
                if note.is_empty() {
                    continue;
                }
                (Control::Note, Value::Null, note)
            }
            _ => continue,
        };
        let label = if label.is_empty() { key.clone() } else { label };
        items.push(Item {
            key: key.clone(),
            label,
            control,
            default,
            condition: String::new(),
        });
    }
    items
}

fn list_folder_dropdown(
    dir: &Path,
    folder: Option<&str>,
    filter: Option<&str>,
) -> Vec<(String, Value)> {
    let Some(rel) = folder.and_then(clean) else {
        return Vec::new();
    };
    let Ok(root) = dir.canonicalize() else {
        return Vec::new();
    };
    let Ok(sub) = root.join(Path::new(&rel)).canonicalize() else {
        return Vec::new();
    };
    if !sub.starts_with(&root) || !sub.is_dir() {
        return Vec::new();
    }
    let patterns: Vec<String> = filter
        .unwrap_or("*")
        .split(['|', ';'])
        .map(|p| p.trim().to_ascii_lowercase())
        .filter(|p| !p.is_empty())
        .collect();

    let Ok(read_dir) = fs::read_dir(&sub) else {
        return Vec::new();
    };
    let mut names: Vec<String> = read_dir
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let full = e.path().canonicalize().ok()?;
            if !full.starts_with(&root) || !full.is_file() {
                return None;
            }
            let name = e.file_name().to_str()?.to_string();
            let lower = name.to_ascii_lowercase();
            let ok = patterns.is_empty()
                || patterns
                    .iter()
                    .any(|p| p == "*" || p == "*.*" || glob_match(p, &lower));
            ok.then_some(name)
        })
        .collect();
    names.sort_by_key(|a| a.to_ascii_lowercase());
    names
        .into_iter()
        .map(|n| (n.clone(), Value::String(n)))
        .collect()
}

fn glob_match(pattern: &str, text: &str) -> bool {
    let (p, t) = (pattern.as_bytes(), text.as_bytes());
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star, mut match_ti) = (None, 0usize);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == b'?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == b'*' {
            star = Some(pi);
            pi += 1;
            match_ti = ti;
        } else if let Some(s) = star {
            pi = s + 1;
            match_ti += 1;
            ti = match_ti;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == b'*' {
        pi += 1;
    }
    pi == p.len()
}

fn as_f64(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64().filter(|x| x.is_finite()),
        Value::String(s) => s.trim().parse::<f64>().ok().filter(|x| x.is_finite()),
        _ => None,
    }
}

fn as_json_number(v: &Value) -> Option<Value> {
    match v {
        Value::Number(n) if n.as_f64().is_some_and(f64::is_finite) => {
            Some(Value::Number(n.clone()))
        }
        Value::String(s) => {
            let t = s.trim();
            if let Ok(i) = t.parse::<i64>() {
                Some(Value::from(i))
            } else {
                t.parse::<f64>()
                    .ok()
                    .filter(|x| x.is_finite())
                    .map(json_number)
            }
        }
        _ => None,
    }
}

fn json_number(n: f64) -> Value {
    serde_json::Number::from_f64(n)
        .map(Value::Number)
        .unwrap_or_else(|| Value::from(0))
}

fn as_bool(v: &Value) -> Option<bool> {
    match v {
        Value::Bool(b) => Some(*b),
        Value::Number(n) => n.as_f64().map(|x| x != 0.0),
        Value::String(s) => match s.trim().to_ascii_lowercase().as_str() {
            "true" | "1" => Some(true),
            "false" | "0" | "" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|x| x != 0.0 && !x.is_nan()),
        Value::String(s) => !s.is_empty(),
        Value::Null => false,
        Value::Array(_) | Value::Object(_) => true,
    }
}

fn js_number(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64().filter(|x| !x.is_nan()),
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        Value::String(s) => {
            let t = s.trim();
            if t.is_empty() {
                Some(0.0)
            } else {
                t.parse::<f64>().ok().filter(|x| !x.is_nan())
            }
        }
        Value::Null => Some(0.0),
        _ => None,
    }
}

fn strict_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        (Value::String(x), Value::String(y)) => x == y,
        (Value::Null, Value::Null) => true,
        _ => false,
    }
}

fn loose_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        (Value::String(x), Value::String(y)) => x == y,
        (Value::Null, Value::Null) => true,
        (Value::Bool(x), other) => loose_eq(&json_number(if *x { 1.0 } else { 0.0 }), other),
        (other, Value::Bool(y)) => loose_eq(other, &json_number(if *y { 1.0 } else { 0.0 })),
        (Value::Number(x), Value::String(_)) => x.as_f64() == js_number(b),
        (Value::String(_), Value::Number(y)) => js_number(a) == y.as_f64(),
        _ => false,
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Or,
    And,
    StrictEq,
    StrictNe,
    Eq,
    Ne,
    Le,
    Ge,
    Lt,
    Gt,
    Not,
    Minus,
    Plus,
    LParen,
    RParen,
    Bool(bool),
    Num(f64),
    Str(String),
    Ident(String),
}

fn tokenize(input: &str) -> Option<Vec<Tok>> {
    let mut out = Vec::new();
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        let rest = &input[i..];
        if rest.starts_with("===") {
            out.push(Tok::StrictEq);
            i += 3;
        } else if rest.starts_with("!==") {
            out.push(Tok::StrictNe);
            i += 3;
        } else if rest.starts_with("||") {
            out.push(Tok::Or);
            i += 2;
        } else if rest.starts_with("&&") {
            out.push(Tok::And);
            i += 2;
        } else if rest.starts_with("==") {
            out.push(Tok::Eq);
            i += 2;
        } else if rest.starts_with("!=") {
            out.push(Tok::Ne);
            i += 2;
        } else if rest.starts_with("<=") {
            out.push(Tok::Le);
            i += 2;
        } else if rest.starts_with(">=") {
            out.push(Tok::Ge);
            i += 2;
        } else if b == b'<' {
            out.push(Tok::Lt);
            i += 1;
        } else if b == b'>' {
            out.push(Tok::Gt);
            i += 1;
        } else if b == b'!' {
            out.push(Tok::Not);
            i += 1;
        } else if b == b'-' {
            out.push(Tok::Minus);
            i += 1;
        } else if b == b'+' {
            out.push(Tok::Plus);
            i += 1;
        } else if b == b'(' {
            out.push(Tok::LParen);
            i += 1;
        } else if b == b')' {
            out.push(Tok::RParen);
            i += 1;
        } else if b == b'"' || b == b'\'' {
            let quote = b as char;
            i += 1;
            let mut s = String::new();
            let mut closed = false;
            let mut chars = input[i..].char_indices();
            while let Some((off, ch)) = chars.next() {
                if ch == '\\' {
                    let (_, esc) = chars.next()?;
                    s.push(esc);
                } else if ch == quote {
                    i += off + ch.len_utf8();
                    closed = true;
                    break;
                } else {
                    s.push(ch);
                }
            }
            if !closed {
                return None;
            }
            out.push(Tok::Str(s));
        } else if b.is_ascii_digit()
            || (b == b'.' && bytes.get(i + 1).is_some_and(u8::is_ascii_digit))
        {
            let start = i;
            let mut seen_dot = false;
            while i < bytes.len() {
                if bytes[i].is_ascii_digit() {
                    i += 1;
                } else if bytes[i] == b'.' && !seen_dot {
                    seen_dot = true;
                    i += 1;
                } else {
                    break;
                }
            }
            let n = input[start..i].parse::<f64>().ok()?;
            out.push(Tok::Num(n));
        } else if b.is_ascii_alphabetic() || b == b'_' || b == b'$' {
            let start = i;
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'_' | b'$' | b'.'))
            {
                i += 1;
            }
            match &input[start..i] {
                "true" => out.push(Tok::Bool(true)),
                "false" => out.push(Tok::Bool(false)),
                ident => out.push(Tok::Ident(ident.to_string())),
            }
        } else {
            return None;
        }
    }
    Some(out)
}

const MAX_CONDITION_DEPTH: usize = 64;

struct Parser<'a> {
    tokens: &'a [Tok],
    pos: usize,
    depth: usize,
    value: &'a dyn Fn(&str) -> Option<Value>,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<&Tok> {
        self.tokens.get(self.pos)
    }

    fn next(&mut self) -> Option<&Tok> {
        let tok = self.tokens.get(self.pos)?;
        self.pos += 1;
        Some(tok)
    }

    fn parse_or(&mut self) -> Option<Value> {
        let mut left = self.parse_and()?;
        while self.peek() == Some(&Tok::Or) {
            self.pos += 1;
            let right = self.parse_and()?;
            left = Value::Bool(truthy(&left) || truthy(&right));
        }
        Some(left)
    }

    fn parse_and(&mut self) -> Option<Value> {
        let mut left = self.parse_eq()?;
        while self.peek() == Some(&Tok::And) {
            self.pos += 1;
            let right = self.parse_eq()?;
            left = Value::Bool(truthy(&left) && truthy(&right));
        }
        Some(left)
    }

    fn parse_eq(&mut self) -> Option<Value> {
        let mut left = self.parse_rel()?;
        while let Some(op @ (Tok::StrictEq | Tok::StrictNe | Tok::Eq | Tok::Ne)) =
            self.peek().cloned()
        {
            self.pos += 1;
            let right = self.parse_rel()?;
            let res = match op {
                Tok::StrictEq => strict_eq(&left, &right),
                Tok::StrictNe => !strict_eq(&left, &right),
                Tok::Eq => loose_eq(&left, &right),
                Tok::Ne => !loose_eq(&left, &right),
                _ => unreachable!(),
            };
            left = Value::Bool(res);
        }
        Some(left)
    }

    fn parse_rel(&mut self) -> Option<Value> {
        let mut left = self.parse_unary()?;
        while let Some(op @ (Tok::Lt | Tok::Gt | Tok::Le | Tok::Ge)) = self.peek().cloned() {
            self.pos += 1;
            let right = self.parse_unary()?;
            let res = match (&left, &right) {
                (Value::String(a), Value::String(b)) => match op {
                    Tok::Lt => a < b,
                    Tok::Gt => a > b,
                    Tok::Le => a <= b,
                    Tok::Ge => a >= b,
                    _ => unreachable!(),
                },
                _ => match (js_number(&left), js_number(&right)) {
                    (Some(a), Some(b)) => match op {
                        Tok::Lt => a < b,
                        Tok::Gt => a > b,
                        Tok::Le => a <= b,
                        Tok::Ge => a >= b,
                        _ => unreachable!(),
                    },
                    _ => false,
                },
            };
            left = Value::Bool(res);
        }
        Some(left)
    }

    fn parse_unary(&mut self) -> Option<Value> {
        if self.depth >= MAX_CONDITION_DEPTH {
            return None;
        }
        match self.peek() {
            Some(Tok::Not) => {
                self.pos += 1;
                self.depth += 1;
                let v = self.parse_unary();
                self.depth -= 1;
                Some(Value::Bool(!truthy(&v?)))
            }
            Some(Tok::Minus) => {
                self.pos += 1;
                self.depth += 1;
                let v = self.parse_unary();
                self.depth -= 1;
                Some(json_number(-js_number(&v?)?))
            }
            Some(Tok::Plus) => {
                self.pos += 1;
                self.depth += 1;
                let v = self.parse_unary();
                self.depth -= 1;
                Some(json_number(js_number(&v?)?))
            }
            _ => self.parse_primary(),
        }
    }

    fn parse_primary(&mut self) -> Option<Value> {
        match self.next()?.clone() {
            Tok::Bool(b) => Some(Value::Bool(b)),
            Tok::Num(n) => Some(json_number(n)),
            Tok::Str(s) => Some(Value::String(s)),
            Tok::Ident(ident) => {
                let name = if let Some(base) = ident.strip_suffix(".value") {
                    if base.is_empty() || base.contains('.') {
                        return None;
                    }
                    base
                } else if ident.contains('.') {
                    return None;
                } else {
                    ident.as_str()
                };
                (self.value)(name)
            }
            Tok::LParen => {
                if self.depth >= MAX_CONDITION_DEPTH {
                    return None;
                }
                self.depth += 1;
                let v = self.parse_or();
                self.depth -= 1;
                if self.next() != Some(&Tok::RParen) {
                    return None;
                }
                v
            }
            _ => None,
        }
    }
}

/// Whether an item is shown. `value` gives the current value of another item.
pub fn shown(condition: &str, value: &dyn Fn(&str) -> Option<Value>) -> bool {
    if condition.trim().is_empty() {
        return true;
    }
    let Some(tokens) = tokenize(condition) else {
        return true;
    };
    let mut parser = Parser {
        tokens: &tokens,
        pos: 0,
        depth: 0,
        value,
    };
    match parser.parse_or() {
        Some(v) if parser.pos == tokens.len() => truthy(&v),
        _ => true,
    }
}

pub fn color(value: &Value) -> [u8; 3] {
    let Some(raw) = value.as_str() else {
        return [255, 255, 255];
    };
    let s = raw.trim();
    if let Some(hex) = s.strip_prefix('#') {
        // A stranger's file can hold anything here, also letters of several bytes.
        let part = |from: usize, to: usize| {
            let digits = hex.get(from..to)?;
            u8::from_str_radix(digits, 16).ok()
        };
        let all = match hex.len() {
            6 => [part(0, 2), part(2, 4), part(4, 6)],
            3 => [part(0, 1), part(1, 2), part(2, 3)].map(|c| c.map(|c| c * 17)),
            _ => [None; 3],
        };
        return match all {
            [Some(r), Some(g), Some(b)] => [r, g, b],
            _ => [255, 255, 255],
        };
    }
    let mut nums = [0.0f64; 3];
    let mut parts = s.split_whitespace();
    for slot in &mut nums {
        let Some(p) = parts.next() else {
            return [255, 255, 255];
        };
        let Ok(n) = p.parse::<f64>() else {
            return [255, 255, 255];
        };
        if !n.is_finite() {
            return [255, 255, 255];
        }
        *slot = n;
    }
    if parts.next().is_some() {
        return [255, 255, 255];
    }
    let scale = if nums.iter().any(|&n| n > 1.0) {
        1.0
    } else {
        255.0
    };
    nums.map(|n| (n * scale).clamp(0.0, 255.0).round() as u8)
}

fn format_unit(c: u8) -> String {
    let s = format!("{:.5}", f64::from(c) / 255.0);
    let trimmed = s.trim_end_matches('0').trim_end_matches('.');
    trimmed.to_string()
}

/// A colour the way this maker writes it.
pub fn color_value(maker: Maker, rgb: [u8; 3]) -> Value {
    match maker {
        Maker::Engine => Value::String(format!(
            "{} {} {}",
            format_unit(rgb[0]),
            format_unit(rgb[1]),
            format_unit(rgb[2])
        )),
        Maker::Plain | Maker::Lively | Maker::Naptop => {
            Value::String(format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2]))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;

    fn folder(name: &str) -> PathBuf {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test-source")
            .join(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn pkg(files: &[(&str, &[u8])]) -> Vec<u8> {
        let text = |s: &str| [&(s.len() as u32).to_le_bytes()[..], s.as_bytes()].concat();
        let mut head = text("PKGV0019");
        head.extend((files.len() as u32).to_le_bytes());
        let mut body = Vec::new();
        for (n, content) in files {
            head.extend(text(n));
            head.extend((body.len() as u32).to_le_bytes());
            head.extend((content.len() as u32).to_le_bytes());
            body.extend(*content);
        }
        [head, body].concat()
    }

    fn open_ok(path: &Path, lang: Lang) -> Source {
        open_with(path, lang, &|| true).unwrap()
    }

    fn open_err(path: &Path, lang: Lang, has_engine: bool) -> Problem {
        open_with(path, lang, &|| has_engine).unwrap_err()
    }

    #[test]
    fn plain_video_and_html_and_folder_order() {
        let dir = folder("plain-and-order");
        let vid = dir.join("Biển đẹp.mp4");
        fs::write(&vid, b"not checked here").unwrap();
        let s = open_ok(&vid, Lang::Vi);
        assert_eq!((s.kind, s.maker), (Kind::Video, Maker::Plain));
        assert_eq!(s.title, "Biển đẹp");
        assert_eq!(s.file, "Biển đẹp.mp4");
        assert!(s.path.is_absolute());
        assert!(!s.path.to_string_lossy().starts_with(r"\\?\"));

        let html_dir = dir.join("My Page");
        fs::create_dir_all(&html_dir).unwrap();
        let index = html_dir.join("index.html");
        fs::write(&index, "<html></html>").unwrap();
        let s = open_ok(&html_dir, Lang::En);
        assert_eq!((s.kind, s.maker), (Kind::Web, Maker::Plain));
        assert_eq!(s.title, "My Page");
        assert_eq!(s.file, "index.html");

        let other_html = html_dir.join("clock.html");
        fs::write(&other_html, "<html></html>").unwrap();
        let s = open_ok(&other_html, Lang::En);
        assert_eq!(s.title, "clock");

        // Folder order: project.json > naptop.json > LivelyInfo.json > index.html
        fs::write(
            html_dir.join("LivelyInfo.json"),
            r#"{"Title":"Lively","FileName":"index.html","Type":1}"#,
        )
        .unwrap();
        assert_eq!(open_ok(&html_dir, Lang::En).maker, Maker::Lively);
        // Opening index.html next to LivelyInfo.json that names it uses LivelyInfo.json.
        assert_eq!(open_ok(&index, Lang::En).maker, Maker::Lively);
        // Opening clock.html which LivelyInfo.json does not name stays Plain.
        assert_eq!(open_ok(&other_html, Lang::En).maker, Maker::Plain);

        fs::write(
            html_dir.join("naptop.json"),
            r#"{"title":"Mine","layers":[]}"#,
        )
        .unwrap();
        assert_eq!(open_ok(&html_dir, Lang::En).maker, Maker::Naptop);

        fs::write(
            html_dir.join("project.json"),
            r#"{"title":"WE","type":"web","file":"index.html"}"#,
        )
        .unwrap();
        assert_eq!(open_ok(&html_dir, Lang::En).maker, Maker::Engine);
        assert_eq!(open_ok(&index, Lang::En).maker, Maker::Engine);

        let empty = dir.join("empty");
        fs::create_dir_all(&empty).unwrap();
        assert_eq!(open_err(&empty, Lang::En, true), Problem::Missing);
        assert_eq!(
            open_err(&dir.join("nope.mp4"), Lang::En, true),
            Problem::Missing
        );
    }

    #[test]
    fn engine_kinds_and_problems_and_packages() {
        let dir = folder("engine-kinds");

        // Video
        let v = dir.join("vid");
        fs::create_dir_all(&v).unwrap();
        fs::write(v.join("loop.mp4"), b"x").unwrap();
        fs::write(v.join("preview.jpg"), b"p").unwrap();
        fs::write(
            v.join("project.json"),
            "\u{feff}{\"title\":\"Rain\",\"type\":\"VIDEO\",\"file\":\"loop.mp4\",\"preview\":\"preview.jpg\"}",
        )
        .unwrap();
        let s = open_ok(&v, Lang::En);
        assert_eq!((s.kind, s.maker), (Kind::Video, Maker::Engine));
        assert_eq!(s.title, "Rain");
        assert!(s.preview.is_some());

        // 2D scene whose scene.json lives only inside scene.pkg
        let sc = dir.join("scene2d");
        fs::create_dir_all(&sc).unwrap();
        let scene_json = br#"{"general":{"orthogonalprojection":{"width":1920,"height":1080}}}"#;
        fs::write(sc.join("scene.pkg"), pkg(&[("scene.json", scene_json)])).unwrap();
        fs::write(
            sc.join("project.json"),
            r#"{"title":"2D","type":"Scene","file":"scene.json"}"#,
        )
        .unwrap();
        let s = open_ok(&sc, Lang::En);
        assert_eq!((s.kind, s.maker), (Kind::Scene, Maker::Engine));
        assert_eq!(open_err(&sc, Lang::En, false), Problem::NeedsEngine);

        // 3D scene: orthogonalprojection null, false or missing
        let sc3d = dir.join("scene3d");
        fs::create_dir_all(&sc3d).unwrap();
        fs::write(
            sc3d.join("project.json"),
            r#"{"title":"3D","type":"scene","file":"scene.json"}"#,
        )
        .unwrap();
        for general in [
            r#"{"orthogonalprojection":null}"#,
            r#"{"orthogonalprojection":false}"#,
            "{}",
        ] {
            let json = format!(r#"{{"general":{general}}}"#);
            fs::write(sc3d.join("scene.json"), json).unwrap();
            let problem = open_err(&sc3d, Lang::En, true);
            assert_eq!(problem, Problem::ThreeD, "{general}");
        }

        // Program & unsupported
        let app = dir.join("app");
        fs::create_dir_all(&app).unwrap();
        fs::write(
            app.join("project.json"),
            r#"{"type":"application","file":"a.exe"}"#,
        )
        .unwrap();
        assert_eq!(open_err(&app, Lang::En, true), Problem::Program);

        let unk = dir.join("unk");
        fs::create_dir_all(&unk).unwrap();
        fs::write(
            unk.join("project.json"),
            r#"{"type":"shader","file":"a.json"}"#,
        )
        .unwrap();
        assert_eq!(open_err(&unk, Lang::En, true), Problem::Unsupported);
    }

    #[test]
    fn a_package_alone_or_next_to_its_project() {
        use crate::library::{Trouble, unpack};
        let dir = folder("packages");
        let wallpapers = dir.join("Wallpapers");
        let scene = br#"{"general":{"orthogonalprojection":{"width":1920,"height":1080}}}"#;
        let whole = dir.join("mưa #1 100%");
        fs::create_dir_all(&whole).unwrap();
        let packed = |name: &str, main: &str| {
            fs::write(whole.join(name), pkg(&[(main, scene), ("a/b.tex", b"x")])).unwrap();
            whole.join(name)
        };

        let own = packed("Scene.PKG", "scene.json");
        assert_eq!(project_of(&own), None);
        let project = whole.join("project.json");
        fs::write(&project, r#"{"type":"scene","file":"scene.json"}"#).unwrap();
        assert_eq!(project_of(&own), Some(project));
        for other in ["rain.pkg", "scene.zip", "scene.json"] {
            assert_eq!(project_of(&whole.join(other)), None, "{other}");
        }

        for (name, main, title) in [
            ("scene.pkg", "scene.json", "mưa #1 100%"),
            ("gifscene.pkg", "gifscene.json", "mưa #1 100% 2"),
            ("biển đêm.pkg", "gifscene.json", "biển đêm"),
        ] {
            let made = unpack(&packed(name, main), &wallpapers).unwrap();
            let s = open_ok(&made, Lang::Vi);
            assert_eq!((s.kind, s.maker), (Kind::Scene, Maker::Engine));
            assert_eq!((s.title.as_str(), s.file.as_str()), (title, main));
            assert!(s.preview.is_none() && !s.main_file().exists());
            fs::write(made.join("preview.jpg"), b"p").unwrap();
            assert!(open_ok(&made, Lang::Vi).preview.is_some());
        }

        let other = packed("other.pkg", "models/scene.json");
        assert_eq!(unpack(&other, &wallpapers), Err(Trouble::Empty));
        let half = fs::read(packed("other.pkg", "scene.json")).unwrap();
        let half = &half[..half.len() - 1];
        for broken in [half, b"xar!\0\x1c\0\x01 for another system"] {
            fs::write(&other, broken).unwrap();
            assert!(matches!(unpack(&other, &wallpapers), Err(Trouble::Tool(_))));
        }
        assert_eq!(fs::read_dir(&wallpapers).unwrap().count(), 3);
    }

    #[test]
    fn engine_preset_overrides_base_and_rejects_chain() {
        let dir = folder("preset");
        let base = dir.join("111");
        let preset = dir.join("222");
        let chain = dir.join("333");
        let orphan = dir.join("444");
        for d in [&base, &preset, &chain, &orphan] {
            fs::create_dir_all(d).unwrap();
        }
        fs::write(base.join("index.html"), "<html/>").unwrap();
        fs::write(
            base.join("project.json"),
            r#"{
                "title": "Base",
                "type": "web",
                "file": "index.html",
                "general": {
                    "properties": {
                        "speed": { "type": "slider", "value": 1, "min": 0, "max": 10 },
                        "glow": { "type": "bool", "value": false }
                    }
                }
            }"#,
        )
        .unwrap();
        fs::write(preset.join("thumb.jpg"), b"t").unwrap();
        fs::write(
            preset.join("project.json"),
            r#"{
                "title": "Fast Glow",
                "preview": "thumb.jpg",
                "dependency": 111,
                "preset": { "speed": 7, "glow": true }
            }"#,
        )
        .unwrap();
        let s = open_ok(&preset, Lang::En);
        assert_eq!(s.title, "Fast Glow");
        assert_eq!(
            s.dir,
            Path::new(
                base.canonicalize()
                    .unwrap()
                    .to_string_lossy()
                    .trim_start_matches(r"\\?\")
            )
        );
        assert_eq!(
            s.own,
            Path::new(
                preset
                    .canonicalize()
                    .unwrap()
                    .to_string_lossy()
                    .trim_start_matches(r"\\?\")
            )
        );
        assert!(s.preview.as_ref().unwrap().starts_with(&s.own));
        let vals = s.values(&Map::new());
        assert_eq!(vals["speed"], json!(7));
        assert_eq!(vals["glow"], json!(true));

        // Base is itself a preset -> Broken
        fs::write(
            chain.join("project.json"),
            r#"{"title":"Chain","dependency":"222","preset":{}}"#,
        )
        .unwrap();
        assert!(matches!(
            open_err(&chain, Lang::En, true),
            Problem::Broken(_)
        ));

        // Missing base -> NeedsBase
        fs::write(
            orphan.join("project.json"),
            r#"{"title":"Orphan","dependency":"999999","preset":{}}"#,
        )
        .unwrap();
        assert_eq!(
            open_err(&orphan, Lang::En, true),
            Problem::NeedsBase("999999".into())
        );
    }

    #[test]
    fn engine_items_order_labels_and_messy_json() {
        let dir = folder("engine-items");
        fs::write(dir.join("index.html"), "<html/>").unwrap();
        fs::write(
            dir.join("project.json"),
            r#"{
                "title": "Messy",
                "type": "Web",
                "file": "index.html",
                "preview": "..\\escape.jpg",
                "general": {
                    "localization": {
                        "en-us": { "k_speed": "<b>Speed</b> &amp; Pace" },
                        "vi-vn": { "k_speed": "<b>Tốc độ</b> &amp; nhịp" }
                    },
                    "properties": {
                        "z_last": { "order": "20", "type": "textinput", "value": null },
                        "a_scheme": { "order": 1, "index": 0, "text": "ui_browse_properties_scheme_color", "type": "color", "value": null },
                        "b_align": { "order": 1, "index": 1, "text": "ui_browse_properties_alignment", "type": "combo", "value": "2", "options": [{"label": "One", "value": 1}, {"label": "Two", "value": 2}] },
                        "c_speed": { "order": 2, "text": "k_speed", "type": "slider", "min": "0", "max": "100", "fraction": true, "precision": "1", "value": "25" },
                        "d_frac_default": { "order": 3, "type": "slider", "fraction": true, "value": null, "min": 5, "max": 10 },
                        "e_note_empty": { "order": 4, "type": "text", "text": "   <b></b> &nbsp; " },
                        "f_note": { "order": 5, "type": "text", "text": "Hello<br>World &#39;ok&#39;" },
                        "g_vid": { "order": 6, "type": "file", "fileType": "video" },
                        "h_pic": { "order": 7, "type": "file" },
                        "i_tex": { "order": 8, "type": "scenetexture" },
                        "j_dir": { "order": 9, "type": "directory" },
                        "k_grp": { "order": 10, "type": "group", "text": "Head" },
                        "l_skip": { "order": 11, "type": "unknown_widget" }
                    }
                }
            }"#,
        )
        .unwrap();

        let s_vi = open_ok(&dir, Lang::Vi);
        assert!(s_vi.preview.is_none());
        let keys: Vec<&str> = s_vi.items.iter().map(|i| i.key.as_str()).collect();
        assert_eq!(
            keys,
            [
                "a_scheme",
                "b_align",
                "c_speed",
                "d_frac_default",
                "f_note",
                "g_vid",
                "h_pic",
                "i_tex",
                "j_dir",
                "k_grp",
                "z_last"
            ]
        );
        assert_eq!(s_vi.items[0].label, "Màu chủ đạo");
        assert_eq!(s_vi.items[0].default, json!("1 1 1"));
        assert_eq!(s_vi.items[1].label, "Alignment");
        assert_eq!(s_vi.items[1].default, json!(2));
        assert_eq!(s_vi.items[2].label, "Tốc độ & nhịp");
        assert_eq!(
            s_vi.items[2].control,
            Control::Slider {
                min: 0.0,
                max: 100.0,
                step: 0.1
            }
        );
        assert_eq!(s_vi.items[2].default, json!(25));
        assert_eq!(
            s_vi.items[3].control,
            Control::Slider {
                min: 5.0,
                max: 10.0,
                step: 0.01
            }
        );
        assert_eq!(s_vi.items[3].default, json!(5));
        assert_eq!(s_vi.items[4].label, "Hello World 'ok'");
        assert_eq!(s_vi.items[5].control, Control::File(FileKind::Video));
        assert_eq!(s_vi.items[6].control, Control::File(FileKind::Picture));
        assert_eq!(
            s_vi.items[7].control,
            Control::File(FileKind::PictureOrVideo)
        );
        assert_eq!(s_vi.items[8].control, Control::Folder);
        assert_eq!(s_vi.items[9].control, Control::Heading);
        assert_eq!(s_vi.items[10].label, "z_last");
        assert_eq!(s_vi.items[10].default, json!(""));

        let s_en = open_ok(&dir, Lang::En);
        assert_eq!(s_en.items[0].label, "Scheme color");
        assert_eq!(s_en.items[2].label, "Speed & Pace");

        // Missing general / null properties should not panic
        let bare = dir.join("bare");
        fs::create_dir_all(&bare).unwrap();
        fs::write(bare.join("a.mp4"), b"x").unwrap();
        fs::write(
            bare.join("project.json"),
            r#"{"type":"video","file":"a.mp4","general":{"properties":null}}"#,
        )
        .unwrap();
        assert!(open_ok(&bare, Lang::En).items.is_empty());
    }

    #[test]
    fn lively_types_safety_and_properties() {
        let dir = folder("lively");
        fs::write(dir.join("index.html"), "<html/>").unwrap();
        fs::write(dir.join("thumb.png"), b"t").unwrap();
        fs::write(dir.join("prev.gif"), b"p").unwrap();
        let imgs = dir.join("imgs");
        fs::create_dir_all(&imgs).unwrap();
        fs::write(imgs.join("b.png"), b"1").unwrap();
        fs::write(imgs.join("a.jpg"), b"2").unwrap();
        fs::write(imgs.join("readme.txt"), b"3").unwrap();

        fs::write(
            dir.join("LivelyInfo.json"),
            r#"{"Title":"Waves","FileName":"index.html","Type":"webaudio","Thumbnail":"thumb.png","Preview":"prev.gif","IsAbsolutePath":false}"#,
        )
        .unwrap();
        fs::write(
            dir.join("LivelyProperties.json"),
            r##"{
                "spd": { "type": "slider", "text": "Speed", "min": 0, "max": 10, "step": 0.5, "value": 3 },
                "msg": { "type": "textbox", "text": "Text", "value": "hi" },
                "mode": { "type": "dropdown", "text": "Mode", "items": ["A", "B"], "value": 1 },
                "bg": { "type": "folderDropdown", "text": "Bg", "folder": "imgs", "filter": "*.jpg|*.png", "value": "b.png" },
                "col": { "type": "color", "text": "Color", "value": "#112233" },
                "on": { "type": "checkbox", "text": "On", "value": true },
                "info": { "type": "label", "value": "Note text" },
                "btn": { "type": "button", "text": "Reset" }
            }"##,
        )
        .unwrap();

        let s = open_ok(&dir, Lang::En);
        assert_eq!((s.kind, s.maker), (Kind::Web, Maker::Lively));
        assert!(s.preview.as_ref().unwrap().ends_with("thumb.png"));
        let keys: Vec<&str> = s.items.iter().map(|i| i.key.as_str()).collect();
        assert_eq!(keys, ["spd", "msg", "mode", "bg", "col", "on", "info"]);
        assert_eq!(s.items[2].default, json!(1));
        assert_eq!(
            s.items[3].control,
            Control::List(vec![
                ("a.jpg".into(), json!("a.jpg")),
                ("b.png".into(), json!("b.png")),
            ])
        );
        assert_eq!(s.items[3].default, json!("b.png"));
        assert_eq!(s.items[6].control, Control::Note);
        assert_eq!(s.items[6].label, "Note text");

        // Unsupported / Program / Address / IsAbsolutePath / bad FileName
        for (body, expected) in [
            (r#"{"FileName":"a","Type":3}"#, Problem::Address),
            (r#"{"FileName":"a","Type":10}"#, Problem::Address),
            (r#"{"FileName":"a","Type":0}"#, Problem::Program),
            (r#"{"FileName":"a","Type":5}"#, Problem::Program),
            (r#"{"FileName":"a","Type":8}"#, Problem::Unsupported),
            (r#"{"FileName":"a","Type":11}"#, Problem::Unsupported),
            (
                r#"{"FileName":"index.html","Type":1,"IsAbsolutePath":true}"#,
                Problem::Unsupported,
            ),
        ] {
            let sub = dir.join("case");
            fs::create_dir_all(&sub).unwrap();
            fs::write(sub.join("LivelyInfo.json"), body).unwrap();
            assert_eq!(open_err(&sub, Lang::En, true), expected, "{body}");
        }

        for bad_file in [r"..\x.mp4", r"C:\x.mp4", "/x.mp4"] {
            let sub = dir.join("badfile");
            fs::create_dir_all(&sub).unwrap();
            fs::write(
                sub.join("LivelyInfo.json"),
                json!({"FileName": bad_file, "Type": 7}).to_string(),
            )
            .unwrap();
            assert!(
                matches!(open_err(&sub, Lang::En, true), Problem::Broken(_)),
                "{bad_file}"
            );
        }
    }

    #[test]
    fn naptop_wallpaper_checked_minimally() {
        let dir = folder("naptop");
        fs::write(dir.join("preview.jpg"), b"p").unwrap();
        fs::write(
            dir.join("naptop.json"),
            r#"{"naptop":1,"title":"Clock","layers":[]}"#,
        )
        .unwrap();
        let s = open_with(&dir, Lang::Vi, &|| false).unwrap();
        assert_eq!((s.kind, s.maker), (Kind::Scene, Maker::Naptop));
        assert_eq!(s.title, "Clock");
        assert!(s.preview.is_some());
        assert!(s.items.is_empty());

        fs::write(dir.join("naptop.json"), r#"{"title":"Bad"}"#).unwrap();
        assert!(matches!(
            open_err(&dir, Lang::Vi, false),
            Problem::Broken(_)
        ));
    }

    #[test]
    fn conditions_handle_js_operators_and_deep_nesting() {
        let get = |name: &str| match name {
            "a" => Some(json!(2)),
            "b" => Some(json!(false)),
            "c" => Some(json!(0.8)),
            "flag" => Some(json!(true)),
            "s" => Some(json!("2")),
            _ => None,
        };
        assert!(shown("", &get));
        assert!(shown("flag.value", &get));
        assert!(!shown("!flag.value", &get));
        assert!(shown("a.value == \"2\"", &get));
        assert!(shown("a.value == '2'", &get));
        assert!(shown("a.value == 2", &get));
        assert!(!shown("a.value === \"2\"", &get));
        assert!(shown("flag.value === true", &get));
        assert!(shown("s.value == 2", &get));
        assert!(shown("a.value != 1 && (b.value || c.value > 0.5)", &get));
        assert!(!shown("a.value != 1 && (b.value || c.value < 0.5)", &get));
        assert!(shown("missing.value == 1", &get));
        assert!(shown("??? not valid js ???", &get));

        let deep = format!("{}flag.value{}", "(".repeat(200), ")".repeat(200));
        assert!(shown(&deep, &get));
        let deep_not = format!("{}flag.value", "!".repeat(200));
        assert!(shown(&deep_not, &get));
    }

    #[test]
    fn colours_parse_and_round_trip() {
        assert_eq!(color(&json!("1 0 0.5")), [255, 0, 128]);
        assert_eq!(color(&json!("255 128 0")), [255, 128, 0]);
        assert_eq!(color(&json!("#1a2b3c")), [0x1a, 0x2b, 0x3c]);
        assert_eq!(color(&json!("#f0a")), [0xff, 0x00, 0xaa]);
        assert_eq!(color(&json!("garbage")), [255, 255, 255]);
        assert_eq!(color(&json!(null)), [255, 255, 255]);

        assert_eq!(
            color_value(Maker::Lively, [0x1a, 0x2b, 0x3c]),
            json!("#1a2b3c")
        );
        assert_eq!(color_value(Maker::Engine, [0, 51, 255]), json!("0 0.2 1"));
        for c in 0..=255u8 {
            let v = color_value(Maker::Engine, [c, c, c]);
            assert_eq!(color(&v), [c, c, c], "{c} -> {v}");
            for junk in ["#aéaéa", "#ééé", "#", "#12345g"] {
                assert_eq!(color(&json!(junk)), [255, 255, 255], "{junk}");
            }
        }
    }

    #[test]
    #[ignore]
    fn real_engine_wallpapers_open_without_panicking() {
        let folders = crate::library::engine_wallpapers();
        let (mut video, mut scene, mut web, mut items) = (0usize, 0usize, 0usize, 0usize);
        let (mut three_d, mut program, mut needs_base, mut missing, mut unsupported, mut broken) =
            (0usize, 0usize, 0usize, 0usize, 0usize, 0usize);
        for f in &folders {
            match open(f, Lang::En) {
                Ok(s) => {
                    match s.kind {
                        Kind::Video => video += 1,
                        Kind::Scene => scene += 1,
                        Kind::Web => web += 1,
                    }
                    items += s.items.len();
                }
                Err(Problem::ThreeD) => three_d += 1,
                Err(Problem::Program) => program += 1,
                Err(Problem::NeedsBase(_)) => needs_base += 1,
                Err(Problem::Missing) => missing += 1,
                Err(Problem::Unsupported) => unsupported += 1,
                Err(_) => broken += 1,
            }
        }
        println!(
            "wallpapers={} video={} scene={} web={} items={} three_d={} program={} needs_base={} missing={} unsupported={} broken={}",
            folders.len(),
            video,
            scene,
            web,
            items,
            three_d,
            program,
            needs_base,
            missing,
            unsupported,
            broken
        );
    }
}
