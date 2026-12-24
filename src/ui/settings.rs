use super::adjust::choices;
use super::{
    Controller, LimitsState, SettingsWindow, UpdateStatus, on_ui, select_bundled_lang,
    with_active_ctrl,
};
use crate::cards::{self, Card};
use crate::desktop;
use crate::limits;
use crate::look::{Battery, General, Level, Limits, Look};
use crate::text::{self, Lang};
use crate::update::{Release, Trouble, Version};
use slint::ComponentHandle;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

const GITHUB_URL: &str = "https://github.com/ductruongvu23/naptop";
const GITHUB_LICENSE_URL: &str = "https://github.com/ductruongvu23/naptop/blob/main/LICENSE";
const RELEASE_PAGE_PREFIX: &str = "https://github.com/ductruongvu23/naptop/";

pub(super) fn open_external(target: &str) {
    open_with("open", target);
}

/// Does what Windows would do with a file, a folder or an address. False when it cannot.
#[allow(unsafe_code)]
pub(super) fn open_with(verb: &str, target: &str) -> bool {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows_core::HSTRING;

    // SAFETY: Both texts outlive the call.
    let done = unsafe {
        ShellExecuteW(
            None,
            &HSTRING::from(verb),
            &HSTRING::from(target),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    done.0 as usize > 32
}

fn file_next_to_exe(name: &str) -> Option<PathBuf> {
    let dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    let path = dir.join(name);
    path.is_file().then_some(path)
}

pub(super) fn format_version(v: Version) -> String {
    format!("{}.{}.{}", v[0], v[1], v[2])
}

pub(super) fn language_index(saved: Option<&str>) -> i32 {
    match saved {
        Some(s) if s.eq_ignore_ascii_case("vi") => 1,
        Some(s) if s.eq_ignore_ascii_case("en") => 2,
        _ => 0,
    }
}

fn index_in(values: &[u32], needle: u32, fallback: usize) -> i32 {
    values.iter().position(|&v| v == needle).unwrap_or(fallback) as i32
}

/// The names for a list that begins with these entries. Empty when there is nothing to pick.
pub(super) fn card_names(first: &[&'static str], cards: &[Card]) -> Vec<String> {
    match cards {
        [] | [_] => Vec::new(),
        _ => {
            let first = first.iter().map(|s| s.to_string());
            first.chain(cards.iter().map(|c| c.name.clone())).collect()
        }
    }
}

/// Where a card is among the names, after `before` other entries. One that is not in this PC now
/// counts as that of the display.
pub(super) fn card_index(cards: &[Card], id: &str, before: i32) -> i32 {
    let at = cards.iter().position(|c| c.id == id);
    at.map_or(before - 1, |i| i as i32 + before)
}

pub(super) struct SettingsState {
    pub general: General,
    /// The graphics cards of this PC. Windows takes a moment to list them.
    pub cards: Vec<Card>,
    pub language_idx: i32,
    pub current_version: String,
    pub update_status: UpdateStatus,
    pub available: Option<Release>,
    pub dismissed_version: Option<Version>,
    pub download_percent: i32,
    pub update_busy: bool,
    pub cancel_download: Arc<AtomicBool>,
}

impl SettingsState {
    pub(super) fn new(general: General, saved_lang: Option<&str>, current: Version) -> Self {
        Self {
            general,
            cards: Vec::new(),
            language_idx: language_index(saved_lang),
            current_version: format_version(current),
            update_status: UpdateStatus::Idle,
            available: None,
            dismissed_version: None,
            download_percent: 0,
            update_busy: false,
            cancel_download: Arc::new(AtomicBool::new(false)),
        }
    }

    pub(super) fn update_bar_visible(&self) -> bool {
        if self.update_status == UpdateStatus::Downloading {
            return true;
        }
        match &self.available {
            Some(rel) => self.dismissed_version != Some(rel.version),
            None => false,
        }
    }

    pub(super) fn update_version_text(&self) -> String {
        self.available
            .as_ref()
            .map(|r| format_version(r.version))
            .unwrap_or_default()
    }

    pub(super) fn apply_check_result(
        &mut self,
        result: Result<Option<Release>, Trouble>,
        silent: bool,
    ) {
        self.update_busy = false;
        match result {
            Ok(Some(release)) => {
                self.available = Some(release);
                self.update_status = UpdateStatus::Available;
            }
            Ok(None) => {
                self.available = None;
                if !silent {
                    self.update_status = UpdateStatus::Latest;
                }
            }
            Err(_) => {
                if !silent {
                    self.update_status = UpdateStatus::Offline;
                }
            }
        }
    }

    pub(super) fn apply_download_result(&mut self, result: Result<(), Trouble>) {
        self.update_busy = false;
        self.download_percent = 0;
        match result {
            Ok(()) => {
                // Installer is starting and will close Naptop; stay in a calm state if still open.
                self.update_status = if self.available.is_some() {
                    UpdateStatus::Available
                } else {
                    UpdateStatus::Idle
                };
            }
            Err(Trouble::Cancelled) => {
                self.update_status = if self.available.is_some() {
                    UpdateStatus::Available
                } else {
                    UpdateStatus::Idle
                };
            }
            Err(Trouble::Changed) => {
                self.update_status = UpdateStatus::Changed;
            }
            Err(Trouble::Offline | Trouble::NoRelease) => {
                self.update_status = UpdateStatus::Offline;
            }
            Err(Trouble::File(_)) => {
                self.update_status = UpdateStatus::FileError;
            }
        }
    }

    pub(super) fn dismiss_bar(&mut self) {
        if let Some(rel) = &self.available {
            self.dismissed_version = Some(rel.version);
        }
    }
}

impl Controller {
    pub(super) fn sync_settings_to_window(&self) {
        let Some(win) = self.weak.upgrade() else {
            return;
        };
        let g = &self.page_settings.general;
        let shown = g.level.look(g.custom);

        win.set_autostart(self.settings.autostart());
        win.set_language_index(self.page_settings.language_idx);
        win.set_fullscreen_index(i32::from(g.only_that_display));
        win.set_battery_index(g.battery as i32);
        win.set_level_index(g.level.number() as i32);
        win.set_fps_index(index_in(&Look::FPS, shown.fps, 2));
        win.set_size_index(index_in(&Look::SIZE, shown.size, 0));
        win.set_smooth_index(index_in(&Look::SMOOTH, shown.smooth, 0));
        win.set_sound(g.sound);
        win.set_sensitivity(g.sensitivity as f32);
        win.set_update_check(g.update_check);
        win.set_current_version(self.page_settings.current_version.clone().into());
        self.sync_limits(&win);
        self.sync_update_to_window();
    }

    fn sync_limits(&self, win: &SettingsWindow) {
        let (state, t) = (win.global::<LimitsState>(), text::strings(self.lang));
        let SettingsState { general, cards, .. } = &self.page_settings;
        let names = card_names(&[t.card_of_display], cards);
        state.set_cards(choices(names.iter().map(String::as_str)));
        state.set_card(card_index(cards, general.card.as_deref().unwrap_or(""), 1));
        let all = limits::threads();
        let threads = Limits::threads_of(all);
        let names = threads.iter().map(|&n| match n {
            0 => t.no_limit.to_string(),
            n => {
                let percent = (n * 100).div_ceil(all).to_string();
                let text = t.threads.replace("{percent}", &percent);
                text.replace("{n}", &n.to_string())
            }
        });
        let names: Vec<String> = names.collect();
        state.set_threads(choices(names.iter().map(String::as_str)));
        let l = general.limits;
        // The processor can have other threads than when this was chosen.
        let near = threads.iter().position(|&n| (1..=l.threads).contains(&n));
        let near = near.filter(|_| l.threads < all).unwrap_or(0);
        state.set_most_threads(near as i32);
        state.set_most_memory(index_in(&Limits::MEMORY, l.memory, 0));
        state.set_most_share(index_in(&Limits::SHARE, l.share, 0));
    }

    fn set_card_choice(&mut self, idx: i32) {
        let cards = &self.page_settings.cards;
        let card = usize::try_from(idx - 1).ok().and_then(|i| cards.get(i));
        self.page_settings.general.card = card.map(|c| c.id.clone());
        self.save_general();
    }

    fn set_limit(
        &mut self,
        choices: &[u32],
        idx: i32,
        limit: impl FnOnce(&mut Limits) -> &mut u32,
    ) {
        let Some(&most) = choices.get(idx as usize) else {
            return;
        };
        *limit(&mut self.page_settings.general.limits) = most;
        self.save_general();
    }

    pub(super) fn sync_update_to_window(&self) {
        let Some(win) = self.weak.upgrade() else {
            return;
        };
        win.set_update_status(self.page_settings.update_status);
        win.set_update_version(self.page_settings.update_version_text().into());
        win.set_download_percent(self.page_settings.download_percent);
        win.set_update_bar_visible(self.page_settings.update_bar_visible());
    }

    fn save_general(&mut self) {
        if let Err(err) = self.settings.set_general(&self.page_settings.general) {
            self.record_save_error(err);
            return;
        }
        (self.services.notify_reload)();
        self.sync_settings_to_window();
    }

    pub(super) fn set_autostart(&mut self, want: bool) {
        let res = if want {
            match std::env::current_exe() {
                Ok(exe) => {
                    let s = exe.to_string_lossy().into_owned();
                    self.settings.set_autostart(Some(&s))
                }
                Err(_) => Err(windows_core::Error::from_hresult(
                    windows::Win32::Foundation::E_FAIL,
                )),
            }
        } else {
            self.settings.set_autostart(None)
        };
        if let Err(err) = res {
            self.record_save_error(err);
        } else {
            (self.services.notify_reload)();
        }
        let actual = self.settings.autostart();
        if let Some(win) = self.weak.upgrade() {
            win.set_autostart(actual);
        }
    }

    pub(super) fn set_language_choice(&mut self, idx: i32) {
        let res = match idx {
            1 => self.settings.set_language("vi"),
            2 => self.settings.set_language("en"),
            _ => self.settings.forget_language(),
        };
        if let Err(err) = res {
            self.record_save_error(err);
            self.sync_settings_to_window();
            return;
        }
        self.page_settings.language_idx = idx.clamp(0, 2);
        let next_lang = match self.page_settings.language_idx {
            1 => Lang::Vi,
            2 => Lang::En,
            _ => {
                let (region, ui_lang) = desktop::locale();
                text::detect(None, &region, ui_lang)
            }
        };
        self.lang = next_lang;
        select_bundled_lang(next_lang);
        (self.services.notify_reload)();
        self.apply_header_and_banner();
        self.sync_tiles();
        self.sync_settings_to_window();
        self.name_kinds();
    }

    pub(super) fn set_fullscreen_choice(&mut self, idx: i32) {
        self.page_settings.general.only_that_display = idx == 1;
        self.save_general();
    }

    pub(super) fn set_battery_choice(&mut self, idx: i32) {
        let b = Battery::ALL.get(idx as usize).copied().unwrap_or_default();
        self.page_settings.general.battery = b;
        self.save_general();
    }

    pub(super) fn set_graphics_level(&mut self, idx: i32) {
        self.page_settings.general.level = Level::from_number(idx.max(0) as u32);
        self.save_general();
    }

    fn customize_look(&mut self, edit: impl FnOnce(&mut Look)) {
        let mut look = self
            .page_settings
            .general
            .level
            .look(self.page_settings.general.custom);
        look.auto = false;
        edit(&mut look);
        self.page_settings.general.custom = look;
        self.page_settings.general.level = Level::Custom;
        self.save_general();
    }

    pub(super) fn set_fps_choice(&mut self, idx: i32) {
        let Some(&fps) = Look::FPS.get(idx as usize) else {
            return;
        };
        self.customize_look(|l| l.fps = fps);
    }

    pub(super) fn set_size_choice(&mut self, idx: i32) {
        let Some(&size) = Look::SIZE.get(idx as usize) else {
            return;
        };
        self.customize_look(|l| l.size = size);
    }

    pub(super) fn set_smooth_choice(&mut self, idx: i32) {
        let Some(&smooth) = Look::SMOOTH.get(idx as usize) else {
            return;
        };
        self.customize_look(|l| l.smooth = smooth);
    }

    pub(super) fn set_sound_enabled(&mut self, on: bool) {
        self.page_settings.general.sound = on;
        self.save_general();
    }

    pub(super) fn set_sensitivity(&mut self, value: i32) {
        let clamped = value.clamp(25, 200) as u32;
        if self.page_settings.general.sensitivity == clamped {
            return;
        }
        self.page_settings.general.sensitivity = clamped;
        self.save_general();
    }

    pub(super) fn set_update_check(&mut self, on: bool) {
        self.page_settings.general.update_check = on;
        self.save_general();
    }

    pub(super) fn cancel_active_download(&self) {
        self.page_settings
            .cancel_download
            .store(true, Ordering::Release);
    }
}

pub(super) fn start_update_check(ctrl: &Rc<RefCell<Controller>>, silent: bool) {
    let check_fn = {
        let mut c = ctrl.borrow_mut();
        if c.page_settings.update_busy {
            return;
        }
        c.page_settings.update_busy = true;
        if !silent {
            c.page_settings.update_status = UpdateStatus::Checking;
            c.sync_update_to_window();
        }
        c.services.check_update.clone()
    };

    std::thread::spawn(move || {
        let result = check_fn();
        let _ = slint::invoke_from_event_loop(move || {
            with_active_ctrl(|ctrl| {
                let mut c = ctrl.borrow_mut();
                c.page_settings.apply_check_result(result, silent);
                c.sync_update_to_window();
            });
        });
    });
}

pub(super) fn start_update_download(ctrl: &Rc<RefCell<Controller>>) {
    let (release, folder, cancel, download_fn, install_fn) = {
        let mut c = ctrl.borrow_mut();
        if c.page_settings.update_busy {
            return;
        }
        let Some(release) = c.page_settings.available.clone() else {
            return;
        };
        let Some(data_dir) = (c.services.data_dir)() else {
            c.page_settings.update_status = UpdateStatus::FileError;
            c.sync_update_to_window();
            return;
        };
        let folder = data_dir.join("Update");
        if std::fs::create_dir_all(&folder).is_err() {
            c.page_settings.update_status = UpdateStatus::FileError;
            c.sync_update_to_window();
            return;
        }
        c.page_settings.update_busy = true;
        c.page_settings.update_status = UpdateStatus::Downloading;
        c.page_settings.download_percent = 0;
        c.page_settings
            .cancel_download
            .store(false, Ordering::Release);
        c.sync_update_to_window();
        (
            release,
            folder,
            c.page_settings.cancel_download.clone(),
            c.services.download_update.clone(),
            c.services.install_update.clone(),
        )
    };

    std::thread::spawn(move || {
        let last_pct = AtomicI32::new(-1);
        let total = release.size;
        let outcome = download_fn(&release, &folder, &|bytes| {
            if cancel.load(Ordering::Acquire) {
                return false;
            }
            let pct = bytes
                .saturating_mul(100)
                .checked_div(total)
                .unwrap_or(0)
                .min(100) as i32;
            if last_pct.swap(pct, Ordering::Relaxed) != pct {
                let _ = slint::invoke_from_event_loop(move || {
                    with_active_ctrl(|ctrl| {
                        let mut c = ctrl.borrow_mut();
                        if c.page_settings.update_status == UpdateStatus::Downloading {
                            c.page_settings.download_percent = pct;
                            c.sync_update_to_window();
                        }
                    });
                });
            }
            true
        });

        let final_result: Result<(), Trouble> = match outcome {
            Ok(file) => {
                if cancel.load(Ordering::Acquire) {
                    let _ = std::fs::remove_file(&file);
                    Err(Trouble::Cancelled)
                } else {
                    install_fn(&file).map_err(|e| Trouble::File(e.code().0))
                }
            }
            Err(err) => Err(err),
        };

        let _ = slint::invoke_from_event_loop(move || {
            with_active_ctrl(|ctrl| {
                let mut c = ctrl.borrow_mut();
                c.page_settings.apply_download_result(final_result);
                c.sync_update_to_window();
            });
        });
    });
}

fn wire_limits(window: &SettingsWindow, ctrl: &Rc<RefCell<Controller>>) {
    let state = window.global::<LimitsState>();
    let c = ctrl.clone();
    state.on_set_card(move |i| c.borrow_mut().set_card_choice(i));
    let c = ctrl.clone();
    state.on_set_threads(move |i| {
        let threads = Limits::threads_of(limits::threads());
        c.borrow_mut().set_limit(&threads, i, |l| &mut l.threads);
    });
    let c = ctrl.clone();
    state.on_set_memory(move |i| {
        c.borrow_mut()
            .set_limit(&Limits::MEMORY, i, |l| &mut l.memory);
    });
    let c = ctrl.clone();
    state.on_set_share(move |i| {
        c.borrow_mut()
            .set_limit(&Limits::SHARE, i, |l| &mut l.share)
    });
}

/// Lists the graphics cards without letting the window wait for them.
pub(super) fn find_cards() {
    std::thread::spawn(|| {
        let cards = cards::all();
        on_ui(move |ctrl| {
            let mut c = ctrl.borrow_mut();
            c.page_settings.cards = cards;
            c.sync_settings_to_window();
        });
    });
}

pub(super) fn wire(window: &SettingsWindow, ctrl: &Rc<RefCell<Controller>>) {
    wire_limits(window, ctrl);
    {
        let c = ctrl.clone();
        window.on_toggle_autostart(move |on| {
            c.borrow_mut().set_autostart(on);
        });
    }
    {
        let c = ctrl.clone();
        window.on_set_language(move |idx| {
            c.borrow_mut().set_language_choice(idx);
        });
    }
    {
        let c = ctrl.clone();
        window.on_set_fullscreen(move |idx| {
            c.borrow_mut().set_fullscreen_choice(idx);
        });
    }
    {
        let c = ctrl.clone();
        window.on_set_battery(move |idx| {
            c.borrow_mut().set_battery_choice(idx);
        });
    }
    {
        let c = ctrl.clone();
        window.on_set_level(move |idx| {
            c.borrow_mut().set_graphics_level(idx);
        });
    }
    {
        let c = ctrl.clone();
        window.on_set_fps(move |idx| {
            c.borrow_mut().set_fps_choice(idx);
        });
    }
    {
        let c = ctrl.clone();
        window.on_set_size(move |idx| {
            c.borrow_mut().set_size_choice(idx);
        });
    }
    {
        let c = ctrl.clone();
        window.on_set_smooth(move |idx| {
            c.borrow_mut().set_smooth_choice(idx);
        });
    }
    {
        let c = ctrl.clone();
        window.on_toggle_sound(move |on| {
            c.borrow_mut().set_sound_enabled(on);
        });
    }
    {
        let c = ctrl.clone();
        window.on_set_sensitivity(move |v| {
            c.borrow_mut().set_sensitivity(v);
        });
    }
    {
        let c = ctrl.clone();
        window.on_toggle_update_check(move |on| {
            c.borrow_mut().set_update_check(on);
        });
    }
    {
        let c = ctrl.clone();
        window.on_check_updates(move || {
            start_update_check(&c, false);
        });
    }
    {
        let c = ctrl.clone();
        window.on_install_update(move || {
            start_update_download(&c);
        });
    }
    {
        let c = ctrl.clone();
        window.on_cancel_update(move || {
            c.borrow().cancel_active_download();
        });
    }
    {
        let c = ctrl.clone();
        window.on_dismiss_update_bar(move || {
            let mut b = c.borrow_mut();
            b.page_settings.dismiss_bar();
            b.sync_update_to_window();
        });
    }
    {
        let c = ctrl.clone();
        window.on_open_release_notes(move || {
            let url = c
                .borrow()
                .page_settings
                .available
                .as_ref()
                .map(|r| r.page.clone());
            if let Some(url) = url
                && url.starts_with(RELEASE_PAGE_PREFIX)
            {
                open_external(&url);
            }
        });
    }
    window.on_open_github(|| {
        open_external(GITHUB_URL);
    });
    window.on_open_mit_license(|| {
        if let Some(path) = file_next_to_exe("LICENSE.txt") {
            open_external(&path.to_string_lossy());
        } else {
            open_external(GITHUB_LICENSE_URL);
        }
    });
    window.on_open_third_party_licenses(|| {
        if let Some(path) = file_next_to_exe("THIRD-PARTY.txt") {
            open_external(&path.to_string_lossy());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;
    use crate::ui::tests::{Scratch, test_services};
    use std::sync::atomic::AtomicUsize;

    fn sample_release(ver: Version) -> Release {
        Release {
            version: ver,
            page: format!(
                "https://github.com/ductruongvu23/naptop/releases/tag/v{}.{}.{}",
                ver[0], ver[1], ver[2]
            ),
            url: format!(
                "https://github.com/ductruongvu23/naptop/releases/download/v{}.{}.{}/Naptop-Setup-{}.{}.{}.exe",
                ver[0], ver[1], ver[2], ver[0], ver[1], ver[2]
            ),
            size: 1000,
            sha256: [0; 32],
        }
    }

    #[test]
    fn changing_a_graphics_list_turns_level_into_custom_from_shown_values() {
        let scratch = Scratch::new("ui_settings_graphics");
        let s = Settings::open(scratch.key()).unwrap();
        let reloads = Arc::new(AtomicUsize::new(0));
        let mut services = test_services();
        {
            let reloads = reloads.clone();
            services.notify_reload = Arc::new(move || {
                reloads.fetch_add(1, Ordering::Relaxed);
            });
        }

        let mut ctrl = Controller::for_test(s, services);
        // Start on Nice: (60 fps, 100%, 2x).
        ctrl.set_graphics_level(Level::Nice.number() as i32);
        assert_eq!(ctrl.settings.general().level, Level::Nice);

        // Changing Resolution to 75% (index 1) must switch to Custom while keeping 60 fps and 2x!
        ctrl.set_size_choice(1);
        let g = ctrl.settings.general();
        assert_eq!(g.level, Level::Custom);
        assert_eq!(g.custom.fps, 60);
        assert_eq!(g.custom.size, 75);
        assert_eq!(g.custom.smooth, 2);
        assert_eq!(reloads.load(Ordering::Relaxed), 2);

        // Changing Anti-aliasing to 4x (index 2) keeps 60 fps and 75%.
        ctrl.set_smooth_choice(2);
        let g = ctrl.settings.general();
        assert_eq!(g.level, Level::Custom);
        assert_eq!((g.custom.fps, g.custom.size, g.custom.smooth), (60, 75, 4));
    }

    #[test]
    fn settings_changes_persist_and_reload() {
        let scratch = Scratch::new("ui_settings_persist");
        let s = Settings::open(scratch.key()).unwrap();
        let reloads = Arc::new(AtomicUsize::new(0));
        let mut services = test_services();
        {
            let reloads = reloads.clone();
            services.notify_reload = Arc::new(move || {
                reloads.fetch_add(1, Ordering::Relaxed);
            });
        }

        let mut ctrl = Controller::for_test(s, services);
        ctrl.set_language_choice(1);
        assert_eq!(ctrl.settings.language().as_deref(), Some("vi"));
        ctrl.set_language_choice(2);
        assert_eq!(ctrl.settings.language().as_deref(), Some("en"));
        ctrl.set_language_choice(0);
        assert_eq!(ctrl.settings.language(), None);

        ctrl.set_fullscreen_choice(1);
        ctrl.set_battery_choice(Battery::Stop as i32);
        ctrl.set_sound_enabled(false);
        ctrl.set_sensitivity(150);
        ctrl.set_update_check(false);

        let g = ctrl.settings.general();
        assert!(g.only_that_display);
        assert_eq!(g.battery, Battery::Stop);
        assert!(!g.sound);
        assert_eq!(g.sensitivity, 150);
        assert!(!g.update_check);
        assert_eq!(reloads.load(Ordering::Relaxed), 8);
    }

    #[test]
    fn a_card_and_limits_are_kept() {
        let scratch = Scratch::new("ui_settings_limits");
        let s = Settings::open(scratch.key()).unwrap();
        let mut ctrl = Controller::for_test(s, test_services());
        let card = |id: &str| Card {
            id: id.into(),
            name: format!("Card {id}"),
            luid: Default::default(),
        };
        ctrl.page_settings.cards = vec![card("a"), card("b")];
        ctrl.set_card_choice(2);
        ctrl.set_limit(&Limits::threads_of(16), 2, |l| &mut l.threads);
        ctrl.set_limit(&Limits::MEMORY, 1, |l| &mut l.memory);
        ctrl.set_limit(&Limits::SHARE, 3, |l| &mut l.share);
        ctrl.set_limit(&Limits::SHARE, -1, |l| &mut l.share);
        let g = ctrl.settings.general();
        assert_eq!(g.card.as_deref(), Some("b"));
        let limits = (g.limits.threads, g.limits.memory, g.limits.share);
        assert_eq!(limits, (4, 512, 30));
        ctrl.set_card_choice(0);
        assert_eq!(ctrl.settings.general().card, None);

        let cards = &ctrl.page_settings.cards;
        assert_eq!(card_names(&["x"], cards), ["x", "Card a", "Card b"]);
        assert!(card_names(&["x"], &cards[..1]).is_empty());
        assert_eq!(card_index(cards, "b", 2), 3);
        // Neither the display's own nor one that is gone is in the list.
        assert_eq!(
            (card_index(cards, "", 1), card_index(cards, "c", 2)),
            (0, 1)
        );
    }

    #[test]
    fn update_state_handles_silent_check_dismiss_and_errors() {
        let mut st = SettingsState::new(General::default(), None, [0, 2, 0]);
        assert!(!st.update_bar_visible());

        // Silent startup failure stays silent.
        st.update_busy = true;
        st.apply_check_result(Err(Trouble::Offline), true);
        assert_eq!(st.update_status, UpdateStatus::Idle);
        assert!(!st.update_bar_visible());

        // Manual check offline shows offline answer.
        st.update_busy = true;
        st.apply_check_result(Err(Trouble::Offline), false);
        assert_eq!(st.update_status, UpdateStatus::Offline);

        // Manual check up-to-date shows latest answer.
        st.update_busy = true;
        st.apply_check_result(Ok(None), false);
        assert_eq!(st.update_status, UpdateStatus::Latest);

        // Available update shows bar and settings status.
        let r = sample_release([0, 3, 0]);
        st.update_busy = true;
        st.apply_check_result(Ok(Some(r)), false);
        assert_eq!(st.update_status, UpdateStatus::Available);
        assert_eq!(st.update_version_text(), "0.3.0");
        assert!(st.update_bar_visible());

        // Closing the bar hides it for this version, while Settings still allows installing.
        st.dismiss_bar();
        assert!(!st.update_bar_visible());
        assert_eq!(st.update_status, UpdateStatus::Available);
        assert!(st.available.is_some());

        // Download mismatch shows Changed answer; cancel returns to Available.
        st.update_busy = true;
        st.update_status = UpdateStatus::Downloading;
        assert!(st.update_bar_visible());
        st.apply_download_result(Err(Trouble::Changed));
        assert_eq!(st.update_status, UpdateStatus::Changed);

        st.update_busy = true;
        st.update_status = UpdateStatus::Downloading;
        st.apply_download_result(Err(Trouble::Cancelled));
        assert_eq!(st.update_status, UpdateStatus::Available);
    }
}
