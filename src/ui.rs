use crate::background::Remote;
use crate::desktop::{self, Monitor};
use crate::probe::{self, Thumb, Verdict};
use crate::settings::{self, Settings};
use crate::state::Status;
use crate::text::{self, Lang};
use slint::private_unstable_api::re_exports::WindowInner;
use slint::winit_030::winit::event::WindowEvent;
use slint::winit_030::winit::platform::windows::WindowAttributesExtWindows;
use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::winit_030::{EventResult, WinitWindowAccessor};
use slint::{Color, ComponentHandle, Image, Model, ModelRc, Rgb8Pixel, SharedPixelBuffer};
use slint::{SharedString, Timer, TimerMode, VecModel, Weak};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::ffi::c_void;
use std::path::Path;
use std::process::Command;
use std::rc::Rc;
use std::time::Duration;
use windows::Win32::Foundation::HWND;

slint::include_modules!();

pub const PLAY: char = '\u{E768}';
pub const PAUSE: char = '\u{E769}';
pub const MOON: char = '\u{E708}';

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Badge {
    pub text: String,
    pub icon: char,
    pub selected: bool,
}

fn same_path(a: &str, b: &str) -> bool {
    a.chars()
        .flat_map(char::to_lowercase)
        .eq(b.chars().flat_map(char::to_lowercase))
}

fn path_key(path: &str) -> String {
    path.chars().flat_map(char::to_lowercase).collect()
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

fn to_slint_strings(t: &text::Strings) -> Strings {
    Strings {
        display: t.display.into(),
        both: t.both.into(),
        all: t.all.into(),
        add: t.add.into(),
        checking: t.checking.into(),
        windows: t.windows.into(),
        playing: t.playing.into(),
        playing_n: t.playing_n.into(),
        resting: t.resting.into(),
        resting_n: t.resting_n.into(),
        paused: t.paused.into(),
        paused_n: t.paused_n.into(),
        missing: t.missing.into(),
        failed: t.failed.into(),
        remove: t.remove.into(),
        autostart: t.autostart.into(),
        language: t.language.into(),
        pause_all: t.pause_all.into(),
        resume_all: t.resume_all.into(),
        drop: t.drop.into(),
        pick: t.pick.into(),
        hint_one: t.hint_one.into(),
        hint_n: t.hint_n.into(),
        hint_all: t.hint_all.into(),
        not_added: t.not_added.into(),
        not_added_more: t.not_added_more.into(),
        needs_codec: t.needs_codec.into(),
        unreadable: t.unreadable.into(),
        not_saved: t.not_saved.into(),
        unsupported: t.unsupported.into(),
        report: t.report.into(),
        close: t.close.into(),
        videos: t.videos.into(),
    }
}

fn thumb_to_image(thumb: &Thumb) -> Image {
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

fn ensure_background_running() {
    if Remote::find().is_some() {
        return;
    }
    if let Ok(exe) = std::env::current_exe() {
        let _ = Command::new(exe).arg("--background").spawn();
    }
}

fn target_labels(monitor_count: usize, t: &text::Strings) -> Vec<SharedString> {
    if monitor_count <= 1 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(monitor_count + 1);
    for i in 1..=monitor_count {
        out.push(t.display.replace("{n}", &i.to_string()).into());
    }
    let all = if monitor_count == 2 { t.both } else { t.all };
    out.push(all.into());
    out
}

fn drop_hint_text(monitor_count: usize, target: Option<usize>, t: &text::Strings) -> String {
    if monitor_count <= 1 {
        return t.hint_one.to_string();
    }
    match target {
        Some(i) => t.hint_n.replace("{n}", &(i + 1).to_string()),
        None => t.hint_all.to_string(),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ImportFail {
    NeedsCodec(String),
    Unreadable,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Banner {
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
    fn format(&self, t: &text::Strings) -> (String, String) {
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

struct Controller {
    weak: Weak<SettingsWindow>,
    settings: Settings,
    lang: Lang,
    monitors: Vec<Monitor>,
    target_idx: usize,
    library: Vec<String>,
    slots: Vec<(Option<String>, Status)>,
    paused: bool,
    busy: bool,
    picking: bool,
    banner: Banner,
    unsupported_dismissed: bool,
    video_thumbs: HashMap<String, Image>,
    wallpaper_thumbs: HashMap<String, Image>,
    missing_paths: HashSet<String>,
    tiles_model: Rc<VecModel<Tile>>,
    pending_drops: Vec<String>,
    drop_flush_queued: bool,
    accent: Option<[u8; 3]>,
}

impl Controller {
    fn new(weak: Weak<SettingsWindow>, settings: Settings) -> Self {
        let (region, ui_lang) = desktop::locale();
        let lang = text::detect(settings.language().as_deref(), &region, ui_lang);
        let monitors = desktop::monitors();
        let library = settings.library();
        let slots = monitors
            .iter()
            .map(|m| (settings.wallpaper(&m.id), Status::Off))
            .collect();

        Self {
            weak,
            settings,
            lang,
            monitors,
            target_idx: 0,
            library,
            slots,
            paused: false,
            busy: false,
            picking: false,
            banner: Banner::None,
            unsupported_dismissed: false,
            video_thumbs: HashMap::new(),
            wallpaper_thumbs: HashMap::new(),
            missing_paths: HashSet::new(),
            tiles_model: Rc::new(VecModel::default()),
            pending_drops: Vec::new(),
            drop_flush_queued: false,
            accent: settings::windows_accent(),
        }
    }

    fn target(&self) -> Option<usize> {
        if self.monitors.len() <= 1 {
            Some(0)
        } else if self.target_idx < self.monitors.len() {
            Some(self.target_idx)
        } else {
            None
        }
    }

    fn targeted_monitor_indices(&self) -> Vec<usize> {
        if self.monitors.is_empty() {
            return Vec::new();
        }
        match self.target() {
            Some(i) if i < self.monitors.len() => vec![i],
            _ => (0..self.monitors.len()).collect(),
        }
    }

    fn selected_wallpaper_thumb(&self) -> Image {
        let mon_idx = match self.target() {
            Some(i) if i < self.monitors.len() => i,
            _ => 0,
        };
        self.monitors
            .get(mon_idx)
            .and_then(|m| self.wallpaper_thumbs.get(&m.id))
            .cloned()
            .unwrap_or_default()
    }

    fn apply_strings_and_header(&self) {
        let Some(win) = self.weak.upgrade() else {
            return;
        };
        let t = text::strings(self.lang);
        win.set_t(to_slint_strings(&t));
        let labels = target_labels(self.monitors.len(), &t);
        win.set_targets(ModelRc::new(VecModel::from(labels)));
        win.set_target(self.target_idx as i32);
        win.set_drop_hint(drop_hint_text(self.monitors.len(), self.target(), &t).into());
        let (title, body) = self.banner.format(&t);
        win.set_error_title(title.into());
        win.set_error_text(body.into());
    }

    /// Slint takes the accent colour from DWM, which can still answer with an earlier one.
    fn apply_accent(&self, window: &slint::Window) {
        if let Some([r, g, b]) = self.accent {
            WindowInner::from_pub(window)
                .context()
                .set_accent_color(Color::from_rgb_u8(r, g, b));
        }
    }

    fn set_banner(&mut self, banner: Banner) {
        if self.banner == banner {
            return;
        }
        self.banner = banner;
        if let Some(win) = self.weak.upgrade() {
            let t = text::strings(self.lang);
            let (title, body) = self.banner.format(&t);
            win.set_error_title(title.into());
            win.set_error_text(body.into());
        }
    }

    fn record_save_error(&mut self, err: windows_core::Error) {
        self.set_banner(Banner::NotSaved(err.code().0));
    }

    fn build_tile_list(&self) -> Vec<Tile> {
        let t = text::strings(self.lang);
        let target = self.target();
        let mut tiles = Vec::with_capacity(1 + self.library.len());

        let win_selected = match target {
            Some(i) => self.slots.get(i).is_some_and(|(v, _)| v.is_none()),
            None => self.slots.iter().any(|(v, _)| v.is_none()),
        };
        tiles.push(Tile {
            name: t.windows.into(),
            picture: self.selected_wallpaper_thumb(),
            badge: SharedString::default(),
            badge_icon: SharedString::default(),
            selected: win_selected,
            problem: SharedString::default(),
        });

        for path in &self.library {
            let key = path_key(path);
            let mut failed_code: Option<i32> = None;
            let mut status_missing = false;
            for (assigned, status) in &self.slots {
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
            } else if status_missing || self.missing_paths.contains(&key) {
                t.missing.to_string()
            } else {
                String::new()
            };

            let (badge_text, badge_icon, selected) = if !problem.is_empty() {
                (String::new(), String::new(), false)
            } else if let Some(b) = badge(path, target, &self.slots, &t) {
                (b.text, b.icon.to_string(), b.selected)
            } else {
                let assigned_to_target = match target {
                    Some(i) => self
                        .slots
                        .get(i)
                        .and_then(|(v, _)| v.as_deref())
                        .is_some_and(|p| same_path(p, path)),
                    None => self
                        .slots
                        .iter()
                        .any(|(v, _)| v.as_deref().is_some_and(|p| same_path(p, path))),
                };
                (String::new(), String::new(), assigned_to_target)
            };

            let picture = self.video_thumbs.get(&key).cloned().unwrap_or_default();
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

    fn sync_tiles(&self) {
        let next = self.build_tile_list();
        let current_len = self.tiles_model.row_count();
        let shared = current_len.min(next.len());
        for (i, item) in next.iter().take(shared).enumerate() {
            if self.tiles_model.row_data(i).as_ref() != Some(item) {
                self.tiles_model.set_row_data(i, item.clone());
            }
        }
        if next.len() > current_len {
            for item in next.into_iter().skip(current_len) {
                self.tiles_model.push(item);
            }
        } else {
            for i in (next.len()..current_len).rev() {
                self.tiles_model.remove(i);
            }
        }
    }

    fn refresh_from_background(&mut self) {
        let new_monitors = desktop::monitors();
        let monitors_changed = new_monitors.len() != self.monitors.len()
            || new_monitors
                .iter()
                .zip(&self.monitors)
                .any(|(a, b)| a.id != b.id);
        if monitors_changed {
            self.monitors = new_monitors;
            let max_idx = if self.monitors.len() <= 1 {
                0
            } else {
                self.monitors.len()
            };
            if self.target_idx > max_idx {
                self.target_idx = 0;
            }
            let missing_ids: Vec<String> = self
                .monitors
                .iter()
                .filter(|m| !self.wallpaper_thumbs.contains_key(&m.id))
                .map(|m| m.id.clone())
                .collect();
            spawn_wallpaper_thumbs(missing_ids);
            self.apply_strings_and_header();
        }

        let remote = Remote::find();
        let mut any_paused: Option<bool> = None;
        let mut any_unsupported = false;
        let mut slots = Vec::with_capacity(self.monitors.len());
        for (i, mon) in self.monitors.iter().enumerate() {
            let assigned = self.settings.wallpaper(&mon.id);
            let status = if let Some((st, paused)) = remote.as_ref().and_then(|r| r.status(i)) {
                any_paused = Some(paused);
                if st == Status::Unsupported {
                    any_unsupported = true;
                }
                st
            } else {
                Status::Off
            };
            slots.push((assigned, status));
        }
        self.slots = slots;

        if let Some(paused) = any_paused
            && self.paused != paused
        {
            self.paused = paused;
            if let Some(win) = self.weak.upgrade() {
                win.set_paused(paused);
            }
        }

        if any_unsupported && !self.unsupported_dismissed {
            self.set_banner(Banner::Unsupported(settings::windows_build()));
        } else if !any_unsupported && matches!(self.banner, Banner::Unsupported(_)) {
            self.set_banner(Banner::None);
        }

        self.accent = settings::windows_accent();
        if let Some(win) = self.weak.upgrade() {
            self.apply_accent(win.window());
        }

        self.sync_tiles();
    }

    fn apply_video_to_target(&mut self, path: Option<&str>) {
        let indices = self.targeted_monitor_indices();
        for idx in indices {
            let id = self.monitors[idx].id.clone();
            if let Err(err) = self.settings.set_wallpaper(&id, path) {
                self.record_save_error(err);
                return;
            }
            if let Some(slot) = self.slots.get_mut(idx) {
                slot.0 = path.map(str::to_string);
            }
        }
        if let Some(remote) = Remote::find() {
            if path.is_some() {
                remote.set_paused(false);
                self.paused = false;
                if let Some(win) = self.weak.upgrade() {
                    win.set_paused(false);
                }
            }
            remote.reload();
        } else {
            ensure_background_running(); // it reads the new choice when it starts
        }
        self.sync_tiles();
    }
}

fn schedule_quick_poll(ctrl: &Rc<RefCell<Controller>>) {
    let weak_ctrl = Rc::downgrade(ctrl);
    Timer::single_shot(Duration::from_millis(180), move || {
        if let Some(ctrl) = weak_ctrl.upgrade() {
            ctrl.borrow_mut().refresh_from_background();
        }
    });
}

thread_local! {
    static ACTIVE_CTRL: RefCell<Option<std::rc::Weak<RefCell<Controller>>>> = const { RefCell::new(None) };
}

struct ActiveCtrlGuard;
impl Drop for ActiveCtrlGuard {
    fn drop(&mut self) {
        ACTIVE_CTRL.with(|slot| *slot.borrow_mut() = None);
    }
}

fn with_active_ctrl(f: impl FnOnce(Rc<RefCell<Controller>>)) {
    let ctrl = ACTIVE_CTRL.with(|slot| slot.borrow().as_ref().and_then(std::rc::Weak::upgrade));
    if let Some(ctrl) = ctrl {
        f(ctrl);
    }
}

fn spawn_wallpaper_thumbs(monitor_ids: Vec<String>) {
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
                        c.wallpaper_thumbs.insert(id, thumb_to_image(&thumb));
                        c.sync_tiles();
                    });
                });
            }
        }
    });
}

fn spawn_initial_thumbs(ctrl: &Rc<RefCell<Controller>>) {
    let monitor_ids: Vec<String> = ctrl
        .borrow()
        .monitors
        .iter()
        .map(|m| m.id.clone())
        .collect();
    let library: Vec<String> = ctrl.borrow().library.clone();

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
                        c.missing_paths.remove(&key);
                        if let Some(t) = thumb {
                            c.video_thumbs.insert(key, thumb_to_image(&t));
                        }
                    } else {
                        c.missing_paths.insert(key);
                    }
                    c.sync_tiles();
                });
            });
        }
    });
}

fn start_import_paths(ctrl: &Rc<RefCell<Controller>>, paths: Vec<String>) {
    if paths.is_empty() {
        return;
    }
    {
        let mut c = ctrl.borrow_mut();
        if c.busy {
            return;
        }
        c.busy = true;
        if matches!(c.banner, Banner::Import { .. } | Banner::NotSaved(_)) {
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
                    c.busy = false;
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
                                    c.missing_paths.remove(&key);
                                    if let Some(t) = thumb {
                                        c.video_thumbs.insert(key, thumb_to_image(&t));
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

                    c.library = c.settings.library();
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
        if c.busy {
            return;
        }
        c.busy = true;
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
                    c.busy = false;
                    if let Some(win) = c.weak.upgrade() {
                        win.set_busy(false);
                    }
                    let key = path_key(&path);
                    if !exists {
                        c.missing_paths.insert(key);
                        c.sync_tiles();
                    } else {
                        match verdict {
                            Verdict::Playable => {
                                c.missing_paths.remove(&key);
                                if let Some(t) = thumb {
                                    c.video_thumbs.insert(key, thumb_to_image(&t));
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

fn spawn_file_picker(ctrl: &Rc<RefCell<Controller>>) {
    let (owner_raw, filter_name) = {
        let mut c = ctrl.borrow_mut();
        if c.busy || c.picking {
            return;
        }
        c.picking = true;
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
        let owner = HWND(owner_raw as *mut c_void);
        let paths = probe::pick_videos(owner, &filter_name);
        let _ = slint::invoke_from_event_loop(move || {
            with_active_ctrl(|ctrl| {
                ctrl.borrow_mut().picking = false;
                if !paths.is_empty() {
                    start_import_paths(&ctrl, paths);
                }
            });
        });
    });
}

pub fn run() -> Result<(), Box<dyn Error>> {
    ensure_background_running();

    slint::BackendSelector::new()
        .backend_name("winit".into())
        .with_winit_window_attributes_hook(|attrs| attrs.with_class_name("NaptopSettings"))
        .select()?;

    let settings = Settings::open(windows_registry::CURRENT_USER)?;
    let window = SettingsWindow::new()?;
    let ctrl = Rc::new(RefCell::new(Controller::new(window.as_weak(), settings)));
    ACTIVE_CTRL.with(|slot| *slot.borrow_mut() = Some(Rc::downgrade(&ctrl)));
    let _active_guard = ActiveCtrlGuard;

    {
        let c = ctrl.borrow();
        window.set_tiles(ModelRc::from(c.tiles_model.clone()));
        window.set_autostart(c.settings.autostart());
        window.set_paused(false);
        window.set_busy(false);
        window.set_dragging(false);
        c.apply_strings_and_header();
        c.sync_tiles();
    }

    ctrl.borrow_mut().refresh_from_background();
    spawn_initial_thumbs(&ctrl);

    // Drag-and-drop from Explorer arrives via winit window events, one event per file.
    let drop_ctrl = ctrl.clone();
    window.window().on_winit_window_event(move |w, event| {
        match event {
            // Before every paint, because Slint puts its own colour back when the window appears
            // and when the theme changes. Costs nothing while the colour stays the same.
            WindowEvent::RedrawRequested => {
                if let Ok(c) = drop_ctrl.try_borrow() {
                    c.apply_accent(w);
                }
            }
            WindowEvent::HoveredFile(_) => {
                let c = drop_ctrl.borrow();
                if !c.busy
                    && let Some(win) = c.weak.upgrade()
                {
                    win.set_dragging(true);
                }
            }
            WindowEvent::HoveredFileCancelled => {
                if let Some(win) = drop_ctrl.borrow().weak.upgrade() {
                    win.set_dragging(false);
                }
            }
            WindowEvent::DroppedFile(path) => {
                let should_schedule = {
                    let mut c = drop_ctrl.borrow_mut();
                    if let Some(win) = c.weak.upgrade() {
                        win.set_dragging(false);
                    }
                    c.pending_drops.push(path.to_string_lossy().into_owned());
                    if !c.drop_flush_queued {
                        c.drop_flush_queued = true;
                        true
                    } else {
                        false
                    }
                };
                if should_schedule {
                    let flush_ctrl = Rc::downgrade(&drop_ctrl);
                    Timer::single_shot(Duration::from_millis(10), move || {
                        if let Some(ctrl) = flush_ctrl.upgrade() {
                            let paths = {
                                let mut c = ctrl.borrow_mut();
                                c.drop_flush_queued = false;
                                std::mem::take(&mut c.pending_drops)
                            };
                            start_import_paths(&ctrl, paths);
                        }
                    });
                }
            }
            _ => {}
        }
        EventResult::Propagate
    });

    {
        let c = ctrl.clone();
        window.on_add(move || {
            spawn_file_picker(&c);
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
                let Some(path) = borrow.library.get(idx - 1).cloned() else {
                    return;
                };
                let key = path_key(&path);
                let missing_from_status = borrow.slots.iter().any(|(assigned, st)| {
                    *st == Status::Missing
                        && assigned.as_deref().is_some_and(|p| same_path(p, &path))
                });
                let missing = borrow.missing_paths.contains(&key) || missing_from_status;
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
            let idx = idx as usize;
            {
                let mut borrow = c.borrow_mut();
                let Some(path) = borrow.library.get(idx - 1).cloned() else {
                    return;
                };
                if let Err(err) = borrow.settings.remove(&path) {
                    borrow.record_save_error(err);
                    return;
                }
                let key = path_key(&path);
                borrow.video_thumbs.remove(&key);
                borrow.missing_paths.remove(&key);
                borrow.library = borrow.settings.library();
                for slot in &mut borrow.slots {
                    if slot.0.as_deref().is_some_and(|p| same_path(p, &path)) {
                        slot.0 = None;
                        slot.1 = Status::Off;
                    }
                }
                if let Some(remote) = Remote::find() {
                    remote.reload();
                }
                borrow.sync_tiles();
            }
            schedule_quick_poll(&c);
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
            borrow.target_idx = (idx as usize).min(max_idx);
            borrow.apply_strings_and_header();
            borrow.sync_tiles();
        });
    }

    {
        let c = ctrl.clone();
        window.on_toggle_autostart(move || {
            let mut borrow = c.borrow_mut();
            let want = !borrow.settings.autostart();
            let res = if want {
                match std::env::current_exe() {
                    Ok(exe) => {
                        let s = exe.to_string_lossy().into_owned();
                        borrow.settings.set_autostart(Some(&s))
                    }
                    Err(_) => Err(windows_core::Error::from_hresult(
                        windows::Win32::Foundation::E_FAIL,
                    )),
                }
            } else {
                borrow.settings.set_autostart(None)
            };
            if let Err(err) = res {
                borrow.record_save_error(err);
            }
            let actual = borrow.settings.autostart();
            if let Some(win) = borrow.weak.upgrade() {
                win.set_autostart(actual);
            }
        });
    }

    {
        let c = ctrl.clone();
        window.on_toggle_language(move || {
            let mut borrow = c.borrow_mut();
            let next = match borrow.lang {
                Lang::Vi => Lang::En,
                Lang::En => Lang::Vi,
            };
            let code = match next {
                Lang::Vi => "vi",
                Lang::En => "en",
            };
            if let Err(err) = borrow.settings.set_language(code) {
                borrow.record_save_error(err);
                return;
            }
            borrow.lang = next;
            if let Some(remote) = Remote::find() {
                remote.reload();
            }
            borrow.apply_strings_and_header();
            borrow.sync_tiles();
        });
    }

    {
        let c = ctrl.clone();
        window.on_toggle_pause(move || {
            {
                let mut borrow = c.borrow_mut();
                let next = !borrow.paused;
                borrow.paused = next;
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
            if matches!(borrow.banner, Banner::Unsupported(_)) {
                borrow.unsupported_dismissed = true;
            }
            borrow.set_banner(Banner::None);
        });
    }

    let poll_timer = Timer::default();
    let poll_ctrl = ctrl.clone();
    poll_timer.start(TimerMode::Repeated, Duration::from_secs(1), move || {
        poll_ctrl.borrow_mut().refresh_from_background();
    });

    window.run()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use slint::language::ColorScheme;
    use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
    use slint::platform::{Platform, WindowAdapter};
    use std::path::PathBuf;

    #[test]
    fn badge_describes_selected_and_other_monitors() {
        let vi = text::strings(Lang::Vi);
        let slots = [
            (Some("a".to_string()), Status::Playing),
            (Some("b".to_string()), Status::Resting),
        ];
        assert_eq!(
            badge("a", Some(0), &slots, &vi),
            Some(Badge {
                text: "Đang phát".into(),
                icon: PLAY,
                selected: true
            })
        );
        assert_eq!(
            badge("b", Some(0), &slots, &vi),
            Some(Badge {
                text: "Màn hình 2 đang nghỉ".into(),
                icon: MOON,
                selected: false
            })
        );
        assert!(badge("b", None, &slots, &vi).unwrap().selected);
        assert_eq!(badge("c", Some(0), &slots, &vi), None);

        let same = [
            (Some("a".to_string()), Status::Playing),
            (Some("A".to_string()), Status::Playing),
        ];
        assert_eq!(badge("a", None, &same, &vi).unwrap().text, "Đang phát");
    }

    #[test]
    fn badge_handles_paused_english_and_errors() {
        let en = text::strings(Lang::En);
        let slots = [
            (Some("a".to_string()), Status::UserPaused),
            (Some("b".to_string()), Status::Missing),
        ];
        assert_eq!(
            badge("a", Some(1), &slots, &en),
            Some(Badge {
                text: "Paused on display 1".into(),
                icon: PAUSE,
                selected: false
            })
        );
        assert_eq!(badge("b", Some(1), &slots, &en), None);
    }

    struct HeadlessPlatform {
        window: Rc<MinimalSoftwareWindow>,
        clock_ms: std::sync::Arc<std::sync::atomic::AtomicU64>,
    }

    impl Platform for HeadlessPlatform {
        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
            Ok(self.window.clone())
        }

        fn duration_since_start(&self) -> Duration {
            Duration::from_millis(self.clock_ms.load(std::sync::atomic::Ordering::Relaxed))
        }
    }

    fn write_bmp_rgb(path: &Path, width: u32, height: u32, pixels: &[Rgb8Pixel]) {
        let row_bytes = (width as usize) * 3;
        let pad = (4 - (row_bytes % 4)) % 4;
        let stride = row_bytes + pad;
        let img_size = (stride * (height as usize)) as u32;
        let file_size = 54 + img_size;
        let mut out = Vec::with_capacity(file_size as usize);
        out.extend_from_slice(b"BM");
        out.extend_from_slice(&file_size.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&54u32.to_le_bytes());
        out.extend_from_slice(&40u32.to_le_bytes());
        out.extend_from_slice(&(width as i32).to_le_bytes());
        out.extend_from_slice(&(-(height as i32)).to_le_bytes()); // top-down
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&24u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&img_size.to_le_bytes());
        out.extend_from_slice(&2835u32.to_le_bytes());
        out.extend_from_slice(&2835u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        for y in 0..height as usize {
            let row = &pixels[y * width as usize..(y + 1) * width as usize];
            for p in row {
                out.push(p.b);
                out.push(p.g);
                out.push(p.r);
            }
            out.resize(out.len() + pad, 0);
        }
        std::fs::write(path, out).expect("write bmp");
    }

    /// A made-up view: a sky of four colours, a sun or moon, and two rows of hills. With a `height`
    /// of 0 the hills are the sea.
    fn view(sky: [u32; 4], hills: [u32; 2], sun: [f32; 2], height: f32) -> Image {
        type Rgb = [f32; 3];
        let (w, h) = (270u32, 152u32);
        let rgb = |c: u32| -> Rgb { [16, 8, 0].map(|shift| (c >> shift & 0xff) as f32) };
        let mix = |a: Rgb, b: Rgb, t: f32| -> Rgb {
            std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t.clamp(0.0, 1.0))
        };
        let (light, scale) = (rgb(0xfff4dc), h as f32);
        let mut buf = SharedPixelBuffer::<Rgb8Pixel>::new(w, h);
        for (i, px) in buf.make_mut_slice().iter_mut().enumerate() {
            let (x, y) = ((i as u32 % w) as f32 / scale, (i as u32 / w) as f32 / scale);
            let at = (y / 0.7 * 3.0).min(2.999);
            let k = at as usize;
            let mut c = mix(rgb(sky[k]), rgb(sky[k + 1]), at.fract());
            let d = (x - sun[0]).hypot(y - sun[1]);
            c = mix(c, light, 0.5 * (-d * d * 25.0).exp());
            c = mix(c, light, (0.08 - d) * scale);
            let z = x + (sky[0] & 0xff) as f32; // other hills in each view
            let far = 0.68 - height * (0.10 * (z * 4.0).sin() + 0.05 * (z * 9.0).sin());
            let near = 0.86 - height * (0.07 * (z * 3.0).sin() + 0.03 * (z * 11.0).sin());
            c = mix(c, rgb(hills[0]), (y - far) * scale);
            c = mix(
                c,
                rgb(hills[1]),
                (y - near) * if height == 0.0 { 3.0 } else { scale },
            );
            if height == 0.0 && y > far {
                let glitter = 1.0 - (x - sun[0]).abs() / (0.05 + (y - far) * 0.4);
                c = mix(c, light, glitter * (0.4 + 0.4 * (y * 150.0).sin()));
            }
            *px = Rgb8Pixel::new(c[0] as u8, c[1] as u8, c[2] as u8);
        }
        Image::from_rgb8(buf)
    }

    #[test]
    #[ignore]
    fn renders_every_screen() {
        let out_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("ui");
        std::fs::create_dir_all(&out_dir).expect("create target/ui");

        let sw_window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        let clock_ms = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
        slint::platform::set_platform(Box::new(HeadlessPlatform {
            window: sw_window.clone(),
            clock_ms: clock_ms.clone(),
        }))
        .expect("set headless platform");

        let win = SettingsWindow::new().expect("create SettingsWindow");
        let gone = [9.0, 9.0]; // no sun
        let pics = [
            view(
                [0x1b2a49, 0x8e3b60, 0xf2784b, 0xffd08a],
                [0x6b3a5e, 0x33244f],
                [0.9, 0.6],
                0.0,
            ),
            view(
                [0x5f7f92, 0x8fabb8, 0xc3d3d8, 0xeef2f0],
                [0x8fa6ae, 0x4f6973],
                [1.3, 0.2],
                1.6,
            ),
            view(
                [0x0b1026, 0x1b2350, 0x4a3f86, 0x9a6fae],
                [0x2a2a5c, 0x12142e],
                [0.45, 0.25],
                0.8,
            ),
            view(
                [0x7fb7c9, 0xb5d8c6, 0xe6ecb4, 0xf7efc0],
                [0x4f8a5b, 0x1f4a2e],
                [1.35, 0.4],
                1.0,
            ),
            view(
                [0x06121f, 0x0f5f5a, 0x46c98b, 0x9b6bd6],
                [0x123043, 0x07131d],
                gone,
                1.2,
            ),
            view(
                [0x0a3d62, 0x1f8fb3, 0x7fd8d4, 0xf6e7c1],
                [0x1f8fb3, 0x0a3d62],
                [1.3, 0.3],
                0.0,
            ),
        ];

        let render = |name: &str, width: u32, height: u32| {
            sw_window.set_size(slint::PhysicalSize::new(width, height));
            // Advance past Fluent's 150 ms color/state transitions so screenshots are settled.
            slint::platform::update_timers_and_animations();
            clock_ms.fetch_add(1000, std::sync::atomic::Ordering::Relaxed);
            slint::platform::update_timers_and_animations();
            sw_window.window().request_redraw();
            let mut buf = SharedPixelBuffer::<Rgb8Pixel>::new(width, height);
            let drawn = sw_window.draw_if_needed(|renderer| {
                renderer.render(buf.make_mut_slice(), width as usize);
            });
            assert!(drawn, "expected {name} to render");
            write_bmp_rgb(
                &out_dir.join(format!("{name}.bmp")),
                width,
                height,
                buf.as_slice(),
            );
        };

        let make_tiles =
            |lang: Lang, target: Option<usize>, paused: bool, missing: bool| -> ModelRc<Tile> {
                let t = text::strings(lang);
                let st1 = if paused {
                    Status::UserPaused
                } else {
                    Status::Playing
                };
                let st2 = if paused {
                    Status::UserPaused
                } else {
                    Status::Resting
                };
                let slots = [
                    (Some("hoang-hon-tren-bien.mp4".into()), st1),
                    (Some("suong-tren-nui.mp4".into()), st2),
                ];
                let b1 = badge("hoang-hon-tren-bien.mp4", target, &slots, &t).unwrap();
                let b2 = badge("suong-tren-nui.mp4", target, &slots, &t).unwrap();

                let mut list = vec![
                    Tile {
                        name: t.windows.into(),
                        picture: Image::default(),
                        badge: SharedString::default(),
                        badge_icon: SharedString::default(),
                        selected: false,
                        problem: SharedString::default(),
                    },
                    Tile {
                        name: "hoang-hon-tren-bien".into(),
                        picture: pics[0].clone(),
                        badge: b1.text.into(),
                        badge_icon: b1.icon.to_string().into(),
                        selected: b1.selected,
                        problem: SharedString::default(),
                    },
                ];

                if missing {
                    list.push(Tile {
                        name: "tuyet-roi".into(),
                        picture: Image::default(),
                        badge: SharedString::default(),
                        badge_icon: SharedString::default(),
                        selected: false,
                        problem: t.missing.into(),
                    });
                } else {
                    list.push(Tile {
                        name: "suong-tren-nui".into(),
                        picture: pics[1].clone(),
                        badge: b2.text.into(),
                        badge_icon: b2.icon.to_string().into(),
                        selected: b2.selected,
                        problem: SharedString::default(),
                    });
                    for (name, pic) in [
                        ("trang-tren-doi", &pics[2]),
                        ("rung-xanh", &pics[3]),
                        ("cuc-quang", &pics[4]),
                        ("Cảnh biển #1 100%", &pics[5]),
                    ] {
                        list.push(Tile {
                            name: name.into(),
                            picture: pic.clone(),
                            badge: SharedString::default(),
                            badge_icon: SharedString::default(),
                            selected: false,
                            problem: SharedString::default(),
                        });
                    }
                }
                ModelRc::new(VecModel::from(list))
            };

        let make_empty = |lang: Lang| -> ModelRc<Tile> {
            let t = text::strings(lang);
            ModelRc::new(VecModel::from(vec![Tile {
                name: t.windows.into(),
                picture: Image::default(),
                badge: SharedString::default(),
                badge_icon: SharedString::default(),
                selected: true,
                problem: SharedString::default(),
            }]))
        };

        let setup = |scheme: ColorScheme,
                     lang: Lang,
                     mon_count: usize,
                     target_idx: usize,
                     tiles: ModelRc<Tile>,
                     error: (String, String),
                     paused: bool,
                     dragging: bool| {
            let t = text::strings(lang);
            win.global::<Palette>().set_color_scheme(scheme);
            win.set_t(to_slint_strings(&t));
            win.set_targets(ModelRc::new(VecModel::from(target_labels(mon_count, &t))));
            win.set_target(target_idx as i32);
            let target = if mon_count <= 1 || target_idx < mon_count {
                Some(target_idx)
            } else {
                None
            };
            win.set_drop_hint(drop_hint_text(mon_count, target, &t).into());
            win.set_tiles(tiles);
            win.set_error_title(error.0.into());
            win.set_error_text(error.1.into());
            win.set_autostart(true);
            win.set_paused(paused);
            win.set_busy(false);
            win.set_dragging(dragging);
        };

        let vi_err = Banner::Import {
            first_file: "canh-bien.mkv".into(),
            more: 0,
            reason: ImportFail::NeedsCodec("HEVC".into()),
        }
        .format(&text::strings(Lang::Vi));
        let en_err = Banner::Import {
            first_file: "sea.mkv".into(),
            more: 2,
            reason: ImportFail::NeedsCodec("HEVC".into()),
        }
        .format(&text::strings(Lang::En));

        // 1. Dark 900x600 Vietnamese with videos
        setup(
            ColorScheme::Dark,
            Lang::Vi,
            2,
            0,
            make_tiles(Lang::Vi, Some(0), false, false),
            (String::new(), String::new()),
            false,
            false,
        );
        render("dark-900x600-vi", 900, 600);

        // 2. Light 900x600 Vietnamese with videos
        setup(
            ColorScheme::Light,
            Lang::Vi,
            2,
            0,
            make_tiles(Lang::Vi, Some(0), false, false),
            (String::new(), String::new()),
            false,
            false,
        );
        render("light-900x600-vi", 900, 600);

        // 3. Dark 640x480 Vietnamese with videos
        setup(
            ColorScheme::Dark,
            Lang::Vi,
            2,
            0,
            make_tiles(Lang::Vi, Some(0), false, false),
            (String::new(), String::new()),
            false,
            false,
        );
        render("dark-640x480-vi", 640, 480);

        // 4. Light 640x480 Vietnamese with videos
        setup(
            ColorScheme::Light,
            Lang::Vi,
            2,
            0,
            make_tiles(Lang::Vi, Some(0), false, false),
            (String::new(), String::new()),
            false,
            false,
        );
        render("light-640x480-vi", 640, 480);

        // 5. Dark 900x600 Vietnamese empty
        setup(
            ColorScheme::Dark,
            Lang::Vi,
            2,
            0,
            make_empty(Lang::Vi),
            (String::new(), String::new()),
            false,
            false,
        );
        render("dark-900x600-empty-vi", 900, 600);

        // 6. Light 900x600 English empty
        setup(
            ColorScheme::Light,
            Lang::En,
            2,
            0,
            make_empty(Lang::En),
            (String::new(), String::new()),
            false,
            false,
        );
        render("light-900x600-empty-en", 900, 600);

        // 7. Dark 900x600 Vietnamese with error bar and missing file
        setup(
            ColorScheme::Dark,
            Lang::Vi,
            2,
            0,
            make_tiles(Lang::Vi, Some(0), false, true),
            vi_err.clone(),
            false,
            false,
        );
        render("dark-900x600-error-missing-vi", 900, 600);

        // 8. Light 640x480 English with error bar, missing file, paused
        setup(
            ColorScheme::Light,
            Lang::En,
            2,
            0,
            make_tiles(Lang::En, Some(0), true, true),
            en_err.clone(),
            true,
            false,
        );
        render("light-640x480-error-missing-en", 640, 480);

        // 9. Dark 900x600 Vietnamese dragging over populated grid
        setup(
            ColorScheme::Dark,
            Lang::Vi,
            2,
            0,
            make_tiles(Lang::Vi, Some(0), false, false),
            (String::new(), String::new()),
            false,
            true,
        );
        render("dark-900x600-dragging-vi", 900, 600);

        // 10. Dark 900x600 English with 3 monitors ("All" selected: both active tiles highlighted)
        setup(
            ColorScheme::Dark,
            Lang::En,
            3,
            3,
            make_tiles(Lang::En, None, false, false),
            (String::new(), String::new()),
            false,
            false,
        );
        render("dark-900x600-en", 900, 600);

        // 11. to 16. The pictures in the READMEs (docs/): the window, the first start, an error.
        let windows = view(
            [0x0a1f4d, 0x1c46b0, 0x4f8bf0, 0xbcd6ff],
            [0x2a5bd7, 0x0f2f86],
            gone,
            1.0,
        );
        let en_names = [
            "sunset-over-the-sea",
            "mist-on-the-mountains",
            "moon-over-the-hills",
            "green-forest",
            "northern-lights",
        ];
        for (lang, code, error) in [(Lang::Vi, "vi", vi_err), (Lang::En, "en", en_err)] {
            let named = |missing: bool| -> ModelRc<Tile> {
                let shown = make_tiles(lang, Some(0), false, missing);
                let mut tiles: Vec<Tile> = shown.iter().take(6).collect();
                tiles[0].picture = windows.clone();
                if lang == Lang::En {
                    for (tile, name) in tiles[1..].iter_mut().zip(en_names) {
                        tile.name = name.into();
                    }
                }
                ModelRc::new(VecModel::from(tiles))
            };
            for (name, height, tiles, error) in [
                ("window", 600, named(false), Default::default()),
                ("first", 600, make_empty(lang), Default::default()),
                ("error", 440, named(true), error),
            ] {
                setup(ColorScheme::Dark, lang, 2, 0, tiles, error, false, false);
                render(&format!("readme-{name}-{code}"), 900, height);
            }
        }

        // Verify keyboard navigation: Tab reaches tiles, Right/Left/Down/Up arrows move between tiles,
        // Return chooses the focused tile, Delete removes it.
        setup(
            ColorScheme::Dark,
            Lang::Vi,
            2,
            0,
            make_tiles(Lang::Vi, Some(0), false, false),
            (String::new(), String::new()),
            false,
            false,
        );
        sw_window.set_size(slint::PhysicalSize::new(900, 600));
        let chosen = Rc::new(RefCell::new(Vec::<i32>::new()));
        let removed = Rc::new(RefCell::new(Vec::<i32>::new()));
        {
            let chosen = chosen.clone();
            win.on_choose(move |idx| chosen.borrow_mut().push(idx));
        }
        {
            let removed = removed.clone();
            win.on_remove(move |idx| removed.borrow_mut().push(idx));
        }
        let press = |text: SharedString| {
            sw_window
                .window()
                .dispatch_event(slint::platform::WindowEvent::KeyPressed { text: text.clone() });
            sw_window
                .window()
                .dispatch_event(slint::platform::WindowEvent::KeyReleased { text });
            slint::platform::update_timers_and_animations();
        };
        // Tab past 3 monitor segments + Add video button -> tile 0
        for _ in 0..5 {
            press(slint::platform::Key::Tab.into());
        }
        press(slint::platform::Key::Return.into());
        // Right -> tile 1, Right -> tile 2, Left -> tile 1, Down -> tile 4 (3 cols at 900px)
        press(slint::platform::Key::RightArrow.into());
        press(slint::platform::Key::Return.into());
        press(slint::platform::Key::RightArrow.into());
        press(slint::platform::Key::Return.into());
        press(slint::platform::Key::LeftArrow.into());
        press(slint::platform::Key::DownArrow.into());
        press(slint::platform::Key::Return.into());
        press(slint::platform::Key::UpArrow.into());
        press(slint::platform::Key::Delete.into());

        assert_eq!(
            *chosen.borrow(),
            vec![0, 1, 2, 4],
            "keyboard arrow + Return navigation"
        );
        assert_eq!(*removed.borrow(), vec![1], "keyboard Up + Delete removal");
    }
}
