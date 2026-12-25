use super::{
    Controller, Page, SettingsWindow, Tile, add, adjust, create, follow_list, on_ui, path_key,
    same_path,
};
use crate::background::Remote;
use crate::dialogs;
use crate::library::{self, Trouble};
use crate::limits::TOO_MUCH;
use crate::probe::{self, Thumb};
use crate::source::{self, Kind, Problem, Source};
use crate::state::Status;
use crate::text::{self, Lang};
use slint::{Image, Model, Rgb8Pixel, SharedPixelBuffer, SharedString, Timer};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;
use windows::Win32::Foundation::E_OUTOFMEMORY;

/// Files that are unpacked into Naptop's own folder. Everything else plays from where it is, also a
/// .pkg next to its `project.json`.
const PACKAGES: &str = "*.zip;*.naptop;*.pkg";
/// What stands for a whole folder.
const MANIFESTS: &str = "*.html;*.json";

pub const PLAY: char = '\u{E768}';
pub const PAUSE: char = '\u{E769}';
pub const MOON: char = '\u{E708}';

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Badge {
    pub text: String,
    pub icon: char,
    pub selected: bool,
}

/// Why a wallpaper was not added.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Why {
    Wallpaper(Problem),
    Package(Trouble),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Banner {
    None,
    /// The first wallpaper that could not be used, and how many more there are.
    Unusable {
        first: String,
        more: usize,
        why: Why,
    },
    NotSaved(i32),
    Unsupported(String),
}

/// What the banner says: its title, more words, and a button that opens a page.
pub(super) type Words = (String, String, Option<(&'static str, String)>);

impl Banner {
    pub(super) fn words(&self, lang: Lang) -> Words {
        let t = text::strings(lang);
        match self {
            Banner::None => Words::default(),
            Banner::Unusable { first, more, why } => {
                let title = match more {
                    0 => t.not_added.to_string(),
                    n => t.not_added_more.replace("{n}", &n.to_string()),
                };
                let title = title.replace("{file}", first);
                match why {
                    Why::Wallpaper(problem) => {
                        let reason = text::reason(problem, lang);
                        (title, reason.long, reason.link)
                    }
                    Why::Package(trouble) => (title, text::package(trouble, lang).into(), None),
                }
            }
            Banner::NotSaved(code) => {
                let code = format!("0x{:08X}", *code as u32);
                (t.not_saved.replace("{code}", &code), String::new(), None)
            }
            Banner::Unsupported(build) => (
                t.unsupported.to_string(),
                t.report.replace("{build}", build),
                None,
            ),
        }
    }
}

/// What the window knows about a wallpaper after its files were read.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Known {
    pub title: String,
    /// The file that its picture is made of.
    pub picture: Option<PathBuf>,
    pub problem: Option<Problem>,
}

impl Known {
    fn of(source: &Source) -> Known {
        let video = (source.kind == Kind::Video).then(|| source.main_file());
        Known {
            title: source.title.clone(),
            picture: source.preview.clone().or(video),
            problem: None,
        }
    }

    fn bad(path: &Path, problem: Problem) -> Known {
        Known {
            title: title_of(path),
            picture: None,
            problem: Some(problem),
        }
    }

    pub(super) fn read(path: &Path, lang: Lang) -> Known {
        match source::open(path, lang) {
            Ok(source) => Known::of(&source),
            Err(problem) => Known::bad(path, problem),
        }
    }
}

/// How to call a wallpaper that cannot be opened.
fn title_of(path: &Path) -> String {
    if path.is_dir() {
        return source::label(path).0;
    }
    match path.parent() {
        Some(folder) if dialogs::is_one_of(path, MANIFESTS) => source::label(folder).0,
        _ => tile_stem(&path.to_string_lossy()),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PendingRemove {
    pub path: String,
    pub folder: PathBuf,
    pub name: String,
}

pub(super) struct LibraryState {
    pub target_idx: usize,
    pub items: Vec<String>,
    pub slots: Vec<(Option<String>, Status)>,
    pub paused: bool,
    pub busy: bool,
    pub picking: bool,
    pub banner: Banner,
    pub unsupported_dismissed: bool,
    pub pending_remove: Option<PendingRemove>,
    pub known: HashMap<String, Known>,
    pub pictures: HashMap<String, Image>,
    /// The wallpapers whose picture was read or is being read.
    pub asked: HashSet<String>,
    /// The first and the last tile on the screen.
    pub seen: (usize, usize),
    pub wallpaper_thumbs: HashMap<String, Image>,
    pub tiles_model: Rc<slint::VecModel<Tile>>,
    pub pending_drops: Vec<String>,
    pub drop_flush_queued: bool,
}

impl LibraryState {
    pub(super) fn new(items: Vec<String>, slots: Vec<(Option<String>, Status)>) -> Self {
        Self {
            target_idx: 0,
            items,
            slots,
            paused: false,
            busy: false,
            picking: false,
            banner: Banner::None,
            unsupported_dismissed: false,
            pending_remove: None,
            known: HashMap::new(),
            pictures: HashMap::new(),
            asked: HashSet::new(),
            seen: (0, 0),
            wallpaper_thumbs: HashMap::new(),
            tiles_model: Rc::new(slint::VecModel::default()),
            pending_drops: Vec::new(),
            drop_flush_queued: false,
        }
    }
}

fn tile_stem(path: &str) -> String {
    let p = Path::new(path);
    p.file_stem()
        .or_else(|| p.file_name())
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string())
}

fn lower_component(c: &Component<'_>) -> Option<String> {
    match c {
        Component::Prefix(p) => Some(p.as_os_str().to_string_lossy().to_lowercase()),
        Component::RootDir => Some("\\".into()),
        Component::Normal(s) => Some(s.to_string_lossy().to_lowercase()),
        Component::CurDir => None,
        Component::ParentDir => Some("..".into()),
    }
}

/// If `wallpaper_path` lies inside `<data_dir>\Wallpapers\<folder>`, returns that folder.
pub(super) fn managed_wallpaper_folder(wallpaper_path: &Path, data_dir: &Path) -> Option<PathBuf> {
    let root = data_dir.join("Wallpapers");
    let root_parts: Vec<String> = root
        .components()
        .filter_map(|c| lower_component(&c))
        .collect();
    if root_parts.is_empty() || root_parts.iter().any(|p| p == "..") {
        return None;
    }

    let mut path_norm: Vec<(String, std::ffi::OsString)> = Vec::new();
    for c in wallpaper_path.components() {
        match c {
            Component::CurDir => continue,
            Component::ParentDir => return None,
            _ => {
                let low = lower_component(&c)?;
                path_norm.push((low, c.as_os_str().to_os_string()));
            }
        }
    }

    if path_norm.len() <= root_parts.len() {
        return None;
    }
    for (r, (p, _)) in root_parts.iter().zip(&path_norm) {
        if r != p {
            return None;
        }
    }

    let (_, child) = &path_norm[root_parts.len()];
    Some(root.join(child))
}

fn badge_icon_and_text(
    status: Status,
    display_num: Option<usize>,
    t: &text::Strings,
) -> Option<(char, String)> {
    let (icon, plain, numbered) = match status {
        Status::Playing => (PLAY, t.playing, t.playing_n),
        Status::Resting => (MOON, t.resting, t.resting_n),
        Status::UserPaused => (PAUSE, t.paused, t.paused_n),
        Status::Off | Status::Missing | Status::Failed(_) | Status::Unsupported => return None,
    };
    let text = match display_num {
        Some(n) => numbered.replace("{n}", &n.to_string()),
        None => plain.to_string(),
    };
    Some((icon, text))
}

pub fn badge(
    path: &str,
    target: Option<usize>,
    slots: &[(Option<String>, Status)],
    t: &text::Strings,
) -> Option<Badge> {
    if path.is_empty() || slots.is_empty() {
        return None;
    }

    let matches: Vec<(usize, Status)> = slots
        .iter()
        .enumerate()
        .filter_map(|(i, (assigned, status))| {
            let p = assigned.as_deref()?;
            if !same_path(p, path) {
                return None;
            }
            matches!(
                status,
                Status::Playing | Status::Resting | Status::UserPaused
            )
            .then_some((i, *status))
        })
        .collect();

    if matches.is_empty() {
        return None;
    }

    let (selected, chosen_idx, chosen_status, needs_number) = match target {
        Some(ti) => {
            if let Some(&(_, status)) = matches.iter().find(|&&(i, _)| i == ti) {
                (true, ti, status, false)
            } else {
                let (i, status) = matches
                    .iter()
                    .copied()
                    .find(|&(_, s)| s == Status::Playing)
                    .unwrap_or(matches[0]);
                (false, i, status, slots.len() > 1)
            }
        }
        None => {
            let all_agree =
                matches.len() == slots.len() && matches.iter().all(|&(_, s)| s == matches[0].1);
            let (i, status) = matches
                .iter()
                .copied()
                .find(|&(_, s)| s == Status::Playing)
                .unwrap_or(matches[0]);
            (true, i, status, !all_agree && slots.len() > 1)
        }
    };

    let display_num = needs_number.then_some(chosen_idx + 1);
    let (icon, text) = badge_icon_and_text(chosen_status, display_num, t)?;
    Some(Badge {
        text,
        icon,
        selected,
    })
}

pub(super) fn thumb_to_image(thumb: &Thumb) -> Image {
    let expected = (thumb.width as usize)
        .saturating_mul(thumb.height as usize)
        .saturating_mul(3);
    if thumb.width == 0 || thumb.height == 0 || thumb.rgb.len() != expected {
        return Image::default();
    }
    let buf =
        SharedPixelBuffer::<Rgb8Pixel>::clone_from_slice(&thumb.rgb, thumb.width, thumb.height);
    Image::from_rgb8(buf)
}

impl Controller {
    pub(super) fn target(&self) -> Option<usize> {
        if self.monitors.len() <= 1 {
            Some(0)
        } else if self.lib.target_idx < self.monitors.len() {
            Some(self.lib.target_idx)
        } else {
            None
        }
    }

    pub(super) fn targeted_monitor_indices(&self) -> Vec<usize> {
        if self.monitors.is_empty() {
            return Vec::new();
        }
        match self.target() {
            Some(i) if i < self.monitors.len() => vec![i],
            _ => (0..self.monitors.len()).collect(),
        }
    }

    pub(super) fn selected_wallpaper_thumb(&self) -> Image {
        let mon_idx = match self.target() {
            Some(i) if i < self.monitors.len() => i,
            _ => 0,
        };
        self.monitors
            .get(mon_idx)
            .and_then(|m| self.lib.wallpaper_thumbs.get(&m.id))
            .cloned()
            .unwrap_or_default()
    }

    pub(super) fn set_banner(&mut self, banner: Banner) {
        if self.lib.banner == banner {
            return;
        }
        self.lib.banner = banner;
        self.show_banner();
    }

    pub(super) fn show_banner(&self) {
        if let Some(win) = self.weak.upgrade() {
            let (title, body, link) = self.lib.banner.words(self.lang);
            win.set_error_title(title.into());
            win.set_error_text(body.into());
            win.set_error_link(link.map_or("", |l| l.0).into());
        }
    }

    pub(super) fn set_busy(&mut self, busy: bool) {
        self.lib.busy = busy;
        if let Some(win) = self.weak.upgrade() {
            win.set_busy(busy);
            win.set_to_try(0);
        }
    }

    pub(super) fn title(&self, path: &str) -> String {
        let known = self.lib.known.get(&path_key(path));
        known.map_or_else(|| title_of(Path::new(path)), |k| k.title.clone())
    }

    /// The wallpapers of the chosen display, or of all of them.
    pub(super) fn used(&self) -> Vec<String> {
        let slots = self.targeted_monitor_indices().into_iter();
        slots
            .filter_map(|i| self.lib.slots.get(i)?.0.clone())
            .collect()
    }

    /// The tile of a wallpaper. Tile 0 is Windows' own.
    pub(super) fn tile_of(&self, path: &str) -> Option<usize> {
        let at = self.lib.items.iter().position(|p| same_path(p, path));
        at.map(|i| i + 1)
    }

    pub(super) fn learn(&mut self, path: &str, known: Known) {
        self.lib.known.insert(path_key(path), known);
        self.sync_tiles();
    }

    pub(super) fn forget(&mut self, path: &str) {
        let key = path_key(path);
        self.lib.known.remove(&key);
        self.lib.pictures.remove(&key);
        self.lib.asked.remove(&key);
    }

    /// The tiles on the screen that need a picture, and the files to read it from.
    fn pictures_to_read(&mut self) -> Vec<(String, PathBuf)> {
        let (first, last) = self.lib.seen;
        let mut wanted = Vec::new();
        let on_screen = self.lib.items.iter().skip(first.saturating_sub(1));
        for path in on_screen.take(last + 1 - first) {
            let key = path_key(path);
            let known = self.lib.known.get(&key);
            if let Some(file) = known.and_then(|k| k.picture.clone())
                && self.lib.asked.insert(key.clone())
            {
                wanted.push((key, file));
            }
        }
        wanted
    }

    pub(super) fn record_save_error(&mut self, err: windows_core::Error) {
        self.set_banner(Banner::NotSaved(err.code().0));
    }

    pub(super) fn sync_remove_confirm(&self) {
        if let Some(win) = self.weak.upgrade() {
            let name = self
                .lib
                .pending_remove
                .as_ref()
                .map(|p| p.name.as_str())
                .unwrap_or("");
            win.set_remove_confirm_name(name.into());
        }
    }

    /// Starts removing tile `idx`. Asks first when the wallpaper lives in Naptop's own folder.
    /// Returns true if removal happened immediately.
    pub(super) fn request_remove(&mut self, idx: usize) -> bool {
        if idx == 0 {
            return false;
        }
        let Some(path) = self.lib.items.get(idx - 1).cloned() else {
            return false;
        };
        if let Some(data_dir) = (self.services.data_dir)()
            && let Some(folder) = managed_wallpaper_folder(Path::new(&path), &data_dir)
        {
            self.lib.pending_remove = Some(PendingRemove {
                name: self.title(&path),
                path,
                folder,
            });
            self.sync_remove_confirm();
            return false;
        }
        let top = self.top_folder(&path);
        self.finish_remove(&path, top.as_slice())
    }

    /// The folder of the layers that lie on top of a wallpaper.
    fn top_folder(&self, path: &str) -> Option<PathBuf> {
        let file = self.settings.adjust(path).top?;
        managed_wallpaper_folder(Path::new(&file), &(self.services.data_dir)()?)
    }

    pub(super) fn confirm_remove(&mut self, recycle_files: bool) -> bool {
        let Some(pending) = self.lib.pending_remove.take() else {
            return false;
        };
        self.sync_remove_confirm();
        let folders: Vec<PathBuf> = match recycle_files {
            true => {
                let top = self.top_folder(&pending.path);
                [pending.folder].into_iter().chain(top).collect()
            }
            false => Vec::new(),
        };
        self.finish_remove(&pending.path, &folders)
    }

    pub(super) fn cancel_remove(&mut self) {
        if self.lib.pending_remove.take().is_some() {
            self.sync_remove_confirm();
        }
    }

    fn finish_remove(&mut self, path: &str, recycle: &[PathBuf]) -> bool {
        if let Err(err) = self.settings.remove(path) {
            self.record_save_error(err);
            return false;
        }
        self.forget(path);
        self.lib.items = self.settings.library();
        for slot in &mut self.lib.slots {
            if slot.0.as_deref().is_some_and(|p| same_path(p, path)) {
                slot.0 = None;
                slot.1 = Status::Off;
            }
        }
        (self.services.notify_reload)();
        for folder in recycle {
            if let Err(err) = (self.services.recycle)(folder) {
                self.record_save_error(err);
            }
        }
        self.sync_tiles();
        true
    }

    pub(super) fn build_tile_list(&self) -> Vec<Tile> {
        let t = text::strings(self.lang);
        let target = self.target();
        let mut tiles = Vec::with_capacity(1 + self.lib.items.len());

        let win_selected = match target {
            Some(i) => self.lib.slots.get(i).is_some_and(|(v, _)| v.is_none()),
            None => self.lib.slots.iter().any(|(v, _)| v.is_none()),
        };
        tiles.push(Tile {
            name: SharedString::default(), // Rendered via @tr("Windows wallpaper") in Slint
            picture: self.selected_wallpaper_thumb(),
            badge: SharedString::default(),
            badge_icon: SharedString::default(),
            selected: win_selected,
            problem: SharedString::default(),
        });

        for path in &self.lib.items {
            let key = path_key(path);
            let known = self.lib.known.get(&key);
            let states = self.lib.slots.iter().filter_map(|(assigned, status)| {
                let same = assigned.as_deref().is_some_and(|p| same_path(p, path));
                same.then_some(*status)
            });
            let states: Vec<Status> = states.collect();
            let plays = states
                .iter()
                .any(|s| matches!(s, Status::Playing | Status::Resting | Status::UserPaused));
            let failed = states.iter().find_map(|s| match s {
                Status::Failed(code) => Some(*code),
                _ => None,
            });
            let why = known.and_then(|k| k.problem.clone());
            let missing = states
                .contains(&Status::Missing)
                .then_some(Problem::Missing);
            let problem = if plays {
                String::new()
            } else if let Some(why) = why {
                text::reason(&why, self.lang).short
            } else if failed.is_some_and(|c| [E_OUTOFMEMORY.0, TOO_MUCH.0].contains(&c)) {
                t.no_memory.to_string()
            } else if let Some(code) = failed {
                t.failed
                    .replace("{code}", &format!("0x{:08X}", code as u32))
            } else if let Some(why) = missing {
                text::reason(&why, self.lang).short
            } else {
                String::new()
            };

            let (badge_text, badge_icon, selected) = if !problem.is_empty() {
                (String::new(), String::new(), false)
            } else if let Some(b) = badge(path, target, &self.lib.slots, &t) {
                (b.text, b.icon.to_string(), b.selected)
            } else {
                let assigned_to_target = match target {
                    Some(i) => self
                        .lib
                        .slots
                        .get(i)
                        .and_then(|(v, _)| v.as_deref())
                        .is_some_and(|p| same_path(p, path)),
                    None => self
                        .lib
                        .slots
                        .iter()
                        .any(|(v, _)| v.as_deref().is_some_and(|p| same_path(p, path))),
                };
                (String::new(), String::new(), assigned_to_target)
            };

            // Until its files are read, the name of a folder's main file says nothing.
            let name = match known {
                Some(known) => known.title.clone(),
                None if dialogs::is_one_of(Path::new(path), MANIFESTS) => String::new(),
                None => tile_stem(path),
            };
            tiles.push(Tile {
                name: name.into(),
                picture: self.lib.pictures.get(&key).cloned().unwrap_or_default(),
                badge: badge_text.into(),
                badge_icon: badge_icon.into(),
                selected,
                problem: problem.into(),
            });
        }

        tiles
    }

    pub(super) fn sync_tiles(&self) {
        follow_list(&self.lib.tiles_model, self.build_tile_list());
    }

    pub(super) fn apply_to_target(&mut self, path: Option<&str>) {
        let indices = self.targeted_monitor_indices();
        for idx in indices {
            let id = self.monitors[idx].id.clone();
            if let Err(err) = self.settings.set_wallpaper(&id, path) {
                self.record_save_error(err);
                return;
            }
            if let Some(slot) = self.lib.slots.get_mut(idx) {
                slot.0 = path.map(str::to_string);
            }
        }
        if let Some(remote) = Remote::find() {
            if path.is_some() {
                remote.set_paused(false);
                self.lib.paused = false;
                if let Some(win) = self.weak.upgrade() {
                    win.set_paused(false);
                }
            }
            remote.reload();
        } else {
            super::ensure_background_running(); // it reads the new choice when it starts
        }
        self.sync_tiles();
    }
}

pub(super) fn schedule_quick_poll(ctrl: &Rc<RefCell<Controller>>) {
    let weak_ctrl = Rc::downgrade(ctrl);
    Timer::single_shot(Duration::from_millis(180), move || {
        if let Some(ctrl) = weak_ctrl.upgrade() {
            ctrl.borrow_mut().refresh_from_background();
        }
    });
}

pub(super) fn spawn_wallpaper_thumbs(monitor_ids: Vec<String>) {
    if monitor_ids.is_empty() {
        return;
    }
    std::thread::spawn(move || {
        for id in monitor_ids {
            if let Some(thumb) = probe::windows_wallpaper(&id).and_then(|wp| probe::thumbnail(&wp))
            {
                on_ui(move |ctrl| {
                    let mut c = ctrl.borrow_mut();
                    c.lib.wallpaper_thumbs.insert(id, thumb_to_image(&thumb));
                    c.sync_tiles();
                });
            }
        }
    });
}

/// Reads the files of the whole library, for their names, pictures and problems.
pub(super) fn read_library(ctrl: &Rc<RefCell<Controller>>) {
    let (ids, paths, lang) = {
        let c = ctrl.borrow();
        let ids = c.monitors.iter().map(|m| m.id.clone()).collect();
        (ids, c.lib.items.clone(), c.lang)
    };
    spawn_wallpaper_thumbs(ids);
    std::thread::spawn(move || {
        for path in paths {
            let known = Known::read(Path::new(&path), lang);
            on_ui(move |ctrl| {
                ctrl.borrow_mut().learn(&path, known);
                load_pictures(&ctrl);
            });
        }
    });
}

/// Reads the pictures that the tiles on the screen still need.
pub(super) fn load_pictures(ctrl: &Rc<RefCell<Controller>>) {
    let wanted = ctrl.borrow_mut().pictures_to_read();
    if wanted.is_empty() {
        return;
    }
    std::thread::spawn(move || {
        for (key, file) in wanted {
            let Some(thumb) = probe::thumbnail(&file.to_string_lossy()) else {
                continue;
            };
            on_ui(move |ctrl| {
                let mut c = ctrl.borrow_mut();
                // It may have been removed in the meantime.
                if c.lib.asked.contains(&key) {
                    c.lib.pictures.insert(key, thumb_to_image(&thumb));
                    c.sync_tiles();
                }
            });
        }
    });
}

/// The wallpapers that a file or folder stands for. A folder that is none itself stands for those
/// directly in it.
fn wallpapers_in(path: &Path) -> Vec<PathBuf> {
    if !path.is_dir() || source::is_wallpaper(path) {
        return vec![source::project_of(path).unwrap_or_else(|| path.to_path_buf())];
    }
    let usable = |p: &PathBuf| {
        let ends = |endings| dialogs::is_one_of(p, endings);
        if p.is_dir() {
            source::is_wallpaper(p)
        } else {
            ends(dialogs::VIDEOS) || ends(PACKAGES) || ends("*.html")
        }
    };
    let inside = std::fs::read_dir(path).into_iter().flatten().flatten();
    let mut found: Vec<PathBuf> = inside.map(|e| e.path()).filter(usable).collect();
    found.sort();
    found
}

/// Opens and tries out a wallpaper. Files that hold a whole folder are unpacked into `wallpapers`.
fn try_one(
    path: &Path,
    lang: Lang,
    wallpapers: Option<&Path>,
    plays: &dyn Fn(&Source, Lang) -> Result<(), Problem>,
) -> Result<Source, Why> {
    let open = |path: &Path| {
        let source = source::open(path, lang)?;
        plays(&source, lang).map(|()| source)
    };
    if !dialogs::is_one_of(path, PACKAGES) {
        return open(path).map_err(Why::Wallpaper);
    }
    let nowhere = || Why::Package(Trouble::Tool(String::new()));
    let folder = library::unpack(path, wallpapers.ok_or_else(nowhere)?).map_err(Why::Package)?;
    // Trying it out leaves a picture for the library in its folder, when it came without one.
    let again = open(&folder).and_then(|_| source::open(&folder, lang));
    again.map_err(|problem| {
        let _ = std::fs::remove_dir_all(&folder); // `unpack` made it just now.
        match problem {
            Problem::Missing => Why::Package(Trouble::Empty),
            other => Why::Wallpaper(other),
        }
    })
}

/// Tries out each wallpaper, adds the good ones and uses the first of them at once.
pub(super) fn import(ctrl: &Rc<RefCell<Controller>>, paths: Vec<String>) {
    if paths.is_empty() || ctrl.borrow().lib.busy {
        return;
    }
    let (lang, services) = {
        let mut c = ctrl.borrow_mut();
        c.set_busy(true);
        if matches!(c.lib.banner, Banner::Unusable { .. } | Banner::NotSaved(_)) {
            c.set_banner(Banner::None);
        }
        (c.lang, c.services.clone())
    };

    std::thread::spawn(move || {
        let wallpapers = (services.data_dir)().map(|d| d.join("Wallpapers"));
        let mut all = Vec::new();
        let mut bad = Vec::new();
        for path in paths {
            let path = PathBuf::from(path);
            let found = wallpapers_in(&path);
            if found.is_empty() {
                bad.push((title_of(&path), Why::Package(Trouble::Empty)));
            }
            all.extend(found);
        }
        let count = all.len() as i32;
        let mut used = false;
        for (i, path) in all.into_iter().enumerate() {
            on_ui(move |ctrl| {
                if let Some(win) = ctrl.borrow().weak.upgrade() {
                    win.set_trying(i as i32 + 1);
                    win.set_to_try(count);
                }
            });
            match try_one(&path, lang, wallpapers.as_deref(), &*services.plays) {
                Ok(source) => {
                    let first = !std::mem::replace(&mut used, true);
                    on_ui(move |ctrl| {
                        ctrl.borrow_mut().take(&source, first);
                        load_pictures(&ctrl);
                        if first {
                            adjust::follow(&ctrl);
                            schedule_quick_poll(&ctrl);
                        }
                    });
                }
                Err(why) => {
                    let name = match path.file_name() {
                        Some(n) if path.is_file() && !dialogs::is_one_of(&path, MANIFESTS) => {
                            n.to_string_lossy().into_owned()
                        }
                        _ => title_of(&path),
                    };
                    if let Why::Wallpaper(problem) = &why {
                        let known = Known::bad(&path, problem.clone());
                        on_ui(move |ctrl| ctrl.borrow_mut().refuse(&path, known));
                    }
                    bad.push((name, why));
                }
            }
        }
        on_ui(move |ctrl| {
            let mut c = ctrl.borrow_mut();
            c.set_busy(false);
            // That the library could not be saved is the worse news.
            if !matches!(c.lib.banner, Banner::NotSaved(_)) && !bad.is_empty() {
                let more = bad.len() - 1;
                let (first, why) = bad.swap_remove(0);
                c.set_banner(Banner::Unusable { first, more, why });
                if used {
                    c.show_used(); // The banner took some of the room.
                }
            }
        });
    });
}

impl Controller {
    /// Adds a wallpaper that plays.
    fn take(&mut self, source: &Source, apply: bool) {
        let path = source.path.to_string_lossy().into_owned();
        if let Err(err) = self.settings.add(&path) {
            self.record_save_error(err);
            return;
        }
        self.lib.items = self.settings.library();
        self.forget(&path); // Its files may have changed since they were read.
        self.learn(&path, Known::of(source));
        if apply {
            self.apply_to_target(Some(&path));
            self.show_used();
        }
    }

    /// Scrolls to the wallpaper that is used now.
    fn show_used(&self) {
        let tile = self.used().iter().find_map(|p| self.tile_of(p));
        if let (Some(win), Some(tile)) = (self.weak.upgrade(), tile) {
            win.set_show_tile(tile as i32);
        }
    }

    /// A wallpaper cannot be used. If it is in the library already, its tile says why.
    fn refuse(&mut self, path: &Path, known: Known) {
        let path = path.to_string_lossy();
        if self.tile_of(&path).is_some() {
            self.learn(&path, known);
        }
    }
}

pub(super) fn pick_files(ctrl: &Rc<RefCell<Controller>>) {
    let (owner, name) = {
        let mut c = ctrl.borrow_mut();
        if c.lib.busy || c.lib.picking {
            return;
        }
        c.lib.picking = true;
        (c.owner(), text::strings(c.lang).wallpapers)
    };
    std::thread::spawn(move || {
        let endings = [dialogs::VIDEOS, MANIFESTS, PACKAGES].join(";");
        let paths = dialogs::open(owner, &[(name, &endings)], true);
        on_ui(move |ctrl| {
            ctrl.borrow_mut().lib.picking = false;
            take_files(&ctrl, paths);
        });
    });
}

/// The person chose or dropped these files and folders.
pub(super) fn take_files(ctrl: &Rc<RefCell<Controller>>, paths: Vec<String>) {
    if paths.is_empty() || create::take_files(ctrl, &paths) {
        return;
    }
    if let Some(win) = ctrl.borrow().weak.upgrade()
        && !matches!(win.get_page(), Page::Library | Page::Adjust)
    {
        win.set_page(Page::Library);
    }
    import(ctrl, paths);
}

pub(super) fn wire(window: &SettingsWindow, ctrl: &Rc<RefCell<Controller>>) {
    {
        let c = ctrl.clone();
        window.on_add(move || {
            add::open(&c);
        });
    }

    {
        let c = ctrl.clone();
        window.on_open_create(move || create::open(&c, None));
    }

    {
        let c = ctrl.clone();
        window.on_open_adjust(move |idx| {
            if let Ok(idx) = usize::try_from(idx) {
                adjust::open(&c, idx);
            }
        });
    }

    {
        let c = ctrl.clone();
        window.on_choose(move |idx| {
            if idx < 0 {
                return;
            }
            let idx = idx as usize;
            if idx == 0 {
                c.borrow_mut().apply_to_target(None);
                adjust::follow(&c);
                schedule_quick_poll(&c);
                return;
            }
            let (path, tile) = {
                let c = c.borrow();
                let Some(path) = c.lib.items.get(idx - 1).cloned() else {
                    return;
                };
                (path, c.lib.tiles_model.row_data(idx))
            };
            if tile.is_some_and(|t| !t.problem.is_empty()) {
                import(&c, vec![path]); // Whatever was wrong may be fixed by now.
            } else {
                c.borrow_mut().apply_to_target(Some(&path));
                adjust::follow(&c);
                schedule_quick_poll(&c);
            }
        });
    }

    {
        let c = ctrl.clone();
        window.on_remove(move |idx| {
            if idx <= 0 {
                return;
            }
            let removed = c.borrow_mut().request_remove(idx as usize);
            if removed {
                adjust::follow(&c);
                schedule_quick_poll(&c);
            }
        });
    }

    {
        let c = ctrl.clone();
        window.on_confirm_remove_keep(move || {
            if c.borrow_mut().confirm_remove(false) {
                adjust::follow(&c);
                schedule_quick_poll(&c);
            }
        });
    }

    {
        let c = ctrl.clone();
        window.on_confirm_remove_recycle(move || {
            if c.borrow_mut().confirm_remove(true) {
                adjust::follow(&c);
                schedule_quick_poll(&c);
            }
        });
    }

    {
        let c = ctrl.clone();
        window.on_cancel_remove(move || {
            c.borrow_mut().cancel_remove();
        });
    }

    {
        let c = ctrl.clone();
        window.on_retarget(move |idx| {
            if idx < 0 {
                return;
            }
            {
                let mut borrow = c.borrow_mut();
                let max_idx = if borrow.monitors.len() <= 1 {
                    0
                } else {
                    borrow.monitors.len()
                };
                borrow.lib.target_idx = (idx as usize).min(max_idx);
                borrow.apply_header_and_banner();
                borrow.sync_tiles();
            }
            adjust::follow(&c);
        });
    }

    {
        let c = ctrl.clone();
        window.on_toggle_pause(move || {
            {
                let mut borrow = c.borrow_mut();
                let next = !borrow.lib.paused;
                borrow.lib.paused = next;
                if let Some(win) = borrow.weak.upgrade() {
                    win.set_paused(next);
                }
                if let Some(remote) = Remote::find() {
                    remote.set_paused(next);
                }
            }
            schedule_quick_poll(&c);
        });
    }

    {
        let c = ctrl.clone();
        window.on_dismiss_error(move || {
            let mut borrow = c.borrow_mut();
            if matches!(borrow.lib.banner, Banner::Unsupported(_)) {
                borrow.lib.unsupported_dismissed = true;
            }
            borrow.set_banner(Banner::None);
        });
    }

    {
        let c = ctrl.clone();
        window.on_open_error_link(move || {
            let c = c.borrow();
            if let (_, _, Some((_, page))) = c.lib.banner.words(c.lang) {
                super::settings::open_external(&page);
            }
        });
    }

    {
        let c = ctrl.clone();
        window.on_seen(move |first, last| {
            let at = |n: i32| usize::try_from(n).unwrap_or(0);
            c.borrow_mut().lib.seen = (at(first), at(last).max(at(first)));
            load_pictures(&c);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;
    use crate::ui::tests::{Scratch, test_services};
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    #[test]
    fn detects_wallpapers_inside_naptops_folder() {
        let data = Path::new(r"C:\AppData\Local\Naptop");
        assert_eq!(
            managed_wallpaper_folder(
                Path::new(r"C:\AppData\Local\Naptop\Wallpapers\dong-ho\naptop.json"),
                data
            ),
            Some(PathBuf::from(r"C:\AppData\Local\Naptop\Wallpapers\dong-ho"))
        );
        assert_eq!(
            managed_wallpaper_folder(
                Path::new(r"c:\appdata\local\naptop\wallpapers\MyPack\sub\index.html"),
                data
            ),
            Some(PathBuf::from(r"C:\AppData\Local\Naptop\Wallpapers\MyPack"))
        );
        assert_eq!(
            managed_wallpaper_folder(Path::new(r"C:\AppData\Local\Naptop\Wallpapers\solo"), data),
            Some(PathBuf::from(r"C:\AppData\Local\Naptop\Wallpapers\solo"))
        );
        // Outside or traversal must not be recycled.
        for outside in [
            r"D:\Videos\sea.mp4",
            r"C:\AppData\Local\Naptop\Web\offline",
            r"C:\AppData\Local\Naptop\Wallpapers",
            r"C:\AppData\Local\Naptop\Wallpapers\..\Other\a.mp4",
        ] {
            assert_eq!(
                managed_wallpaper_folder(Path::new(outside), data),
                None,
                "{outside}"
            );
        }
    }

    fn folder(name: &str) -> PathBuf {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-ui");
        let dir = dir.join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn design(folder: &Path, title: &str) {
        std::fs::create_dir_all(folder).unwrap();
        let text = json!({"naptop": 1, "title": title, "layers": []}).to_string();
        std::fs::write(folder.join("naptop.json"), text).unwrap();
    }

    const PLAYS: fn(&Source, Lang) -> Result<(), Problem> = |_, _| Ok(());

    #[test]
    fn a_folder_stands_for_the_wallpapers_in_it() {
        let dir = folder("found");
        design(&dir.join("Nền #1 100% đẹp"), "một");
        std::fs::create_dir_all(dir.join("ảnh")).unwrap();
        for name in [
            "biển.MP4",
            "trang.html",
            "gói.naptop",
            "mưa.pkg",
            "ghi chú.txt",
            "a.json",
        ] {
            std::fs::write(dir.join(name), "x").unwrap();
        }
        let names = |path: &Path| -> Vec<String> {
            let found = wallpapers_in(path).into_iter();
            found
                .map(|p| p.file_name().unwrap().to_string_lossy().into())
                .collect()
        };
        assert_eq!(
            names(&dir),
            [
                "Nền #1 100% đẹp",
                "biển.MP4",
                "gói.naptop",
                "mưa.pkg",
                "trang.html"
            ]
        );
        assert_eq!(names(&dir.join("Nền #1 100% đẹp")), ["Nền #1 100% đẹp"]);
        assert_eq!(names(&dir.join("ghi chú.txt")), ["ghi chú.txt"]);
        assert!(names(&dir.join("ảnh")).is_empty());
        // A package that still lies next to its project stands for the whole wallpaper.
        std::fs::write(dir.join("project.json"), r#"{"file":"mưa.json"}"#).unwrap();
        assert_eq!(names(&dir.join("mưa.pkg")), ["project.json"]);
    }

    #[test]
    fn packages_are_unpacked_and_leave_nothing_behind_when_they_do_not_play() {
        let dir = folder("package");
        let wallpapers = dir.join("Wallpapers");
        design(&dir.join("đồng hồ"), "Đồng hồ");
        let package = dir.join("đồng hồ.naptop");
        library::pack(&dir.join("đồng hồ"), &package).unwrap();
        let try_it = |plays| try_one(&package, Lang::Vi, Some(&wallpapers), plays);
        let left = || std::fs::read_dir(&wallpapers).unwrap().count();

        let source = try_it(&PLAYS).unwrap();
        assert_eq!(source.title, "Đồng hồ");
        assert_eq!(source.path, wallpapers.join("đồng hồ").join("naptop.json"));
        assert_eq!(left(), 1);

        let why = try_it(&|_, _| Err(Problem::Broken("script.js:3".into()))).unwrap_err();
        assert_eq!(why, Why::Wallpaper(Problem::Broken("script.js:3".into())));
        assert_eq!(left(), 1, "only the good one is left");

        std::fs::write(dir.join("rác.zip"), "PK rác").unwrap();
        let why = try_one(&dir.join("rác.zip"), Lang::Vi, Some(&wallpapers), &PLAYS);
        assert!(matches!(why, Err(Why::Package(_))), "{why:?}");
        assert_eq!(left(), 1);
    }

    #[test]
    fn many_new_wallpapers_do_not_hold_up_the_window() {
        let scratch = Scratch::new("ui_many");
        let dir = folder("many");
        for i in 0..40 {
            design(&dir.join(format!("nền {i:02}")), &format!("Nền {i:02}"));
        }
        let settings = Settings::open(scratch.key()).unwrap();
        let mut c = Controller::for_test(settings, test_services());
        c.lib.seen = (0, 14);
        let found = wallpapers_in(&dir);
        assert_eq!(found.len(), 40);
        for path in found {
            let source = try_one(&path, Lang::Vi, None, &PLAYS).unwrap();
            // Only this runs on the window's thread.
            let start = std::time::Instant::now();
            c.take(&source, false);
            c.pictures_to_read();
            let held = start.elapsed();
            assert!(held < Duration::from_millis(100), "{held:?}");
        }
        assert_eq!(c.lib.tiles_model.row_count(), 41);
        assert_eq!(c.lib.tiles_model.row_data(40).unwrap().name, "Nền 39");
        // Adding one again changes nothing.
        let source = try_one(&dir.join("nền 07"), Lang::Vi, None, &PLAYS).unwrap();
        c.take(&source, false);
        assert_eq!(c.lib.tiles_model.row_count(), 41);
    }

    #[test]
    fn tiles_say_what_is_wrong_and_read_pictures_only_once() {
        let scratch = Scratch::new("ui_tiles");
        let settings = Settings::open(scratch.key()).unwrap();
        for path in [r"D:\w\1\project.json", r"D:\video\sea.mp4"] {
            settings.add(path).unwrap();
        }
        let mut c = Controller::for_test(settings, test_services());
        c.lib.slots = vec![(Some(r"d:\W\1\project.json".into()), Status::Off)];
        let tile = |c: &Controller, i| c.lib.tiles_model.row_data(i).unwrap();
        c.sync_tiles();
        assert_eq!(
            tile(&c, 1).name,
            "",
            "the name of the main file says nothing"
        );
        assert_eq!(tile(&c, 2).name, "sea");

        let known = |problem| Known {
            title: "Thành phố".into(),
            picture: Some(r"D:\w\1\preview.jpg".into()),
            problem,
        };
        c.learn(
            r"D:\W\1\project.json",
            known(Some(Problem::NeedsBase("1".into()))),
        );
        assert_eq!(tile(&c, 1).name, "Thành phố");
        assert_eq!(tile(&c, 1).problem, "Thiếu nền gốc");
        // The base arrived in the meantime, and the wallpaper plays.
        c.lib.slots[0].1 = Status::Playing;
        c.sync_tiles();
        assert_eq!(tile(&c, 1).problem, "");
        c.lib.slots[0].1 = Status::Failed(-2147467259);
        c.learn(r"D:\w\1\project.json", known(None));
        assert_eq!(tile(&c, 1).problem, "Không phát được (0x80004005)");

        c.lib.seen = (1, 1);
        assert_eq!(c.pictures_to_read().len(), 1);
        assert!(c.pictures_to_read().is_empty());
        c.lib.seen = (0, 9);
        assert!(c.pictures_to_read().is_empty(), "sea.mp4 was not read yet");
        c.forget(r"D:\w\1\project.json");
        assert_eq!(c.tile_of(r"D:\VIDEO\sea.mp4"), Some(2));
    }

    #[test]
    fn removing_managed_wallpaper_asks_first_and_honors_all_three_choices() {
        let scratch = Scratch::new("ui_remove_managed");
        let s = Settings::open(scratch.key()).unwrap();
        let unmanaged = r"D:\Videos\sea.mp4";
        let managed_a = r"C:\FakeData\Naptop\Wallpapers\clock\naptop.json";
        let managed_b = r"C:\FakeData\Naptop\Wallpapers\snow\naptop.json";
        s.add(unmanaged).unwrap();
        s.add(managed_a).unwrap();
        s.add(managed_b).unwrap();
        let layers = |n: u32| PathBuf::from(format!(r"C:\FakeData\Naptop\Wallpapers\layers {n}"));
        for (n, path) in [unmanaged, managed_a, managed_b].into_iter().enumerate() {
            let file = layers(n as u32).join("naptop.json");
            let adjust = crate::look::Adjust {
                top: Some(file.to_string_lossy().into()),
                ..Default::default()
            };
            s.set_adjust(path, &adjust).unwrap();
        }

        let recycled = Arc::new(Mutex::new(Vec::<PathBuf>::new()));
        let mut services = test_services();
        services.data_dir = Arc::new(|| Some(PathBuf::from(r"C:\FakeData\Naptop")));
        {
            let recycled = recycled.clone();
            services.recycle = Arc::new(move |folder| {
                recycled.lock().unwrap().push(folder.to_path_buf());
                Ok(())
            });
        }

        let mut ctrl = Controller::for_test(s, services);

        // 1. Unmanaged removes immediately without asking. Only the layers on top of it are recycled.
        assert!(ctrl.request_remove(1));
        assert!(ctrl.lib.pending_remove.is_none());
        assert_eq!(ctrl.settings.library(), [managed_a, managed_b]);
        assert_eq!(std::mem::take(&mut *recycled.lock().unwrap()), [layers(0)]);

        // 2. Managed asks first, then Cancel leaves everything untouched.
        assert!(!ctrl.request_remove(1));
        assert_eq!(
            ctrl.lib.pending_remove.as_ref().map(|p| p.path.as_str()),
            Some(managed_a)
        );
        ctrl.cancel_remove();
        assert!(ctrl.lib.pending_remove.is_none());
        assert_eq!(ctrl.settings.library(), [managed_a, managed_b]);
        assert!(recycled.lock().unwrap().is_empty());

        // 3. Keep files removes from library without recycling.
        assert!(!ctrl.request_remove(1));
        assert!(ctrl.confirm_remove(false));
        assert_eq!(ctrl.settings.library(), [managed_b]);
        assert!(recycled.lock().unwrap().is_empty());

        // 4. Move to Recycle Bin removes from library AND recycles its folder.
        assert!(!ctrl.request_remove(1));
        assert!(ctrl.confirm_remove(true));
        assert!(ctrl.settings.library().is_empty());
        assert_eq!(
            *recycled.lock().unwrap(),
            [
                PathBuf::from(r"C:\FakeData\Naptop\Wallpapers\snow"),
                layers(2)
            ]
        );
    }
}
