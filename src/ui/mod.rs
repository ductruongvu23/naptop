mod add;
mod adjust;
mod create;
mod layers;
mod library;
mod settings;

use crate::background::Remote;
use crate::cage::{self, Order};
use crate::desktop::{self, Monitor};
use crate::dialogs::Owner;
use crate::limits;
use crate::look::{Adjust, Look};
use crate::probe::{self, ComScope, Verdict};
use crate::settings::{self as app_settings, Settings};
use crate::source::{Kind, Problem, Source};
use crate::state::Status;
use crate::text::{self, Lang};
use crate::watch::PREVIEW;
use crate::{still, update, web};
use library::{Banner, LibraryState};
use settings::SettingsState;
use slint::private_unstable_api::re_exports::WindowInner;
use slint::winit_030::winit::event::WindowEvent;
use slint::winit_030::winit::platform::windows::WindowAttributesExtWindows;
use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::winit_030::{EventResult, WinitWindowAccessor};
use slint::{Color, ComponentHandle, Model, ModelRc, Timer, TimerMode, VecModel, Weak};
use std::cell::RefCell;
use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

slint::include_modules!();

pub(super) fn same_path(a: &str, b: &str) -> bool {
    a.chars()
        .flat_map(char::to_lowercase)
        .eq(b.chars().flat_map(char::to_lowercase))
}

pub(super) fn path_key(path: &str) -> String {
    path.chars().flat_map(char::to_lowercase).collect()
}

pub(super) fn select_bundled_lang(lang: Lang) {
    let _ = slint::select_bundled_translation(lang.code());
}

pub(super) fn ensure_background_running() {
    if Remote::find().is_some() {
        return;
    }
    if let Ok(exe) = std::env::current_exe() {
        let _ = Command::new(exe).arg("--background").spawn();
    }
}

/// Whether a wallpaper plays on this PC. Takes a second or so.
fn plays(source: &Source, lang: Lang) -> Result<(), Problem> {
    match source.kind {
        Kind::Video => match probe::check(&source.main_file().to_string_lossy()) {
            Verdict::Playable => Ok(()),
            Verdict::NeedsCodec(codec) => Err(Problem::NeedsCodec(codec)),
            Verdict::Unreadable => Err(Problem::Unreadable),
        },
        Kind::Web => web::available().then_some(()).ok_or(Problem::NeedsWebView),
        Kind::Scene => {
            let order = Order {
                over: false,
                source: source.clone(),
                adjust: Adjust::default(),
                look: Look::default(),
                size: (640, 360),
                refresh: 60,
                at: 5., // Some of them start in the dark.
                card: None,
                memory: 0,
                lang,
            };
            let picture = cage::try_out(&order)?;
            if source.preview.is_none()
                && crate::library::is_own(&source.dir)
                && let Ok(_com) = ComScope::init_sta()
            {
                let file = source.dir.join(PREVIEW);
                let _ = still::save_jpeg(&file, picture.size, &picture.bgra);
            }
            Ok(())
        }
    }
}

type PlaysOp = Arc<dyn Fn(&Source, Lang) -> Result<(), Problem> + Send + Sync>;
type PathOp = Arc<dyn Fn(&Path) -> windows_core::Result<()> + Send + Sync>;
type CheckOp = Arc<dyn Fn() -> Result<Option<update::Release>, update::Trouble> + Send + Sync>;
type DownloadOp = Arc<
    dyn Fn(&update::Release, &Path, &dyn Fn(u64) -> bool) -> Result<PathBuf, update::Trouble>
        + Send
        + Sync,
>;

/// External hooks so tests can replace placeholder `library` / `update` calls and IPC.
#[derive(Clone)]
pub(super) struct Services {
    pub data_dir: Arc<dyn Fn() -> Option<PathBuf> + Send + Sync>,
    pub plays: PlaysOp,
    pub recycle: PathOp,
    pub current_version: Arc<dyn Fn() -> update::Version + Send + Sync>,
    pub check_update: CheckOp,
    pub download_update: DownloadOp,
    pub install_update: PathOp,
    pub notify_reload: Arc<dyn Fn() + Send + Sync>,
}

impl Services {
    fn live() -> Self {
        Self {
            data_dir: Arc::new(crate::library::data),
            plays: Arc::new(plays),
            recycle: Arc::new(crate::library::recycle),
            current_version: Arc::new(update::current),
            check_update: Arc::new(update::newer),
            download_update: Arc::new(update::download),
            install_update: Arc::new(update::install),
            notify_reload: Arc::new(|| {
                if let Some(remote) = Remote::find() {
                    remote.reload();
                }
            }),
        }
    }
}

struct Controller {
    weak: Weak<SettingsWindow>,
    settings: Settings,
    services: Services,
    lang: Lang,
    monitors: Vec<Monitor>,
    accent: Option<[u8; 3]>,
    lib: LibraryState,
    add: add::Found,
    panel: Option<adjust::Panel>,
    create: Option<create::Work>,
    page_settings: SettingsState,
}

impl Controller {
    fn new(weak: Weak<SettingsWindow>, settings: Settings, services: Services) -> Self {
        let (region, ui_lang) = desktop::locale();
        let saved_lang = settings.language();
        let lang = text::detect(saved_lang.as_deref(), &region, ui_lang);
        let monitors = desktop::monitors();
        let items = settings.library();
        let slots = monitors
            .iter()
            .map(|m| (settings.wallpaper(&m.id), Status::Off))
            .collect();
        let general = settings.general();
        let current = (services.current_version)();

        Self {
            weak,
            settings,
            services,
            lang,
            monitors,
            accent: app_settings::windows_accent(),
            lib: LibraryState::new(items, slots),
            add: add::Found::default(),
            panel: None,
            create: None,
            page_settings: SettingsState::new(general, saved_lang.as_deref(), current),
        }
    }

    #[cfg(test)]
    fn for_test(settings: Settings, services: Services) -> Self {
        let saved_lang = settings.language();
        let items = settings.library();
        let general = settings.general();
        let current = (services.current_version)();
        Self {
            weak: Weak::default(),
            settings,
            services,
            lang: Lang::Vi,
            monitors: Vec::new(),
            accent: None,
            lib: LibraryState::new(items, Vec::new()),
            add: add::Found::default(),
            panel: None,
            create: None,
            page_settings: SettingsState::new(general, saved_lang.as_deref(), current),
        }
    }

    pub(super) fn apply_header_and_banner(&self) {
        let Some(win) = self.weak.upgrade() else {
            return;
        };
        win.set_monitor_count(self.monitors.len() as i32);
        win.set_target(self.lib.target_idx as i32);
        self.show_banner();
    }

    /// The window that Windows' own dialogs belong to.
    fn owner(&self) -> Owner {
        let mut handle = 0;
        if let Some(win) = self.weak.upgrade() {
            win.window().with_winit_window(|w| {
                if let Ok(h) = w.window_handle()
                    && let RawWindowHandle::Win32(h) = h.as_raw()
                {
                    handle = h.hwnd.get();
                }
            });
        }
        Owner(handle)
    }

    /// Slint takes the accent colour from DWM, which can still answer with an earlier one.
    fn apply_accent(&self, window: &slint::Window) {
        if let Some([r, g, b]) = self.accent {
            WindowInner::from_pub(window)
                .context()
                .set_accent_color(Color::from_rgb_u8(r, g, b));
        }
    }

    pub(super) fn refresh_from_background(&mut self) {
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
            if self.lib.target_idx > max_idx {
                self.lib.target_idx = 0;
            }
            let missing_ids: Vec<String> = self
                .monitors
                .iter()
                .filter(|m| !self.lib.wallpaper_thumbs.contains_key(&m.id))
                .map(|m| m.id.clone())
                .collect();
            library::spawn_wallpaper_thumbs(missing_ids);
            self.apply_header_and_banner();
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
        self.lib.slots = slots;

        if let Some(paused) = any_paused
            && self.lib.paused != paused
        {
            self.lib.paused = paused;
            if let Some(win) = self.weak.upgrade() {
                win.set_paused(paused);
            }
        }

        if any_unsupported && !self.lib.unsupported_dismissed {
            self.set_banner(Banner::Unsupported(app_settings::windows_build()));
        } else if !any_unsupported && matches!(self.lib.banner, Banner::Unsupported(_)) {
            self.set_banner(Banner::None);
        }

        self.accent = app_settings::windows_accent();
        if let Some(win) = self.weak.upgrade() {
            self.apply_accent(win.window());
        }

        self.sync_tiles();
        self.show_trouble();
    }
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

/// Makes the rows of a model equal to a list. Those that stay the same are not touched.
fn follow_list<T: Clone + PartialEq + 'static>(model: &VecModel<T>, next: Vec<T>) {
    while model.row_count() > next.len() {
        model.remove(model.row_count() - 1);
    }
    for (i, item) in next.into_iter().enumerate() {
        match model.row_data(i) {
            None => model.push(item),
            Some(old) if old != item => model.set_row_data(i, item),
            Some(_) => {}
        }
    }
}

/// Runs a dialog of Windows on a thread of its own, then `done` with its answer.
fn ask<T: Send + 'static>(
    owner: Owner,
    dialog: impl FnOnce(Owner) -> Option<T> + Send + 'static,
    done: impl FnOnce(Rc<RefCell<Controller>>, T) + Send + 'static,
) {
    std::thread::spawn(move || {
        if let Some(answer) = dialog(owner) {
            on_ui(move |ctrl| done(ctrl, answer));
        }
    });
}

/// Opens a file of text. The usual "open" would run a script and show a page in the browser.
fn edit_file(file: &Path) {
    if !settings::open_with("edit", &file.to_string_lossy()) {
        let _ = Command::new("notepad.exe").arg(file).spawn();
    }
}

/// Runs `f` on the window's thread. Nothing happens when the window is gone.
fn on_ui(f: impl FnOnce(Rc<RefCell<Controller>>) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || with_active_ctrl(f));
}

/// Connects what a person can do in the window with what happens then.
fn wire(window: &SettingsWindow, ctrl: &Rc<RefCell<Controller>>) {
    library::wire(window, ctrl);
    settings::wire(window, ctrl);
    add::wire(window, ctrl);
    adjust::wire(window, ctrl);
    create::wire(window, ctrl);
    let c = ctrl.clone();
    window.on_left(move |page| match page {
        Page::Add => add::close(&c),
        Page::Adjust => adjust::close(&c),
        Page::Create => create::close(&c),
        Page::Library | Page::Settings => {}
    });
}

pub fn run() -> Result<(), Box<dyn Error>> {
    // The background program keeps to some threads when it is told to, and may have started this one.
    limits::keep_to(0, None);
    ensure_background_running();

    slint::BackendSelector::new()
        .backend_name("winit".into())
        .with_winit_window_attributes_hook(|attrs| attrs.with_class_name("NaptopSettings"))
        .select()?;

    let settings = Settings::open(windows_registry::CURRENT_USER)?;
    let window = SettingsWindow::new()?;
    let ctrl = Rc::new(RefCell::new(Controller::new(
        window.as_weak(),
        settings,
        Services::live(),
    )));
    ACTIVE_CTRL.with(|slot| *slot.borrow_mut() = Some(Rc::downgrade(&ctrl)));
    let _active_guard = ActiveCtrlGuard;

    {
        let c = ctrl.borrow();
        select_bundled_lang(c.lang);
        window.set_tiles(ModelRc::from(c.lib.tiles_model.clone()));
        window.set_paused(false);
        window.set_busy(false);
        window.set_dragging(false);
        window.set_can_create(true);
        window.set_can_adjust(true);
        c.apply_header_and_banner();
        c.sync_tiles();
        c.sync_settings_to_window();
        c.name_kinds();
    }

    settings::find_cards();
    ctrl.borrow_mut().refresh_from_background();
    library::read_library(&ctrl);
    if ctrl.borrow().page_settings.general.update_check {
        settings::start_update_check(&ctrl, true);
    }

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
            WindowEvent::CloseRequested => {
                if let Ok(c) = drop_ctrl.try_borrow() {
                    c.cancel_active_download();
                }
            }
            WindowEvent::HoveredFile(_) => {
                let c = drop_ctrl.borrow();
                if !c.lib.busy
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
                    c.lib
                        .pending_drops
                        .push(path.to_string_lossy().into_owned());
                    if !c.lib.drop_flush_queued {
                        c.lib.drop_flush_queued = true;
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
                                c.lib.drop_flush_queued = false;
                                std::mem::take(&mut c.lib.pending_drops)
                            };
                            library::take_files(&ctrl, paths);
                        }
                    });
                }
            }
            _ => {}
        }
        EventResult::Propagate
    });

    wire(&window, &ctrl);

    let poll_timer = Timer::default();
    let poll_ctrl = ctrl.clone();
    poll_timer.start(TimerMode::Repeated, Duration::from_secs(1), move || {
        poll_ctrl.borrow_mut().refresh_from_background();
    });

    let res = window.run();
    adjust::close(&ctrl);
    create::close(&ctrl);
    ctrl.borrow().cancel_active_download();
    res?;
    Ok(())
}

#[cfg(test)]
pub(super) mod tests {
    use super::library::{Badge, Banner, MOON, PAUSE, PLAY, Why, Words, badge};
    use super::*;
    use slint::language::ColorScheme;
    use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
    use slint::platform::{EventLoopProxy, Platform, WindowAdapter};
    use slint::{EventLoopError, Image, Rgb8Pixel, SharedPixelBuffer, SharedString};
    use std::path::{Path, PathBuf};
    use std::sync::mpsc::Sender;
    use windows_registry::{CURRENT_USER, Key};

    pub(super) struct Scratch {
        path: String,
        key: Option<Key>,
    }

    impl Scratch {
        pub(super) fn new(name: &str) -> Self {
            let path = format!(r"Software\Naptop-test-{name}");
            let _ = CURRENT_USER.remove_tree(&path);
            let key = CURRENT_USER.create(&path).unwrap();
            Self {
                path,
                key: Some(key),
            }
        }

        pub(super) fn key(&self) -> &Key {
            self.key.as_ref().unwrap()
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            drop(self.key.take());
            let _ = CURRENT_USER.remove_tree(&self.path);
        }
    }

    pub(super) fn test_services() -> Services {
        Services {
            data_dir: Arc::new(|| None),
            plays: Arc::new(|_, _| Ok(())),
            recycle: Arc::new(|_| Ok(())),
            current_version: Arc::new(|| [0, 2, 0]),
            check_update: Arc::new(|| Ok(None)),
            download_update: Arc::new(|_, _, _| Err(update::Trouble::Cancelled)),
            install_update: Arc::new(|_| Ok(())),
            notify_reload: Arc::new(|| {}),
        }
    }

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

    /// Something that another thread wants to be done on the window's thread.
    pub(super) type Call = Box<dyn FnOnce() + Send>;

    pub(super) struct HeadlessPlatform {
        pub window: Rc<MinimalSoftwareWindow>,
        pub clock_ms: std::sync::Arc<std::sync::atomic::AtomicU64>,
        /// Where the calls go. Without it nothing comes of them.
        pub calls: Option<Sender<Call>>,
    }

    struct Calls(Sender<Call>);

    impl EventLoopProxy for Calls {
        fn quit_event_loop(&self) -> Result<(), EventLoopError> {
            Ok(())
        }

        fn invoke_from_event_loop(&self, call: Call) -> Result<(), EventLoopError> {
            let sent = self.0.send(call);
            sent.map_err(|_| EventLoopError::EventLoopTerminated)
        }
    }

    impl Platform for HeadlessPlatform {
        fn new_event_loop_proxy(&self) -> Option<Box<dyn EventLoopProxy>> {
            Some(Box::new(Calls(self.calls.clone()?)))
        }

        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
            Ok(self.window.clone())
        }

        fn duration_since_start(&self) -> Duration {
            Duration::from_millis(self.clock_ms.load(std::sync::atomic::Ordering::Relaxed))
        }
    }

    pub(super) fn write_bmp_rgb(path: &Path, width: u32, height: u32, pixels: &[Rgb8Pixel]) {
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
        Image::from_rgb8(landscape((270, 152), sky, hills, sun, height))
    }

    pub(super) const SUNSET: ([u32; 4], [u32; 2], [f32; 2], f32) = (
        [0x1b2a49, 0x8e3b60, 0xf2784b, 0xffd08a],
        [0x6b3a5e, 0x33244f],
        [0.9, 0.6],
        0.0,
    );

    pub(super) fn landscape(
        (w, h): (u32, u32),
        sky: [u32; 4],
        hills: [u32; 2],
        sun: [f32; 2],
        height: f32,
    ) -> SharedPixelBuffer<Rgb8Pixel> {
        type Rgb = [f32; 3];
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
        buf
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
            calls: None,
        }))
        .expect("set headless platform");

        let win = SettingsWindow::new().expect("create SettingsWindow");
        let gone = [9.0, 9.0]; // no sun
        let pics = [
            view(SUNSET.0, SUNSET.1, SUNSET.2, SUNSET.3),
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

        let render_scaled = |name: &str, width: u32, height: u32, scale: f32| {
            sw_window
                .window()
                .dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged {
                    scale_factor: scale,
                });
            let phys_w = (width as f32 * scale) as u32;
            let phys_h = (height as f32 * scale) as u32;
            sw_window.set_size(slint::PhysicalSize::new(phys_w, phys_h));
            // Advance past Fluent's 150 ms color/state transitions so screenshots are settled.
            slint::platform::update_timers_and_animations();
            clock_ms.fetch_add(1000, std::sync::atomic::Ordering::Relaxed);
            slint::platform::update_timers_and_animations();
            sw_window.window().request_redraw();
            let mut buf = SharedPixelBuffer::<Rgb8Pixel>::new(phys_w, phys_h);
            let drawn = sw_window.draw_if_needed(|renderer| {
                renderer.render(buf.make_mut_slice(), phys_w as usize);
            });
            assert!(drawn, "expected {name} to render");
            write_bmp_rgb(
                &out_dir.join(format!("{name}.bmp")),
                phys_w,
                phys_h,
                buf.as_slice(),
            );
        };
        let render = |name: &str, width: u32, height: u32| render_scaled(name, width, height, 1.0);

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
                        name: SharedString::default(),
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
                        problem: text::reason(&Problem::Missing, lang).short.into(),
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

        let make_empty = || -> ModelRc<Tile> {
            ModelRc::new(VecModel::from(vec![Tile {
                name: SharedString::default(),
                picture: Image::default(),
                badge: SharedString::default(),
                badge_icon: SharedString::default(),
                selected: true,
                problem: SharedString::default(),
            }]))
        };

        let setup_library = |scheme: ColorScheme,
                             lang: Lang,
                             mon_count: usize,
                             target_idx: usize,
                             tiles: ModelRc<Tile>,
                             error: Words,
                             paused: bool,
                             dragging: bool| {
            select_bundled_lang(lang);
            win.global::<Palette>().set_color_scheme(scheme);
            win.set_page(Page::Library);
            win.set_monitor_count(mon_count as i32);
            win.set_target(target_idx as i32);
            win.set_tiles(tiles);
            win.set_error_title(error.0.into());
            win.set_error_text(error.1.into());
            win.set_error_link(error.2.map_or("", |l| l.0).into());
            win.set_paused(paused);
            win.set_busy(false);
            win.set_dragging(dragging);
            win.set_can_create(false);
            win.set_can_adjust(false);
            win.set_update_bar_visible(false);
            win.set_update_status(UpdateStatus::Idle);
            win.set_update_version(SharedString::default());
            win.set_download_percent(0);
            win.set_remove_confirm_name(SharedString::default());
        };

        let setup_settings =
            |scheme: ColorScheme, lang: Lang, update_status: UpdateStatus, scroll_y: f32| {
                select_bundled_lang(lang);
                win.global::<Palette>().set_color_scheme(scheme);
                win.set_page(Page::Settings);
                win.set_autostart(true);
                win.set_language_index(0);
                win.set_fullscreen_index(0);
                win.set_battery_index(1);
                win.set_level_index(1);
                win.set_fps_index(2);
                win.set_size_index(0);
                win.set_smooth_index(0);
                let limits = win.global::<LimitsState>();
                let words = if lang == Lang::Vi {
                    ["Theo màn hình", "Không giới hạn", "50% (8 luồng)"]
                } else {
                    ["Match display", "No limit", "50% (threads: 8)"]
                };
                let cards = [
                    words[0],
                    "GeForce RTX 5050 Laptop GPU",
                    "Intel(R) UHD Graphics",
                ];
                limits.set_cards(adjust::choices(cards.into_iter()));
                limits.set_card(1);
                limits.set_threads(adjust::choices(words[1..].iter().copied()));
                limits.set_most_threads(1);
                limits.set_most_memory(0);
                limits.set_most_share(2);
                win.set_sound(true);
                win.set_sensitivity(100.0);
                win.set_current_version("0.3.0".into());
                win.set_update_check(true);
                win.set_update_status(update_status);
                win.set_update_version("0.4.0".into());
                win.set_download_percent(64);
                win.set_settings_scroll_y(scroll_y);
            };

        let codec = |name: &str, more| Banner::Unusable {
            first: name.into(),
            more,
            why: Why::Wallpaper(Problem::NeedsCodec("HEVC".into())),
        };
        let vi_err = codec("canh-bien.mkv", 0).words(Lang::Vi);
        let en_err = codec("sea.mkv", 2).words(Lang::En);

        // --- Library screenshots ---
        setup_library(
            ColorScheme::Dark,
            Lang::Vi,
            2,
            0,
            make_tiles(Lang::Vi, Some(0), false, false),
            Words::default(),
            false,
            false,
        );
        render("dark-900x600-vi", 900, 600);

        setup_library(
            ColorScheme::Light,
            Lang::Vi,
            2,
            0,
            make_tiles(Lang::Vi, Some(0), false, false),
            Words::default(),
            false,
            false,
        );
        render("light-900x600-vi", 900, 600);

        setup_library(
            ColorScheme::Dark,
            Lang::Vi,
            2,
            0,
            make_tiles(Lang::Vi, Some(0), false, false),
            Words::default(),
            false,
            false,
        );
        render("dark-640x480-vi", 640, 480);

        setup_library(
            ColorScheme::Light,
            Lang::Vi,
            2,
            0,
            make_tiles(Lang::Vi, Some(0), false, false),
            Words::default(),
            false,
            false,
        );
        render("light-640x480-vi", 640, 480);

        setup_library(
            ColorScheme::Dark,
            Lang::Vi,
            2,
            0,
            make_empty(),
            Words::default(),
            false,
            false,
        );
        render("dark-900x600-empty-vi", 900, 600);

        setup_library(
            ColorScheme::Light,
            Lang::En,
            2,
            0,
            make_empty(),
            Words::default(),
            false,
            false,
        );
        render("light-900x600-empty-en", 900, 600);

        setup_library(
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

        setup_library(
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

        setup_library(
            ColorScheme::Dark,
            Lang::Vi,
            2,
            0,
            make_tiles(Lang::Vi, Some(0), false, false),
            Words::default(),
            false,
            true,
        );
        render("dark-900x600-dragging-vi", 900, 600);

        setup_library(
            ColorScheme::Dark,
            Lang::En,
            3,
            3,
            make_tiles(Lang::En, None, false, false),
            Words::default(),
            false,
            false,
        );
        render("dark-900x600-en", 900, 600);

        // Library with update bar (available) + Create & Adjust visible (Picture 1 layout)
        setup_library(
            ColorScheme::Dark,
            Lang::Vi,
            2,
            0,
            make_tiles(Lang::Vi, Some(0), false, false),
            Words::default(),
            false,
            false,
        );
        win.set_can_create(true);
        win.set_can_adjust(true);
        win.set_update_bar_visible(true);
        win.set_update_status(UpdateStatus::Available);
        win.set_update_version("0.4.0".into());
        render("library-update-dark-900x600-vi", 900, 600);
        render("library-update-dark-640x480-vi", 640, 480);

        // Library with update bar (English, light)
        setup_library(
            ColorScheme::Light,
            Lang::En,
            2,
            0,
            make_tiles(Lang::En, Some(0), false, false),
            Words::default(),
            false,
            false,
        );
        win.set_can_create(true);
        win.set_can_adjust(true);
        win.set_update_bar_visible(true);
        win.set_update_status(UpdateStatus::Available);
        win.set_update_version("0.4.0".into());
        render("library-update-light-900x600-en", 900, 600);

        // Library downloading update
        win.set_update_status(UpdateStatus::Downloading);
        win.set_download_percent(64);
        render("library-downloading-light-900x600-en", 900, 600);

        setup_library(
            ColorScheme::Dark,
            Lang::Vi,
            2,
            0,
            make_tiles(Lang::Vi, Some(0), false, false),
            Words::default(),
            false,
            false,
        );
        win.set_update_bar_visible(true);
        win.set_update_status(UpdateStatus::Downloading);
        win.set_update_version("0.4.0".into());
        win.set_download_percent(42);
        render("library-downloading-dark-900x600-vi", 900, 600);

        // Library remove confirmation dialog
        setup_library(
            ColorScheme::Dark,
            Lang::Vi,
            2,
            0,
            make_tiles(Lang::Vi, Some(0), false, false),
            Words::default(),
            false,
            false,
        );
        win.set_remove_confirm_name("dong-ho-suong-nui".into());
        render("library-remove-confirm-dark-900x600-vi", 900, 600);
        render("library-remove-confirm-dark-640x480-vi", 640, 480);

        setup_library(
            ColorScheme::Light,
            Lang::En,
            2,
            0,
            make_tiles(Lang::En, Some(0), false, false),
            Words::default(),
            false,
            false,
        );
        win.set_remove_confirm_name("mist-clock".into());
        render("library-remove-confirm-light-900x600-en", 900, 600);

        // --- Settings screenshots (top & bottom, both languages, light & dark, 640x480, 200%) ---
        setup_settings(ColorScheme::Dark, Lang::Vi, UpdateStatus::Latest, 0.0);
        render("settings-top-dark-900x600-vi", 900, 600);
        win.set_settings_scroll_y(-280.0);
        render("settings-mid-dark-900x600-vi", 900, 600);
        win.set_settings_scroll_y(-560.0);
        render("settings-bottom-dark-900x600-vi", 900, 600);

        setup_settings(ColorScheme::Light, Lang::Vi, UpdateStatus::Available, 0.0);
        render("settings-top-light-900x600-vi", 900, 600);
        win.set_settings_scroll_y(-560.0);
        render("settings-bottom-light-900x600-vi", 900, 600);

        setup_settings(ColorScheme::Dark, Lang::En, UpdateStatus::Latest, 0.0);
        render("settings-top-dark-900x600-en", 900, 600);
        win.set_settings_scroll_y(-280.0);
        render("settings-mid-dark-900x600-en", 900, 600);
        win.set_settings_scroll_y(-560.0);
        render("settings-bottom-dark-900x600-en", 900, 600);

        setup_settings(ColorScheme::Light, Lang::En, UpdateStatus::Downloading, 0.0);
        render("settings-top-light-900x600-en", 900, 600);
        win.set_settings_scroll_y(-280.0);
        render("settings-mid-light-900x600-en", 900, 600);
        win.set_settings_scroll_y(-560.0);
        render("settings-bottom-light-900x600-en", 900, 600);

        // Narrow 640x480 settings (top, mid, bottom)
        setup_settings(ColorScheme::Dark, Lang::Vi, UpdateStatus::Changed, 0.0);
        render("settings-top-dark-640x480-vi", 640, 480);
        win.set_settings_scroll_y(-380.0);
        render("settings-mid-dark-640x480-vi", 640, 480);
        win.set_settings_scroll_y(-620.0);
        render("settings-limits-dark-640x480-vi", 640, 480);
        win.set_settings_scroll_y(-1080.0);
        render("settings-bottom-dark-640x480-vi", 640, 480);

        setup_settings(ColorScheme::Light, Lang::En, UpdateStatus::Offline, 0.0);
        render("settings-top-light-640x480-en", 640, 480);
        win.set_settings_scroll_y(-1080.0);
        render("settings-bottom-light-640x480-en", 640, 480);

        // 200% scaling check at 640x480 logical (1280x960 physical)
        setup_settings(ColorScheme::Dark, Lang::Vi, UpdateStatus::Latest, 0.0);
        render_scaled("settings-200pct-dark-640x480-vi", 640, 480, 2.0);
        setup_library(
            ColorScheme::Dark,
            Lang::Vi,
            2,
            0,
            make_tiles(Lang::Vi, Some(0), false, false),
            Words::default(),
            false,
            false,
        );
        render_scaled("library-200pct-dark-640x480-vi", 640, 480, 2.0);

        // --- Add page ---
        let setup_add = |scheme: ColorScheme, lang: Lang, count: usize| {
            select_bundled_lang(lang);
            win.global::<Palette>().set_color_scheme(scheme);
            let names = match lang {
                Lang::Vi => [
                    "Hoàng hôn trên biển",
                    "Sương trên núi",
                    "Đồng hồ trong mưa",
                    "Rừng xanh",
                    "Cực quang",
                    "Thành phố về đêm, có tên rất dài",
                    "Tuyết rơi",
                    "Sao băng",
                ],
                Lang::En => [
                    "Sunset over the sea",
                    "Mist on the mountains",
                    "Clock in the rain",
                    "Green forest",
                    "Northern lights",
                    "City at night, which has a long name",
                    "Snowfall",
                    "Shooting stars",
                ],
            };
            let problem = |p: Problem| -> SharedString { text::reason(&p, lang).short.into() };
            let tile = |i: usize| FoundTile {
                name: names[i % names.len()].into(),
                picture: if i == 7 {
                    Image::default()
                } else {
                    pics[i % pics.len()].clone()
                },
                problem: match i {
                    9 => problem(Problem::ThreeD),
                    10 => problem(Problem::NeedsBase("1".into())),
                    11 => problem(Problem::Program),
                    _ => SharedString::default(),
                },
                added: i == 4,
                chosen: matches!(i, 0 | 2 | 3),
            };
            let state = win.global::<AddState>();
            state.set_tiles(ModelRc::new((0..count).map(tile).collect::<VecModel<_>>()));
            state.set_chosen(3);
            win.set_page(Page::Add);
        };
        setup_add(ColorScheme::Dark, Lang::Vi, 12);
        render("add-dark-900x600-vi", 900, 600);
        render("add-dark-640x480-vi", 640, 480);
        setup_add(ColorScheme::Light, Lang::En, 12);
        render("add-light-900x600-en", 900, 600);

        // --- Adjust panel ---
        let setup_adjust = |scheme: ColorScheme, lang: Lang, kind: usize, scroll: f32| {
            setup_library(
                scheme,
                lang,
                2,
                0,
                make_tiles(lang, Some(0), false, false),
                Words::default(),
                false,
                false,
            );
            win.set_can_create(true);
            win.set_can_adjust(true);
            let state = win.global::<AdjustState>();
            let say = |vi: &'static str, en: &'static str| match lang {
                Lang::Vi => vi,
                Lang::En => en,
            };
            state.set_title(say("Đồng hồ trong mưa, bản có tên dài", "Clock in the rain").into());
            state.set_message(SharedString::default());
            state.set_is_video(kind == 0);
            state.set_is_web(kind == 2);
            state.set_has_layers(kind == 3);
            state.set_has_code(kind == 3);
            state.set_back_name(if kind == 1 {
                say("mua-dem.mp4", "rainy-night.mp4").into()
            } else {
                "".into()
            });
            state.set_back_picture(pics[4].clone());
            state.set_back_missing(false);
            state.set_fit(0);
            state.set_level(0);
            state.set_cards(adjust::choices(
                [
                    say("Theo cài đặt chung", "Same as in Settings"),
                    say("Theo màn hình", "Match display"),
                    "GeForce RTX 5050 Laptop GPU",
                    "Intel(R) UHD Graphics",
                ]
                .into_iter(),
            ));
            state.set_card(2);
            state.set_net(false);
            let row = |kind, label: &str| OptionRow {
                kind,
                label: label.into(),
                max: 100.0,
                step: 1.0,
                ..OptionRow::default()
            };
            let rows = vec![
                row(OptionKind::Heading, say("Đồng hồ", "Clock")),
                OptionRow {
                    on: true,
                    ..row(OptionKind::Switch, say("Hiện giây", "Show seconds"))
                },
                OptionRow {
                    number: 72.0,
                    text: "72".into(),
                    ..row(OptionKind::Slider, say("Cỡ chữ", "Size"))
                },
                OptionRow {
                    choices: adjust::choices(
                        [say("24 giờ", "24 hours"), say("12 giờ", "12 hours")].into_iter(),
                    ),
                    ..row(OptionKind::List, say("Kiểu giờ", "Format"))
                },
                OptionRow {
                    color: Color::from_rgb_u8(0x5c, 0xc8, 0xff),
                    ..row(OptionKind::Color, say("Màu chữ", "Color"))
                },
                OptionRow {
                    text: say("Xin chào", "Hello").into(),
                    ..row(OptionKind::Text, say("Lời chào", "Greeting"))
                },
                row(
                    OptionKind::Note,
                    say(
                        "Để trống lời chào thì chỉ hiện giờ.",
                        "Leave the greeting empty to see only the time.",
                    ),
                ),
                OptionRow {
                    on: true,
                    text: "la-cay.png".into(),
                    ..row(OptionKind::File, say("Ảnh lá rơi", "Picture of the leaves"))
                },
                row(
                    OptionKind::File,
                    say("Âm thanh nền của tác giả", "Sound of the author"),
                ),
            ];
            let rows = if matches!(kind, 1 | 2) {
                rows
            } else {
                Vec::new()
            };
            state.set_rows(ModelRc::new(VecModel::from(rows)));
            state.set_scroll_y(scroll);
            win.set_page(Page::Adjust);
        };
        setup_adjust(ColorScheme::Dark, Lang::Vi, 1, 0.0);
        render("adjust-dark-900x600-vi", 900, 600);
        setup_adjust(ColorScheme::Dark, Lang::Vi, 1, -200.0);
        render("adjust-bottom-dark-900x600-vi", 900, 600);
        setup_adjust(ColorScheme::Light, Lang::En, 2, -300.0);
        render("adjust-web-light-900x600-en", 900, 600);
        setup_adjust(ColorScheme::Light, Lang::Vi, 0, 0.0);
        render("adjust-video-light-900x600-vi", 900, 600);
        setup_adjust(ColorScheme::Dark, Lang::Vi, 3, 0.0);
        win.global::<AdjustState>().set_message(
            "Trong mã có lỗi:\nscript.js:12: ReferenceError: layr is not defined".into(),
        );
        render("adjust-own-dark-640x480-vi", 640, 480);

        // Reset scale factor to 1.0 for README renders and keyboard tests
        sw_window
            .window()
            .dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: 1.0 });

        // --- The pictures of the README ---
        let windows = view(
            [0x0a1f4d, 0x1c46b0, 0x4f8bf0, 0xbcd6ff],
            [0x2a5bd7, 0x0f2f86],
            gone,
            1.0,
        );
        for (lang, code, error) in [(Lang::Vi, "vi", vi_err), (Lang::En, "en", en_err)] {
            let names = match lang {
                Lang::Vi => [
                    "Hoàng hôn trên biển",
                    "Sương trên núi",
                    "Trăng trên đồi",
                    "Rừng xanh",
                    "Cực quang",
                ],
                Lang::En => [
                    "Sunset over the sea",
                    "Mist on the mountains",
                    "Moon over the hills",
                    "Green forest",
                    "Northern lights",
                ],
            };
            let named = |missing: bool| -> ModelRc<Tile> {
                let shown = make_tiles(lang, Some(0), false, missing);
                let mut tiles: Vec<Tile> = shown.iter().take(6).collect();
                tiles[0].picture = windows.clone();
                for (tile, name) in tiles[1..].iter_mut().zip(names) {
                    tile.name = name.into();
                }
                ModelRc::new(VecModel::from(tiles))
            };
            for (name, height, tiles, error) in [
                ("window", 600, named(false), Default::default()),
                ("first", 600, make_empty(), Default::default()),
                ("error", 440, named(true), error),
            ] {
                setup_library(ColorScheme::Dark, lang, 2, 0, tiles, error, false, false);
                win.set_can_create(true);
                win.set_can_adjust(true);
                render(&format!("readme-{name}-{code}"), 900, height);
            }
            setup_add(ColorScheme::Dark, lang, 9);
            render(&format!("readme-add-{code}"), 900, 600);
            setup_adjust(ColorScheme::Dark, lang, 1, 0.0);
            win.set_tiles(named(false));
            win.global::<AdjustState>().set_title(names[0].into());
            render(&format!("readme-adjust-{code}"), 900, 600);
        }

        // --- Keyboard navigation test: Library ---
        setup_library(
            ColorScheme::Dark,
            Lang::Vi,
            2,
            0,
            make_tiles(Lang::Vi, Some(0), false, false),
            Words::default(),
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
        // Tab past 3 monitor segments + Add wallpaper button -> tile 0
        for _ in 0..5 {
            press(slint::platform::Key::Tab.into());
        }
        press(slint::platform::Key::Return.into());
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

        // --- Keyboard navigation test: Settings page + Esc back ---
        setup_settings(ColorScheme::Dark, Lang::Vi, UpdateStatus::Latest, 0.0);
        sw_window.set_size(slint::PhysicalSize::new(900, 600));
        let levels_clicked = Rc::new(RefCell::new(Vec::<i32>::new()));
        let checked_updates = Rc::new(RefCell::new(0usize));
        let github_clicked = Rc::new(RefCell::new(0usize));
        {
            let levels_clicked = levels_clicked.clone();
            win.on_set_level(move |idx| levels_clicked.borrow_mut().push(idx));
        }
        {
            let checked_updates = checked_updates.clone();
            win.on_check_updates(move || *checked_updates.borrow_mut() += 1);
        }
        {
            let github_clicked = github_clicked.clone();
            win.on_open_github(move || *github_clicked.borrow_mut() += 1);
        }
        // Tab order on SettingsPage:
        // 1: Back, 2: Autostart, 3: Language, 4: Fullscreen, 5: Battery, 6: Level[0] ("Saving")
        for _ in 0..6 {
            press(slint::platform::Key::Tab.into());
        }
        press(slint::platform::Key::RightArrow.into()); // Level[1]
        press(slint::platform::Key::RightArrow.into()); // Level[2] ("Nice")
        press(slint::platform::Key::Return.into());
        assert_eq!(
            *levels_clicked.borrow(),
            vec![2],
            "keyboard reached graphics segments"
        );
        // Continue tabbing: Level[3], Level[4], FPS, Resolution, AA, Card, CPU, RAM, GPU
        let share = Rc::new(RefCell::new(Vec::<i32>::new()));
        {
            let share = share.clone();
            let limits = win.global::<LimitsState>();
            limits.on_set_share(move |i| share.borrow_mut().push(i));
        }
        for _ in 0..9 {
            press(slint::platform::Key::Tab.into());
        }
        press(slint::platform::Key::DownArrow.into());
        assert_eq!(*share.borrow(), vec![3], "keyboard changed the GPU limit");
        // Sound, Sensitivity, UpdateCheck, Check now
        for _ in 0..4 {
            press(slint::platform::Key::Tab.into());
        }
        press(slint::platform::Key::Return.into());
        assert_eq!(
            *checked_updates.borrow(),
            1,
            "keyboard reached Check now button"
        );
        // Next Tab lands on GitHub link
        press(slint::platform::Key::Tab.into());
        press(slint::platform::Key::Return.into());
        assert_eq!(*github_clicked.borrow(), 1, "keyboard reached GitHub link");

        // Press Escape from inside Settings page -> must return to Library page
        press(slint::platform::Key::Escape.into());
        assert_eq!(
            win.get_page(),
            Page::Library,
            "Escape should return to Library page"
        );

        // --- Keyboard navigation test: Add page ---
        let log = Rc::new(RefCell::new(Vec::<String>::new()));
        let note = |what: &'static str| {
            let log = log.clone();
            move || log.borrow_mut().push(what.into())
        };
        let taken = || std::mem::take(&mut *log.borrow_mut()).join(" ");
        use slint::platform::Key as K;
        let state = win.global::<AddState>();
        state.on_back(note("back"));
        state.on_add(note("add"));
        state.on_pick_files(note("files"));
        {
            let log = log.clone();
            state.on_toggle(move |i| log.borrow_mut().push(i.to_string()));
        }
        setup_add(ColorScheme::Dark, Lang::Vi, 12);
        let go = |keys: &[K]| keys.iter().for_each(|k| press((*k).into()));
        slint::platform::update_timers_and_animations();
        go(&[
            K::Tab,
            K::Return,
            K::Tab,
            K::Space,
            K::RightArrow,
            K::RightArrow,
            K::Space,
        ]);
        go(&[K::DownArrow, K::Return, K::LeftArrow, K::UpArrow, K::Return]);
        assert_eq!(taken(), "back 0 2 5 1");
        // Tab leaves the tiles, and comes back to the one it left.
        go(&[
            K::Tab,
            K::Return,
            K::Tab,
            K::Return,
            K::Backtab,
            K::Backtab,
            K::Return,
        ]);
        go(&[K::Escape]);
        assert_eq!(taken(), "files add 1 back");

        // --- Keyboard navigation test: Adjust panel ---
        let state = win.global::<AdjustState>();
        state.on_back(note("back"));
        state.on_pick_back(note("pick"));
        state.on_clear_back(note("clear"));
        state.on_reset(note("reset"));
        state.on_edit_layers(note("layers"));
        {
            let log = log.clone();
            state.on_set_on(move |i, on| log.borrow_mut().push(format!("{i}={on}")));
        }
        {
            let log = log.clone();
            state.on_set_number(move |i, n| log.borrow_mut().push(format!("{i}={n}")));
        }
        setup_adjust(ColorScheme::Dark, Lang::Vi, 1, 0.0);
        slint::platform::update_timers_and_animations();
        go(&[K::Escape]);
        assert_eq!(
            taken(),
            "back",
            "the panel has the keyboard as soon as it opens"
        );
        // Close, add a layer, remove the video, choose another one, the switch, the slider.
        go(&[K::Tab, K::Return, K::Tab, K::Return]);
        go(&[K::Tab, K::Return, K::Tab, K::Return]);
        go(&[K::Tab, K::Space, K::Tab, K::RightArrow]);
        assert_eq!(taken(), "back layers clear pick 1=false 2=73");

        // --- A wallpaper far down is scrolled to ---
        let seen = Rc::new(RefCell::new((0, 0)));
        {
            let seen = seen.clone();
            win.on_seen(move |first, last| *seen.borrow_mut() = (first, last));
        }
        let mut many: Vec<Tile> = make_tiles(Lang::Vi, Some(0), false, false).iter().collect();
        many.extend(vec![many[1].clone(); 40]);
        let many = ModelRc::new(VecModel::from(many));
        setup_library(
            ColorScheme::Dark,
            Lang::Vi,
            2,
            0,
            many,
            Words::default(),
            false,
            false,
        );
        slint::platform::update_timers_and_animations();
        assert_eq!(seen.borrow().0, 0);
        win.set_show_tile(30);
        slint::platform::update_timers_and_animations();
        slint::platform::update_timers_and_animations();
        assert_eq!(win.get_show_tile(), -1);
        let (first, last) = *seen.borrow();
        assert!(first > 0 && first <= 30 && last >= 30, "{first} to {last}");
    }
}
