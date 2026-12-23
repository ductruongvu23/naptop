use super::{
    Controller, SettingsWindow, Tile, add, adjust, create, path_key, same_path, with_active_ctrl,
};
use crate::background::Remote;
use crate::dialogs::{self, Owner};
use crate::probe::{self, Thumb, Verdict};
use crate::state::Status;
use crate::text;
use slint::winit_030::WinitWindowAccessor;
use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::{ComponentHandle, Image, Model, Rgb8Pixel, SharedPixelBuffer, SharedString, Timer};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

pub const PLAY: char = '\u{E768}';
pub const PAUSE: char = '\u{E769}';
pub const MOON: char = '\u{E708}';

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Badge {
    pub text: String,
    pub icon: char,
    pub selected: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ImportFail {
    NeedsCodec(String),
    Unreadable,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Banner {
    None,
    Import {
        first_file: String,
        more: usize,
        reason: ImportFail,
    },
    NotSaved(i32),
    Unsupported(String),
}

impl Banner {
    pub(super) fn format(&self, t: &text::Strings) -> (String, String) {
        match self {
            Banner::None => (String::new(), String::new()),
            Banner::Import {
                first_file,
                more,
                reason,
            } => {
                let title = if *more == 0 {
                    t.not_added.replace("{file}", first_file)
                } else {
                    t.not_added_more
                        .replace("{file}", first_file)
                        .replace("{n}", &more.to_string())
                };
                let text = match reason {
                    ImportFail::NeedsCodec(codec) => t.needs_codec.replace("{codec}", codec),
                    ImportFail::Unreadable => t.unreadable.to_string(),
                };
                (title, text)
            }
            Banner::NotSaved(code) => (
                t.not_saved
                    .replace("{code}", &format!("0x{:08X}", *code as u32)),
                String::new(),
            ),
            Banner::Unsupported(build) => (
                t.unsupported.to_string(),
                t.report.replace("{build}", build),
            ),
        }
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
    pub video_thumbs: HashMap<String, Image>,
    pub wallpaper_thumbs: HashMap<String, Image>,
    pub missing_paths: HashSet<String>,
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
            video_thumbs: HashMap::new(),
            wallpaper_thumbs: HashMap::new(),
            missing_paths: HashSet::new(),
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

fn file_label(path: &str) -> String {
    Path::new(path)
        .file_name()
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
        if let Some(win) = self.weak.upgrade() {
            let t = text::strings(self.lang);
            let (title, body) = self.lib.banner.format(&t);
            win.set_error_title(title.into());
            win.set_error_text(body.into());
        }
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
                name: tile_stem(&path),
                path,
                folder,
            });
            self.sync_remove_confirm();
            return false;
        }
        self.finish_remove(&path, None)
    }

    pub(super) fn confirm_remove(&mut self, recycle_files: bool) -> bool {
        let Some(pending) = self.lib.pending_remove.take() else {
            return false;
        };
        self.sync_remove_confirm();
        let folder = recycle_files.then_some(pending.folder.as_path());
        self.finish_remove(&pending.path, folder)
    }

    pub(super) fn cancel_remove(&mut self) {
        if self.lib.pending_remove.take().is_some() {
            self.sync_remove_confirm();
        }
    }

    fn finish_remove(&mut self, path: &str, recycle_folder: Option<&Path>) -> bool {
        if let Err(err) = self.settings.remove(path) {
            self.record_save_error(err);
            return false;
        }
        let key = path_key(path);
        self.lib.video_thumbs.remove(&key);
        self.lib.missing_paths.remove(&key);
        self.lib.items = self.settings.library();
        for slot in &mut self.lib.slots {
            if slot.0.as_deref().is_some_and(|p| same_path(p, path)) {
                slot.0 = None;
                slot.1 = Status::Off;
            }
        }
        (self.services.notify_reload)();
        if let Some(folder) = recycle_folder
            && let Err(err) = (self.services.recycle)(folder)
        {
            self.record_save_error(err);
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
            let mut failed_code: Option<i32> = None;
            let mut status_missing = false;
            for (assigned, status) in &self.lib.slots {
                if assigned.as_deref().is_some_and(|p| same_path(p, path)) {
                    match *status {
                        Status::Failed(code) => failed_code = Some(code),
                        Status::Missing => status_missing = true,
                        _ => {}
                    }
                }
            }
            let problem = if let Some(code) = failed_code {
                t.failed
                    .replace("{code}", &format!("0x{:08X}", code as u32))
            } else if status_missing || self.lib.missing_paths.contains(&key) {
                t.missing.to_string()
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

            let picture = self.lib.video_thumbs.get(&key).cloned().unwrap_or_default();
            tiles.push(Tile {
                name: tile_stem(path).into(),
                picture,
                badge: badge_text.into(),
                badge_icon: badge_icon.into(),
                selected,
                problem: problem.into(),
            });
        }

        tiles
    }

    pub(super) fn sync_tiles(&self) {
        let next = self.build_tile_list();
        let current_len = self.lib.tiles_model.row_count();
        let shared = current_len.min(next.len());
        for (i, item) in next.iter().take(shared).enumerate() {
            if self.lib.tiles_model.row_data(i).as_ref() != Some(item) {
                self.lib.tiles_model.set_row_data(i, item.clone());
            }
        }
        if next.len() > current_len {
            for item in next.into_iter().skip(current_len) {
                self.lib.tiles_model.push(item);
            }
        } else {
            for i in (next.len()..current_len).rev() {
                self.lib.tiles_model.remove(i);
            }
        }
    }

    pub(super) fn apply_video_to_target(&mut self, path: Option<&str>) {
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
                let _ = slint::invoke_from_event_loop(move || {
                    with_active_ctrl(|ctrl| {
                        let mut c = ctrl.borrow_mut();
                        c.lib.wallpaper_thumbs.insert(id, thumb_to_image(&thumb));
                        c.sync_tiles();
                    });
                });
            }
        }
    });
}

pub(super) fn spawn_initial_thumbs(ctrl: &Rc<RefCell<Controller>>) {
    let monitor_ids: Vec<String> = ctrl
        .borrow()
        .monitors
        .iter()
        .map(|m| m.id.clone())
        .collect();
    let library: Vec<String> = ctrl.borrow().lib.items.clone();

    spawn_wallpaper_thumbs(monitor_ids);

    if library.is_empty() {
        return;
    }
    std::thread::spawn(move || {
        for path in library {
            let exists = Path::new(&path).exists();
            let thumb = if exists {
                probe::thumbnail(&path)
            } else {
                None
            };
            let _ = slint::invoke_from_event_loop(move || {
                with_active_ctrl(|ctrl| {
                    let mut c = ctrl.borrow_mut();
                    let key = path_key(&path);
                    if exists {
                        c.lib.missing_paths.remove(&key);
                        if let Some(t) = thumb {
                            c.lib.video_thumbs.insert(key, thumb_to_image(&t));
                        }
                    } else {
                        c.lib.missing_paths.insert(key);
                    }
                    c.sync_tiles();
                });
            });
        }
    });
}

pub(super) fn start_import_paths(ctrl: &Rc<RefCell<Controller>>, paths: Vec<String>) {
    if paths.is_empty() {
        return;
    }
    {
        let mut c = ctrl.borrow_mut();
        if c.lib.busy {
            return;
        }
        c.lib.busy = true;
        if matches!(c.lib.banner, Banner::Import { .. } | Banner::NotSaved(_)) {
            c.set_banner(Banner::None);
        }
        if let Some(win) = c.weak.upgrade() {
            win.set_busy(true);
        }
    }

    std::thread::spawn(move || {
        let mut results = Vec::with_capacity(paths.len());
        for path in paths {
            let verdict = probe::check(&path);
            let thumb = if verdict == Verdict::Playable {
                probe::thumbnail(&path)
            } else {
                None
            };
            results.push((path, verdict, thumb));
        }
        let _ = slint::invoke_from_event_loop(move || {
            with_active_ctrl(|ctrl| {
                let mut first_playable: Option<String> = None;
                let mut failures: Vec<(String, ImportFail)> = Vec::new();
                let mut had_save_err = false;
                {
                    let mut c = ctrl.borrow_mut();
                    c.lib.busy = false;
                    if let Some(win) = c.weak.upgrade() {
                        win.set_busy(false);
                    }

                    for (path, verdict, thumb) in results {
                        match verdict {
                            Verdict::Playable => {
                                if let Err(err) = c.settings.add(&path) {
                                    c.record_save_error(err);
                                    had_save_err = true;
                                } else {
                                    let key = path_key(&path);
                                    c.lib.missing_paths.remove(&key);
                                    if let Some(t) = thumb {
                                        c.lib.video_thumbs.insert(key, thumb_to_image(&t));
                                    }
                                    if first_playable.is_none() {
                                        first_playable = Some(path);
                                    }
                                }
                            }
                            Verdict::NeedsCodec(codec) => {
                                failures.push((path, ImportFail::NeedsCodec(codec)));
                            }
                            Verdict::Unreadable => {
                                failures.push((path, ImportFail::Unreadable));
                            }
                        }
                    }

                    c.lib.items = c.settings.library();
                    if let Some(play_path) = first_playable.as_deref() {
                        c.apply_video_to_target(Some(play_path));
                    } else {
                        c.sync_tiles();
                    }

                    if !had_save_err && !failures.is_empty() {
                        let more = failures.len() - 1;
                        let (first_path, reason) = failures.remove(0);
                        c.set_banner(Banner::Import {
                            first_file: file_label(&first_path),
                            more,
                            reason,
                        });
                    }
                }
                if first_playable.is_some() {
                    schedule_quick_poll(&ctrl);
                }
            });
        });
    });
}

fn recheck_missing_and_choose(ctrl: &Rc<RefCell<Controller>>, path: String) {
    {
        let mut c = ctrl.borrow_mut();
        if c.lib.busy {
            return;
        }
        c.lib.busy = true;
        if let Some(win) = c.weak.upgrade() {
            win.set_busy(true);
        }
    }

    std::thread::spawn(move || {
        let exists = Path::new(&path).exists();
        let (verdict, thumb) = if exists {
            let v = probe::check(&path);
            let th = if v == Verdict::Playable {
                probe::thumbnail(&path)
            } else {
                None
            };
            (v, th)
        } else {
            (Verdict::Unreadable, None)
        };
        let _ = slint::invoke_from_event_loop(move || {
            with_active_ctrl(|ctrl| {
                let mut applied = false;
                {
                    let mut c = ctrl.borrow_mut();
                    c.lib.busy = false;
                    if let Some(win) = c.weak.upgrade() {
                        win.set_busy(false);
                    }
                    let key = path_key(&path);
                    if !exists {
                        c.lib.missing_paths.insert(key);
                        c.sync_tiles();
                    } else {
                        match verdict {
                            Verdict::Playable => {
                                c.lib.missing_paths.remove(&key);
                                if let Some(t) = thumb {
                                    c.lib.video_thumbs.insert(key, thumb_to_image(&t));
                                }
                                c.apply_video_to_target(Some(&path));
                                applied = true;
                            }
                            Verdict::NeedsCodec(codec) => {
                                c.set_banner(Banner::Import {
                                    first_file: file_label(&path),
                                    more: 0,
                                    reason: ImportFail::NeedsCodec(codec),
                                });
                            }
                            Verdict::Unreadable => {
                                c.set_banner(Banner::Import {
                                    first_file: file_label(&path),
                                    more: 0,
                                    reason: ImportFail::Unreadable,
                                });
                            }
                        }
                    }
                }
                if applied {
                    schedule_quick_poll(&ctrl);
                }
            });
        });
    });
}

pub(super) fn pick_files(ctrl: &Rc<RefCell<Controller>>) {
    let (owner_raw, filter_name) = {
        let mut c = ctrl.borrow_mut();
        if c.lib.busy || c.lib.picking {
            return;
        }
        c.lib.picking = true;
        let mut raw = 0isize;
        if let Some(win) = c.weak.upgrade() {
            win.window().with_winit_window(|w| {
                if let Ok(h) = w.window_handle()
                    && let RawWindowHandle::Win32(win32) = h.as_raw()
                {
                    raw = win32.hwnd.get();
                }
            });
        }
        (raw, text::strings(c.lang).videos.to_string())
    };

    // IFileOpenDialog requires its own STA thread, owned by the settings window.
    std::thread::spawn(move || {
        let filters = [(&*filter_name, dialogs::VIDEOS)];
        let paths = dialogs::open(Owner(owner_raw), &filters, true);
        let _ = slint::invoke_from_event_loop(move || {
            with_active_ctrl(|ctrl| {
                ctrl.borrow_mut().lib.picking = false;
                if !paths.is_empty() {
                    start_import_paths(&ctrl, paths);
                }
            });
        });
    });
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
                c.borrow_mut().apply_video_to_target(None);
                schedule_quick_poll(&c);
                return;
            }
            let (path, is_missing) = {
                let borrow = c.borrow();
                let Some(path) = borrow.lib.items.get(idx - 1).cloned() else {
                    return;
                };
                let key = path_key(&path);
                let missing_from_status = borrow.lib.slots.iter().any(|(assigned, st)| {
                    *st == Status::Missing
                        && assigned.as_deref().is_some_and(|p| same_path(p, &path))
                });
                let missing = borrow.lib.missing_paths.contains(&key) || missing_from_status;
                (path, missing)
            };
            if is_missing {
                recheck_missing_and_choose(&c, path);
            } else {
                c.borrow_mut().apply_video_to_target(Some(&path));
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
                schedule_quick_poll(&c);
            }
        });
    }

    {
        let c = ctrl.clone();
        window.on_confirm_remove_keep(move || {
            if c.borrow_mut().confirm_remove(false) {
                schedule_quick_poll(&c);
            }
        });
    }

    {
        let c = ctrl.clone();
        window.on_confirm_remove_recycle(move || {
            if c.borrow_mut().confirm_remove(true) {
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
            let mut borrow = c.borrow_mut();
            let max_idx = if borrow.monitors.len() <= 1 {
                0
            } else {
                borrow.monitors.len()
            };
            borrow.lib.target_idx = (idx as usize).min(max_idx);
            borrow.apply_header_and_banner();
            borrow.sync_tiles();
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;
    use crate::ui::tests::{Scratch, test_services};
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

        // 1. Unmanaged removes immediately without asking or recycling.
        assert!(ctrl.request_remove(1));
        assert!(ctrl.lib.pending_remove.is_none());
        assert_eq!(ctrl.settings.library(), [managed_a, managed_b]);
        assert!(recycled.lock().unwrap().is_empty());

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
            vec![PathBuf::from(r"C:\FakeData\Naptop\Wallpapers\snow")]
        );
    }
}
