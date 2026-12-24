//! The page that makes a wallpaper out of layers. Every change is stored by itself.

use super::adjust::{self, Rows, choices, file_name, number_text, number_value};
use super::layers::{self, Editor, Place, Pointer};
use super::library::{self, Banner, Known};
use super::settings::open_external;
use super::{
    Controller, CreateState, KindRow, LayerRow, OptionKind, Page, Palette, ReactionRow,
    SettingsWindow, ask, edit_file, follow_list, on_ui, same_path,
};
use crate::cage::{self, Cage, Canvas, News, Picture};
use crate::cards;
use crate::coverage::Rect;
use crate::dialogs;
use crate::library as files;
use crate::live::{Listener, Live, Way};
use crate::look::{Adjust, Look};
use crate::probe::{self, ComScope, Verdict};
use crate::scene::Wants;
use crate::scene::native::{self, CAUSES, CHANGES, Date, Design, KINDS, Template};
use crate::scene::run::today;
use crate::scene::text::families;
use crate::song::{Playback, Song};
use crate::sound::Levels;
use crate::source::{self, Kind, Maker, Problem, Source};
use crate::still;
use crate::text::{self, Lang};
use crate::watch::{self, Watch};
use serde_json::{Value, json};
use slint::private_unstable_api::re_exports::WindowInner;
use slint::{
    ComponentHandle, Image, Model, ModelRc, Rgb8Pixel, SharedPixelBuffer, SharedString, Timer,
    TimerMode, VecModel,
};
use std::cell::RefCell;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LUID};

/// How often the preview shows a new picture.
const EVERY: Duration = Duration::from_millis(33);
/// A change is stored this long after the last one.
const SAVE_AFTER: Duration = Duration::from_millis(300);
/// The preview is made again when its place has not changed its size for this long.
const SIZE_AFTER: Duration = Duration::from_millis(300);
/// More pixels in a row would only cost time.
const WIDEST: f32 = 1280.;
const SHADERS: &str = "*.hlsl";

/// The wallpaper that is on the page.
pub(super) struct Work {
    folder: PathBuf,
    editor: Editor,
    below: Option<Below>,
    /// Just made from a template. The person can still go back as if nothing had happened.
    fresh: bool,
    /// When something was changed that the file does not have yet.
    changed: Option<Instant>,
    /// What the file says.
    stored: String,
    /// What is wrong in the file since somebody else wrote it.
    wrong: String,
    /// What is wrong in its script or its shaders.
    trouble: String,
    /// Why something did not work.
    message: String,
    /// A few words next to the title.
    status: String,
    rows: Rows,
    /// The layer that `rows` are about.
    about: String,
    layers: Rc<VecModel<LayerRow>>,
    reactions: Rc<VecModel<ReactionRow>>,
    fonts: Vec<String>,
    today: Date,
    view: View,
    /// Made-up music instead of what this PC plays.
    pretend: bool,
    live: Option<Live>,
    _watch: Option<Watch>,
    _timer: Timer,
}

/// Another wallpaper, when the layers of the page lie on top of that.
struct Below {
    /// As the library writes it.
    path: String,
    /// What the preview shows of it, a picture or a video.
    picture: Option<String>,
}

/// The preview. A process of its own draws it.
struct View {
    cage: Option<Cage>,
    /// News of an earlier process mean nothing any more.
    number: u64,
    /// In pixels: that of the pictures, and that of the place on the page.
    size: (u32, u32),
    room: (u32, u32),
    since: Instant,
    /// Pixels for one point of the page.
    scale: f32,
    /// Where the layers are.
    places: Vec<(String, Place)>,
    picture: Option<Picture>,
    /// The frame changed, the picture did not.
    again: bool,
    /// The process does not know the last change.
    behind: bool,
    failed: bool,
    seen: bool,
    wants: Wants,
    song: Option<Arc<Song>>,
    begun: Instant,
}

impl View {
    fn new() -> View {
        View {
            cage: None,
            number: 0,
            size: (0, 0),
            room: (0, 0),
            since: Instant::now(),
            scale: 1.,
            places: Vec::new(),
            picture: None,
            again: false,
            behind: false,
            failed: false,
            seen: true,
            wants: Wants::default(),
            song: None,
            begun: Instant::now(),
        }
    }

    fn end(&mut self) {
        self.cage = None;
        self.number = 0;
        self.wants = Wants::default();
        self.song = None;
    }
}

/// Writes `naptop.json`. Whatever happens, either the old one or the new one is there.
pub(super) fn store(folder: &Path, text: &str) -> io::Result<()> {
    let temp = folder.join("naptop.json.tmp");
    let write = || {
        let mut file = File::create(&temp)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, folder.join(native::FILE))
    };
    write().inspect_err(|_| {
        let _ = fs::remove_file(&temp);
    })
}

/// Makes a file that did not exist, and says how it is called.
fn new_file(folder: &Path, stem: &str, ending: &str, text: &str) -> io::Result<String> {
    let mut n = 1;
    loop {
        let name = match n {
            1 => format!("{stem}.{ending}"),
            n => format!("{stem} {n}.{ending}"),
        };
        match File::create_new(folder.join(&name)) {
            Ok(mut file) => {
                file.write_all(text.as_bytes())?;
                return Ok(name);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => n += 1,
            Err(e) => return Err(e),
        }
    }
}

/// The script of a wallpaper. Makes one to start from when there is none.
pub(super) fn script(folder: &Path, design: &mut Design, lang: Lang) -> io::Result<PathBuf> {
    if let Some(name) = &design.script {
        let file = folder.join(name);
        if !file.is_file() {
            fs::write(&file, native::sample_script(lang))?;
        }
        return Ok(file);
    }
    let name = new_file(folder, "script", "js", native::sample_script(lang))?;
    let file = folder.join(&name);
    design.script = Some(name);
    Ok(file)
}

/// Made-up music: a drum twice a second, and tones that wander about.
fn music(t: f32) -> Levels {
    let hit = |every: f32, fall: f32| (-(t % every) * fall).exp();
    let (drum, hat) = (hit(0.5, 6.), hit(0.25, 14.));
    std::array::from_fn(|i| {
        let (side, high) = ((i / 64) as f32, (i % 64) as f32 / 63.);
        let tone = (t * 1.3 + high * 9. + side).sin() * (t * 0.7 - high * 5.).sin();
        let tone = tone.max(0.) * (1. - high * 0.5);
        let low = (1. - high * 4.).max(0.);
        (0.12 + 0.4 * tone + 0.8 * drum * low + 0.5 * hat * high * high).min(1.)
    })
}

fn made_up_song(lang: Lang) -> Arc<Song> {
    let t = text::strings(lang);
    Arc::new(Song {
        title: t.song.into(),
        artist: t.artist.into(),
        album: String::new(),
        state: Playback::Playing,
        cover: Vec::new(),
    })
}

/// Shows the page for the `naptop.json` of a wallpaper, or lets the person choose a template first.
pub(super) fn open(ctrl: &Rc<RefCell<Controller>>, wallpaper: Option<&Path>) {
    let Some(file) = wallpaper else {
        return show_templates(ctrl, "");
    };
    let lang = ctrl.borrow().lang;
    let read = fs::read_to_string(file);
    let design = match &read {
        Ok(text) => Design::read(text).map_err(|t| text::in_code(&t.to_string(), lang)),
        Err(_) => Err(text::reason(&Problem::Missing, lang).long),
    };
    match (design, file.parent()) {
        (Ok(design), Some(folder)) => begin(ctrl, folder, design, false, None),
        (Err(why), _) => adjust::tell(ctrl, why),
        _ => {}
    }
}

/// Shows the page for the layers that lie on top of a wallpaper that was not made in Naptop. At first
/// there are none.
pub(super) fn open_on_top(
    ctrl: &Rc<RefCell<Controller>>,
    path: String,
    source: Source,
    adjust: Adjust,
) {
    let lang = ctrl.borrow().lang;
    let read = |file: &String| Some((PathBuf::from(file), fs::read_to_string(file).ok()?));
    let (folder, design, fresh) = match adjust.top.as_ref().and_then(read) {
        Some((file, text)) => match (Design::read(&text), file.parent()) {
            (Ok(design), Some(folder)) => (folder.to_path_buf(), design, false),
            (Err(t), _) => return adjust::tell(ctrl, text::in_code(&t.to_string(), lang)),
            _ => return,
        },
        None => {
            let title = text::strings(lang).layers_on;
            let design = Design {
                title: title.replace("{title}", &source.title),
                layers: Vec::new(),
                script: None,
            };
            match write_new(ctrl, &design) {
                Ok(folder) => (folder, design, true),
                Err(err) => return adjust::tell(ctrl, not_saved(err, lang)),
            }
        }
    };
    // The panel would write the settings of the wallpaper again as it knows them.
    adjust::close(ctrl);
    let still = folder.join(watch::PREVIEW);
    let picture = match source.kind {
        Kind::Video => Some(source.main_file()),
        Kind::Scene if still.is_file() => Some(still.clone()), // From the last time.
        _ => source.preview.clone(),
    };
    let below = Below {
        path,
        picture: picture.map(|p| p.to_string_lossy().into_owned()),
    };
    begin(ctrl, &folder, design, fresh, Some(below));
    if source.kind != Kind::Scene {
        return;
    }
    let (size, card) = ctrl.borrow().display();
    std::thread::spawn(move || {
        if let Some(picture) = first_picture(source, adjust, size, card, lang)
            && let Ok(_com) = ComScope::init_sta()
            && still::save_jpeg(&still, picture.size, &picture.bgra).is_ok()
        {
            on_ui(move |ctrl| {
                let mut c = ctrl.borrow_mut();
                if let Some(w) = c.create.as_mut().filter(|w| w.folder == folder)
                    && let Some(below) = &mut w.below
                {
                    below.picture = Some(still.to_string_lossy().into_owned());
                    w.view.end(); // The next one shows it.
                    w.view.failed = false;
                }
            });
        }
    });
}

/// What a wallpaper with effects looks like on a display. Takes a second or so.
fn first_picture(
    source: Source,
    adjust: Adjust,
    (w, h): (u32, u32),
    card: Option<LUID>,
    lang: Lang,
) -> Option<Picture> {
    let scale = (WIDEST / w as f32).min(1.);
    let order = cage::Order {
        source,
        adjust,
        over: false,
        look: Look::default(),
        size: ((w as f32 * scale) as u32, (h as f32 * scale) as u32),
        refresh: 60,
        at: 5., // Some of them start in the dark.
        card,
        memory: 0,
        lang,
    };
    cage::try_out(&order).ok()
}

fn show_templates(ctrl: &Rc<RefCell<Controller>>, message: &str) {
    if let Some(win) = ctrl.borrow().weak.upgrade() {
        let state = win.global::<CreateState>();
        state.set_choosing(true);
        state.set_message(message.into());
        win.set_page(Page::Create);
    }
}

/// The person chose one of the templates.
fn start(ctrl: &Rc<RefCell<Controller>>, which: i32) {
    let (lang, owner) = {
        let c = ctrl.borrow();
        (c.lang, c.owner())
    };
    let which = match which {
        0 => Template::ClockOnVideo,
        1 => Template::SoundWave,
        2 => Template::Snow,
        3 => Template::Empty,
        _ => return start_page(ctrl),
    };
    let mut design = native::template(which, lang);
    if which != Template::ClockOnVideo {
        return make(ctrl, design);
    }
    ask(
        owner,
        move |owner| pick(owner, "video", lang),
        move |ctrl, picked| match picked {
            Ok(file) => {
                design.layers[0].json.insert("file".into(), json!(file));
                make(&ctrl, design);
            }
            Err(why) => show_templates(&ctrl, &why),
        },
    );
}

/// A folder for a new wallpaper, which does not exist yet.
fn new_folder(ctrl: &Rc<RefCell<Controller>>, title: &str) -> io::Result<PathBuf> {
    let data = (ctrl.borrow().services.data_dir)();
    let all = data.ok_or(io::ErrorKind::NotFound)?.join("Wallpapers");
    fs::create_dir_all(&all)?;
    Ok(files::free_folder(&all, title))
}

fn not_saved(err: io::Error, lang: Lang) -> String {
    let code = windows_core::Error::from(err).code().0;
    Banner::NotSaved(code).words(lang).0
}

fn write_new(ctrl: &Rc<RefCell<Controller>>, design: &Design) -> io::Result<PathBuf> {
    let folder = new_folder(ctrl, &design.title)?;
    fs::create_dir(&folder)?;
    store(&folder, &design.text())?;
    Ok(folder)
}

fn make(ctrl: &Rc<RefCell<Controller>>, design: Design) {
    let made = write_new(ctrl, &design);
    let lang = ctrl.borrow().lang;
    // With a video of the person it is theirs already.
    let fresh = design.files().is_empty();
    match made {
        Ok(folder) => begin(ctrl, &folder, design, fresh, None),
        Err(err) => return show_templates(ctrl, &not_saved(err, lang)),
    }
    if let Some(w) = ctrl.borrow_mut().create.as_mut().filter(|_| !fresh) {
        w.changed = Some(Instant::now()); // So that it goes into the library.
    }
}

/// A web page has no layers. It plays at once, and its files open where they can be edited.
fn start_page(ctrl: &Rc<RefCell<Controller>>) {
    let lang = ctrl.borrow().lang;
    let title = match lang {
        Lang::Vi => "Trang của tôi",
        Lang::En => "My page",
    };
    let made = new_folder(ctrl, title).and_then(|folder| {
        native::page_template(&folder, title, lang)?;
        Ok(folder)
    });
    match made {
        Ok(folder) => {
            if let Some(win) = ctrl.borrow().weak.upgrade() {
                win.set_page(Page::Library);
            }
            library::import(ctrl, vec![folder.to_string_lossy().into_owned()]);
            open_external(&folder.to_string_lossy());
            edit_file(&folder.join("index.html"));
        }
        Err(err) => show_templates(ctrl, &not_saved(err, lang)),
    }
}

fn begin(
    ctrl: &Rc<RefCell<Controller>>,
    folder: &Path,
    design: Design,
    fresh: bool,
    below: Option<Below>,
) {
    close(ctrl);
    let weak = Rc::downgrade(ctrl);
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, EVERY, move || {
        if let Some(ctrl) = weak.upgrade() {
            tick(&ctrl);
        }
    });
    let watch = Watch::new(folder, || on_ui(|ctrl| look_again(&ctrl)));
    let mut c = ctrl.borrow_mut();
    c.create = Some(Work {
        folder: folder.into(),
        stored: design.text(),
        editor: Editor::new(design),
        below,
        fresh,
        changed: None,
        wrong: String::new(),
        trouble: String::new(),
        message: String::new(),
        status: String::new(),
        rows: Rows::new(Vec::new()),
        about: String::new(),
        layers: Rc::default(),
        reactions: Rc::default(),
        fonts: Vec::new(),
        today: today().1,
        view: View::new(),
        pretend: true,
        live: None,
        _watch: watch.ok(),
        _timer: timer,
    });
    c.show_work();
    if let Some(win) = c.weak.upgrade() {
        let state = win.global::<CreateState>();
        state.set_picture(Image::default());
        state.set_scroll_y(0.);
        state.set_choosing(false);
        win.set_page(Page::Create);
    }
    let folder = folder.to_path_buf();
    std::thread::spawn(move || {
        let fonts = families();
        on_ui(move |ctrl| {
            let mut c = ctrl.borrow_mut();
            if let Some(w) = c.create.as_mut().filter(|w| w.folder == folder) {
                w.fonts = fonts;
                w.about.clear();
                c.show_work();
            }
        });
    });
}

/// Stores what is not stored yet and stops the preview. The page or the window is about to close.
pub(super) fn close(ctrl: &Rc<RefCell<Controller>>) {
    let done = {
        let mut c = ctrl.borrow_mut();
        let kept = c.keep_work();
        let Some(mut w) = c.create.take() else { return };
        w.view.end();
        let kept = kept.map_err(|err| c.record_save_error(err.into())).is_ok();
        let no_layers = w.below.is_some() && w.editor.design.layers.is_empty();
        if w.fresh {
            drop(w._watch.take());
            let _ = fs::remove_file(w.folder.join(native::FILE));
            if w.below.is_some() {
                let _ = fs::remove_file(w.folder.join(watch::PREVIEW));
            }
            let _ = fs::remove_dir(&w.folder); // Only when nobody put anything into it.
            None
        } else if no_layers && kept {
            drop(w._watch.take());
            if let Err(err) = (c.services.recycle)(&w.folder) {
                c.record_save_error(err);
            }
            None
        } else if w.below.is_some() {
            None
        } else {
            w.save_picture();
            Some(w.path())
        }
    };
    if let Some(path) = done {
        {
            let mut c = ctrl.borrow_mut();
            let known = Known::read(Path::new(&path), c.lang);
            c.forget(&path);
            c.learn(&path, known);
            if let (Some(win), Some(tile)) = (c.weak.upgrade(), c.tile_of(&path)) {
                win.set_show_tile(tile as i32);
            }
        }
        library::load_pictures(ctrl);
    }
}

impl Work {
    /// As the library writes it.
    fn path(&self) -> String {
        let file = self.folder.join(native::FILE);
        file.to_string_lossy().into_owned()
    }

    /// What the library shows.
    fn save_picture(&self) {
        if let Some(p) = &self.view.picture
            && let Ok(_com) = ComScope::init_sta()
        {
            let _ = still::save_jpeg(&self.folder.join(watch::PREVIEW), p.size, &p.bgra);
        }
    }

    /// Starts a process that draws the preview.
    fn draw(&mut self, card: Option<LUID>, lang: Lang) {
        static LAST: AtomicU64 = AtomicU64::new(0);
        self.view.end();
        self.view.size = self.view.room;
        self.view.number = LAST.fetch_add(1, Relaxed) + 1;
        self.view.seen = true;
        let order = cage::Order {
            source: Source {
                path: self.folder.join(native::FILE),
                kind: Kind::Scene,
                maker: Maker::Naptop,
                title: self.editor.design.title.clone(),
                dir: self.folder.clone(),
                file: native::FILE.into(),
                own: self.folder.clone(),
                preview: None,
                items: Vec::new(),
            },
            adjust: Adjust {
                back: self.below.as_ref().and_then(|b| b.picture.clone()),
                ..Adjust::default()
            },
            over: self.below.is_some(),
            look: Look {
                fps: 30,
                size: 100,
                smooth: 2,
                ..Look::default()
            },
            size: self.view.size,
            refresh: 60,
            at: 0.,
            card,
            memory: 0,
            lang,
        };
        let number = self.view.number;
        let tell = move |news| on_ui(move |ctrl| hear(&ctrl, number, news));
        match Cage::start(&order, Canvas::Memory, tell) {
            Ok(cage) => {
                self.view.cage = Some(cage);
                self.view.behind = true; // The file can be older than what is on the page.
            }
            Err(err) => self.fail(err.code().0, lang),
        }
    }

    fn fail(&mut self, code: i32, lang: Lang) {
        self.view.end();
        self.view.failed = true;
        let code = format!("0x{:08X}", code as u32);
        self.message = text::strings(lang).no_preview.replace("{code}", &code);
    }

    /// Sound and song come from this PC, unless the person wants made-up ones.
    fn listen(&mut self, sound: bool, sensitivity: u32) {
        let Some(cage) = &self.view.cage else { return };
        if self.pretend && self.live.is_none() {
            return;
        }
        let live = self.live.get_or_insert_with(|| Live::new(HWND::default()));
        live.set_sound(sound, sensitivity);
        live.listen(Listener {
            token: 0,
            wants: Wants {
                sound: self.view.wants.sound && !self.pretend,
                mouse: false,
                song: self.view.wants.song && !self.pretend,
            },
            rate: 30,
            area: Rect::new(0, 0, 1, 1),
            way: Way::Scene(cage.live()),
        });
    }

    /// Tells the preview what is new. True when the page needs a new picture.
    fn go_on(&mut self, seen: bool, lang: Lang) -> bool {
        let view = &mut self.view;
        let Some(cage) = &view.cage else { return false };
        if view.seen != seen {
            view.seen = seen;
            cage.play(seen);
        }
        if !seen {
            return false;
        }
        if std::mem::take(&mut view.behind) {
            cage.design(&self.editor.design.text());
        }
        if self.pretend && view.wants.sound {
            let now = view.begun.elapsed().as_secs_f32();
            cage.live().write(Some(&music(now)), None);
        }
        if view.wants.song {
            let song = match (self.pretend, &view.song) {
                (true, Some(old)) if old.title == text::strings(lang).song => None,
                (true, _) => Some(made_up_song(lang)),
                (false, _) => self.live.as_ref().and_then(Live::song),
            };
            let same = |s: &Arc<Song>| view.song.as_ref().is_some_and(|old| Arc::ptr_eq(old, s));
            if let Some(song) = song.filter(|s| !same(s)) {
                cage.song(&song);
                view.song = Some(song);
            }
        }
        if let Some(picture) = cage.picture() {
            view.picture = Some(picture);
            view.again = true;
        }
        std::mem::take(&mut view.again) && view.picture.is_some()
    }

    /// The picture with a frame around the chosen layer.
    fn image(&self, accent: [u8; 3]) -> Image {
        let Some(p) = &self.view.picture else {
            return Image::default();
        };
        let mut buffer = SharedPixelBuffer::<Rgb8Pixel>::new(p.size.0, p.size.1);
        let pixels = buffer.make_mut_slice();
        for (to, [b, g, r, _]) in pixels.iter_mut().zip(p.bgra.as_chunks::<4>().0) {
            *to = Rgb8Pixel::new(*r, *g, *b);
        }
        if let Some(place) = self.editor.frame(&self.view.places) {
            let scale = p.size.0 as f32 / self.view.room.0.max(1) as f32 * self.view.scale;
            layers::draw_frame(pixels, p.size, place, scale, accent);
        }
        Image::from_rgb8(buffer)
    }

    /// The options of the chosen layer.
    fn show_options(&mut self, lang: Lang) {
        let editor = &self.editor;
        let Some(layer) = editor.chosen() else {
            self.about.clear();
            self.rows = Rows::new(Vec::new());
            return;
        };
        let lost = |rows: &Rows| {
            let mut all = rows.model.iter();
            all.any(|r| r.kind == OptionKind::List && r.choice < 0)
        };
        let about = format!("{} {}", layer.kind(), layer.name);
        if about == self.about {
            self.rows.refresh(|item| (editor.value(&item.key), false));
        }
        // A list that does not have the value, such as a font of another PC, is made again.
        if about != self.about || lost(&self.rows) {
            let items = layers::items(layer, &self.today, &self.fonts, lang);
            self.rows = Rows::new(items);
            self.rows.refresh(|item| (editor.value(&item.key), false));
            self.about = about;
        }
    }

    fn show_reactions(&self) {
        let all = self.editor.chosen().map(|l| l.reactions());
        let row = |(i, (cause, change, by)): (usize, (usize, usize, f32))| {
            let (all, at) = layers::amounts(by.into());
            let words: Vec<String> = all
                .iter()
                .map(|a| format!("{}%", number_text(*a)))
                .collect();
            let old = self.reactions.row_data(i).map(|r| r.amounts);
            let same =
                |old: &ModelRc<SharedString>| old.iter().eq(words.iter().map(String::as_str));
            ReactionRow {
                cause: cause as i32,
                change: change as i32,
                // The list stays the same one, because the person may have it open.
                amounts: old
                    .filter(same)
                    .unwrap_or_else(|| choices(words.iter().map(String::as_str))),
                amount: at as i32,
            }
        };
        let rows = all.into_iter().flatten().enumerate().map(row).collect();
        follow_list(&self.reactions, rows);
    }
}

impl Controller {
    /// The display that the wallpaper is made for: its size, and the card that draws there.
    fn display(&self) -> ((u32, u32), Option<LUID>) {
        let at = self.targeted_monitor_indices().first().copied();
        let display = at.and_then(|i| self.monitors.get(i));
        let size = display.map_or((0, 0), |m| m.rect.size());
        let size = if size.0 == 0 || size.1 == 0 {
            (16, 9)
        } else {
            size
        };
        let picked = self.page_settings.general.card.as_deref();
        let picked = picked.and_then(cards::find).map(|c| c.luid);
        (size, picked.or(display.and_then(|m| m.card)))
    }

    /// Brings the page up to date.
    fn show_work(&mut self) {
        let (lang, used) = (self.lang, self.used());
        let screens = self.targeted_monitor_indices().len();
        let ((width, height), _) = self.display();
        let (Some(win), Some(w)) = (self.weak.upgrade(), &mut self.create) else {
            return;
        };
        let state = win.global::<CreateState>();
        let design = &w.editor.design;
        let row = |l: &native::Layer| {
            let kind = KINDS.iter().position(|k| *k == l.kind());
            let icon = layers::kinds(lang)[kind.unwrap_or(KINDS.len() - 1)].0;
            let name = match file_name(l.text("file")) {
                file if file.is_empty() || l.name.contains(&file) => l.name.clone(),
                file => format!("{}: {file}", l.name),
            };
            LayerRow {
                icon: icon.to_string().into(),
                name: name.into(),
                shown: l.values().get("visible") != Some(&json!(false)),
            }
        };
        follow_list(&w.layers, design.layers.iter().rev().map(row).collect());
        state.set_layers(ModelRc::from(w.layers.clone()));
        state.set_at(design.layers.len() as i32 - 1 - w.editor.at as i32);
        state.set_name(w.editor.chosen().map_or("", |l| &l.name).into());
        state.set_title(design.title.as_str().into());
        state.set_on_top(w.below.is_some());
        state.set_full(w.editor.is_full());
        state.set_can_undo(w.editor.can_undo());

        w.show_options(lang);
        w.show_reactions();
        state.set_rows(ModelRc::from(w.rows.model.clone()));
        state.set_reactions(ModelRc::from(w.reactions.clone()));
        state.set_pretend(w.pretend);
        state.set_aspect(width as f32 / height as f32);
        let path = w.path();
        let all = used.len() == screens && used.iter().all(|u| same_path(u, &path));
        state.set_in_use(!used.is_empty() && all);
        state.set_status(w.status.as_str().into());
        let all = [&w.message, &w.wrong, &w.trouble];
        let first = all.into_iter().find(|m| !m.is_empty());
        state.set_message(first.map_or("", |m| m).into());
        w.view.again = true;
    }

    /// Stores what the file does not have yet. The first time, the wallpaper goes into the library, or
    /// the layers go on top of theirs.
    fn keep_work(&mut self) -> io::Result<()> {
        let Some(w) = &mut self.create else {
            return Ok(());
        };
        if w.fresh || w.changed.is_none() {
            return Ok(());
        }
        let text = w.editor.design.text();
        store(&w.folder, &text)?;
        (w.stored, w.changed) = (text, None);
        let path = w.path();
        if let Some(below) = &w.below {
            let mut adjust = self.settings.adjust(&below.path);
            let top = (!w.editor.design.layers.is_empty()).then_some(path);
            if adjust.top != top {
                adjust.top = top;
                self.settings.set_adjust(&below.path, &adjust)?;
                (self.services.notify_reload)();
            }
        } else if self.tile_of(&path).is_none() {
            self.settings.add(&path)?;
            self.lib.items = self.settings.library();
        }
        Ok(())
    }

    /// Like `keep_work`, and tells the person about it.
    fn keep_and_tell(&mut self) -> bool {
        let done = self.keep_work();
        let lang = self.lang;
        let Some(w) = &mut self.create else {
            return false;
        };
        let words = text::strings(lang);
        let ok = done.is_ok();
        match done {
            Ok(()) => w.status = words.saved.into(),
            Err(err) => {
                w.message = not_saved(err, lang);
                w.status = String::new();
                // Tries again after a while, with the next change, and when the page closes.
                w.changed = Some(Instant::now() + Duration::from_secs(5));
            }
        }
        self.show_work();
        ok
    }
}

/// What the page does thirty times a second.
fn tick(ctrl: &Rc<RefCell<Controller>>) {
    let mut c = ctrl.borrow_mut();
    let Some(win) = c.weak.upgrade() else { return };
    let (lang, (_, card)) = (c.lang, c.display());
    let Some(w) = &mut c.create else { return };
    let now = Instant::now();
    if !w.fresh && w.changed.is_some_and(|t| now >= t + SAVE_AFTER) {
        c.keep_and_tell();
    }
    let Some(w) = &mut c.create else { return };
    let view = &w.view;
    let settled = view.size == (0, 0) || now >= view.since + SIZE_AFTER;
    let new_room = view.size != view.room && settled;
    if view.room.0 > 0 && (view.cage.is_none() || new_room) && !view.failed {
        w.draw(card, lang);
        c.show_work();
    }
    let Some(w) = &mut c.create else { return };
    let state = win.global::<CreateState>();
    if w.go_on(!win.window().is_minimized(), lang) {
        let accent = win.global::<Palette>().get_accent_background().color();
        let image = w.image([accent.red(), accent.green(), accent.blue()]);
        state.set_picture(image);
    }
    // An option or a layer can go away together with the keyboard, and Ctrl+Z with it.
    let focus = &WindowInner::from_pub(win.window()).focus_item;
    if focus.borrow().upgrade().is_none() {
        state.set_lost(state.get_lost() + 1);
    }
}

/// The preview says something.
fn hear(ctrl: &Rc<RefCell<Controller>>, number: u64, news: News) {
    let mut c = ctrl.borrow_mut();
    let lang = c.lang;
    let general = &c.page_settings.general;
    let (sound, sensitivity) = (general.sound, general.sensitivity);
    let Some(w) = c.create.as_mut().filter(|w| w.view.number == number) else {
        return;
    };
    match news {
        News::Shown | News::Size(_) => return,
        News::Boxes(places) => {
            w.view.places = places;
            w.view.again = true;
            return;
        }
        News::Wants(wants) => {
            w.view.wants = wants;
            return w.listen(sound, sensitivity);
        }
        News::Trouble(t) => w.trouble = text::in_code(&t.to_string(), lang),
        News::Fixed => w.trouble.clear(),
        News::Failed(code) => w.fail(code, lang),
        News::Gone => {
            w.view.end();
            w.view.failed = true;
            w.message = text::strings(lang).preview_ended.into();
        }
    }
    c.show_work();
}

/// Somebody changed the files of the wallpaper: this window a moment ago, or an editor.
fn look_again(ctrl: &Rc<RefCell<Controller>>) {
    let mut c = ctrl.borrow_mut();
    let lang = c.lang;
    let Some(w) = &mut c.create else { return };
    let Ok(text) = fs::read_to_string(w.folder.join(native::FILE)) else {
        return; // It is being written, or was deleted. The next change makes it again.
    };
    // Most of the time it was this window.
    if text != w.stored || !w.wrong.is_empty() {
        w.wrong.clear();
        match Design::read(&text) {
            Ok(design) => {
                (w.stored, w.changed) = (text, None);
                if design != w.editor.design {
                    w.editor.replace(design);
                    w.fresh = false;
                }
            }
            Err(t) => w.wrong = text::in_code(&t.to_string(), lang),
        }
        c.show_work();
    }
    if let Some(w) = &mut c.create {
        // The script or a shader may be new.
        (w.view.behind, w.view.failed) = (true, false);
    }
}

/// Changes the wallpaper and shows what follows from that. It is stored a moment later.
fn change(ctrl: &Rc<RefCell<Controller>>, f: impl FnOnce(&mut Editor)) {
    let mut c = ctrl.borrow_mut();
    let Some(w) = &mut c.create else { return };
    let before = w.editor.design.clone();
    f(&mut w.editor);
    if w.editor.design != before {
        w.changed = Some(Instant::now());
        w.fresh = false;
        (w.view.behind, w.view.failed) = (true, false);
        w.message.clear();
    }
    c.show_work();
}

fn say(ctrl: &Rc<RefCell<Controller>>, message: String) {
    let mut c = ctrl.borrow_mut();
    if let Some(w) = &mut c.create {
        w.message = message;
        c.show_work();
    }
}

/// Which kind of layer a file is for.
fn kind_of(path: &str) -> Option<&'static str> {
    let kinds = [
        ("video", dialogs::VIDEOS),
        ("picture", dialogs::PICTURES),
        ("shader", SHADERS),
    ];
    let of = |endings| dialogs::is_one_of(Path::new(path), endings);
    kinds.iter().find(|(_, e)| of(e)).map(|(kind, _)| *kind)
}

/// Whether a file can be used for a layer of this kind, or why not. Takes a moment for a video.
fn check(path: &str, kind: &str, lang: Lang) -> Result<(), String> {
    let problem = match kind {
        _ if kind_of(path) != Some(kind) => Problem::Unsupported,
        "video" => match probe::check(path) {
            Verdict::Playable => return Ok(()),
            Verdict::NeedsCodec(codec) => Problem::NeedsCodec(codec),
            Verdict::Unreadable => Problem::Unreadable,
        },
        _ => return Ok(()),
    };
    let title = text::strings(lang).not_added;
    let title = title.replace("{file}", &file_name(path));
    Err(format!("{title}\n{}", text::reason(&problem, lang).long))
}

/// Lets the person choose a file for a layer. None when they cancel.
fn pick(owner: dialogs::Owner, kind: &str, lang: Lang) -> Option<Result<String, String>> {
    let t = text::strings(lang);
    let filter = match kind {
        "video" => (t.videos, dialogs::VIDEOS),
        "picture" => (t.pictures, dialogs::PICTURES),
        _ => ("HLSL", SHADERS),
    };
    let path = dialogs::open(owner, &[filter], false).pop()?;
    Some(check(&path, kind, lang).map(|()| path))
}

/// A layer as it starts. On top of another wallpaper it must not hide all of that.
fn new_layer(kind: &str, over: bool) -> Value {
    match kind {
        "video" | "picture" if over => json!({ "type": kind, "width": 40, "size": 40 }),
        "color" if over => json!({ "type": kind, "width": 40, "size": 40, "opacity": 60 }),
        _ => json!({ "type": kind }),
    }
}

/// Puts a file into the layer that still waits for one of its kind, or into a new one.
fn add_file(editor: &mut Editor, kind: &str, name: &str, path: &str, over: bool) {
    let mut all = editor.design.layers.iter();
    match all.position(|l| l.kind() == kind && l.text("file").is_empty()) {
        Some(at) => {
            editor.at = at;
            editor.set("file", json!(path), Instant::now());
        }
        None => {
            let mut layer = new_layer(kind, over);
            layer["file"] = json!(path);
            editor.add(name, layer);
        }
    }
}

fn kind_name(kind: &str, lang: Lang) -> &'static str {
    let at = KINDS.iter().position(|k| *k == kind).unwrap_or(0);
    layers::kinds(lang)[at].1
}

/// The person dropped files on the window. False when this page has nothing to put them into.
pub(super) fn take_files(ctrl: &Rc<RefCell<Controller>>, paths: &[String]) -> bool {
    let c = ctrl.borrow();
    let Some(w) = &c.create else { return false };
    let (folder, lang, paths) = (w.folder.clone(), c.lang, paths.to_vec());
    let over = w.below.is_some();
    std::thread::spawn(move || {
        for path in paths {
            let kind = kind_of(&path).unwrap_or("");
            let usable = check(&path, kind, lang);
            let folder = folder.clone();
            on_ui(move |ctrl| {
                let same = |w: &Work| w.folder == folder;
                if !ctrl.borrow().create.as_ref().is_some_and(same) {
                    return;
                }
                match usable {
                    Ok(()) => change(&ctrl, |e| {
                        add_file(e, kind, kind_name(kind, lang), &path, over);
                    }),
                    Err(why) => say(&ctrl, why),
                }
            });
        }
    });
    true
}

/// Adds a layer. Those that show a file ask for it first.
fn add(ctrl: &Rc<RefCell<Controller>>, kind: &'static str) {
    let (lang, owner, folder, over) = {
        let c = ctrl.borrow();
        let Some(w) = &c.create else { return };
        (c.lang, c.owner(), w.folder.clone(), w.below.is_some())
    };
    let name = match (kind, lang) {
        // What it starts with.
        ("particles", Lang::Vi) => "Tuyết",
        ("particles", Lang::En) => "Snow",
        _ => kind_name(kind, lang),
    };
    match kind {
        "video" | "picture" => ask(
            owner,
            move |owner| pick(owner, kind, lang),
            move |ctrl, picked| match picked {
                Ok(path) => change(&ctrl, |e| add_file(e, kind, name, &path, over)),
                Err(why) => say(&ctrl, why),
            },
        ),
        "shader" => match new_file(&folder, "shader", "hlsl", native::sample_shader(lang, over)) {
            Ok(file) => change(ctrl, |e| {
                e.add(name, json!({ "type": kind, "file": file }));
            }),
            Err(err) => say(ctrl, not_saved(err, lang)),
        },
        "text" => change(ctrl, |e| {
            e.add(
                name,
                json!({ "type": kind, "text": text::strings(lang).words }),
            );
        }),
        _ => change(ctrl, |e| {
            e.add(name, new_layer(kind, over));
        }),
    }
}

/// What the person did with a dialog for option `row` of the chosen layer.
fn ask_for(
    ctrl: &Rc<RefCell<Controller>>,
    row: usize,
    dialog: impl FnOnce(dialogs::Owner, &str, &Value) -> Option<Result<Value, String>> + Send + 'static,
) {
    let (owner, key, name, kind, now) = {
        let c = ctrl.borrow();
        let Some(w) = &c.create else { return };
        let (Some(item), Some(l)) = (w.rows.item(row), w.editor.chosen()) else {
            return;
        };
        let now = w.editor.value(&item.key);
        let (name, kind) = (l.name.clone(), l.kind().to_string());
        (c.owner(), item.key.clone(), name, kind, now)
    };
    ask(
        owner,
        move |owner| dialog(owner, &kind, &now),
        move |ctrl, answer| match answer {
            Ok(value) => change(&ctrl, |e| {
                if e.chosen().is_some_and(|l| l.name == name) {
                    e.set(&key, value, Instant::now());
                }
            }),
            Err(why) => say(&ctrl, why),
        },
    );
}

/// Opens the shader that is chosen, or the script.
fn edit_code(ctrl: &Rc<RefCell<Controller>>) {
    let (lang, folder, design, shader) = {
        let c = ctrl.borrow();
        let Some(w) = &c.create else { return };
        let shader = w.editor.chosen().filter(|l| l.kind() == "shader");
        // A stranger's wallpaper can name any file.
        let fine = |f: &&str| files::is_own(&w.folder) || !files::is_remote(f);
        let shader = shader.map(|l| l.text("file")).filter(fine);
        let shader = shader.map(|f| w.folder.join(f));
        let design = w.editor.design.clone();
        (c.lang, w.folder.clone(), design, shader)
    };
    let file = match shader.filter(|f| f.is_file()) {
        Some(file) => file,
        None => {
            let mut new = design;
            match script(&folder, &mut new, lang) {
                Ok(file) => {
                    change(ctrl, |e| {
                        if e.design != new {
                            e.replace(new);
                        }
                    });
                    file
                }
                Err(err) => return say(ctrl, not_saved(err, lang)),
            }
        }
    };
    ctrl.borrow_mut().keep_and_tell();
    open_external(&folder.to_string_lossy());
    edit_file(&file);
}

/// Shows the wallpaper behind the icons, on the display that is chosen in the library.
fn use_it(ctrl: &Rc<RefCell<Controller>>) {
    {
        let mut c = ctrl.borrow_mut();
        let Some(w) = &mut c.create else { return };
        // Also one that is still as the template was.
        w.fresh = false;
        w.changed.get_or_insert_with(Instant::now);
        let path = w.path();
        if c.keep_and_tell() {
            c.apply_to_target(Some(&path));
            c.show_work();
        }
    }
    library::schedule_quick_poll(ctrl);
}

/// Puts the wallpaper and everything it uses into one file.
fn export(ctrl: &Rc<RefCell<Controller>>) {
    let (owner, folder, name, lang) = {
        let mut c = ctrl.borrow_mut();
        if let Some(w) = &mut c.create {
            w.fresh = false;
            w.changed.get_or_insert_with(Instant::now);
        }
        if !c.keep_and_tell() {
            return;
        }
        let Some(w) = &c.create else { return };
        w.save_picture();
        let name = files::file_title(&w.editor.design.title);
        (c.owner(), w.folder.clone(), name, c.lang)
    };
    let status = |ctrl: &Rc<RefCell<Controller>>, folder: &Path, status: &str, message: &str| {
        let mut c = ctrl.borrow_mut();
        if let Some(w) = c.create.as_mut().filter(|w| w.folder == folder) {
            (w.status, w.message) = (status.into(), message.into());
            c.show_work();
        }
    };
    let t = text::strings(lang);
    let (from, about) = (folder.clone(), folder.clone());
    ask(
        owner,
        move |owner| {
            let target = dialogs::save(owner, &name, "Naptop", "naptop")?;
            on_ui(move |ctrl| status(&ctrl, &about, t.packing, ""));
            Some(files::pack(&from, Path::new(&target)))
        },
        move |ctrl, done| match done {
            Ok(()) => status(&ctrl, &folder, t.packed, ""),
            Err(_) => status(&ctrl, &folder, "", t.not_packed),
        },
    );
}

/// The mouse on the preview, 0 to 1 from the top left corner. `what`: 0 down, 1 moved, 2 up.
fn point(ctrl: &Rc<RefCell<Controller>>, what: i32, at: [f32; 2]) {
    let pulls = {
        let mut c = ctrl.borrow_mut();
        let Some(win) = c.weak.upgrade() else { return };
        let Some(w) = &mut c.create else { return };
        let view = &w.view;
        let size = [view.room.0.max(1) as f32, view.room.1.max(1) as f32];
        let p = [at[0] * size[0], at[1] * size[1]];
        if let Some(cage) = &view.cage {
            let at = at.map(|x| x.clamp(0., 1.));
            cage.live()
                .write(None, Some((at, what == 0 || w.editor.is_held())));
        }
        let reach = layers::REACH * view.scale;
        match what {
            0 => w.editor.press(&view.places, size, p, reach),
            1 => {}
            _ => w.editor.release(),
        }
        if !w.editor.is_held() {
            let cursor = match w.editor.pointer(&view.places, size, p, reach) {
                Pointer::Nothing => 0,
                Pointer::Move => 1,
                Pointer::Falling => 2,
                Pointer::Rising => 3,
            };
            win.global::<CreateState>().set_cursor(cursor);
        }
        (what == 1 && w.editor.is_held()).then_some((size, p, view.scale))
    };
    match pulls {
        Some((size, p, scale)) => change(ctrl, |e| e.pull(size, p, scale, Instant::now())),
        None if what == 0 => change(ctrl, |_| {}), // Another layer may be chosen.
        None => {}
    }
}

pub(super) fn wire(window: &SettingsWindow, ctrl: &Rc<RefCell<Controller>>) {
    let state = window.global::<CreateState>();
    let at = |row: i32| usize::try_from(row).unwrap_or(usize::MAX);
    // Rows count from the front, layers from the back.
    let from_front = move |e: &Editor, row: i32| {
        let from_back = e
            .design
            .layers
            .len()
            .checked_sub(1 + at(row).min(usize::MAX - 1));
        from_back.unwrap_or(usize::MAX)
    };
    let on_page = {
        let ctrl = ctrl.clone();
        move |f: &dyn Fn(&mut Editor)| change(&ctrl, f)
    };
    let set = {
        let ctrl = ctrl.clone();
        move |f: &dyn Fn(&Work) -> Option<(String, Value)>| {
            let new = ctrl.borrow().create.as_ref().and_then(f);
            if let Some((key, value)) = new {
                change(&ctrl, |e| e.set(&key, value, Instant::now()));
            }
        }
    };
    {
        let (weak, c) = (window.as_weak(), ctrl.clone());
        state.on_back(move || {
            let (fresh, below) = {
                let c = c.borrow();
                let w = c.create.as_ref();
                let below = w.and_then(|w| Some(w.below.as_ref()?.path.clone()));
                (w.is_some_and(|w| w.fresh), below)
            };
            if fresh && below.is_none() {
                close(&c);
                show_templates(&c, "");
            } else if let Some(w) = weak.upgrade() {
                w.set_page(Page::Library);
            }
            // Back to the panel that it was opened from. That reads what is stored here.
            if let Some(path) = below {
                close(&c);
                let tile = c.borrow().tile_of(&path);
                adjust::open(&c, tile.unwrap_or(0));
            }
        });
    }
    {
        let c = ctrl.clone();
        state.on_start(move |which| start(&c, which));
    }
    {
        let c = ctrl.clone();
        state.on_add(move |kind| {
            if let Some(kind) = KINDS.get(at(kind)) {
                add(&c, kind);
            }
        });
    }
    {
        let (weak, c) = (window.as_weak(), ctrl.clone());
        state.on_room(move |width, height| {
            let mut c = c.borrow_mut();
            let (Some(win), Some(w)) = (weak.upgrade(), &mut c.create) else {
                return;
            };
            let scale = win.window().scale_factor().min(WIDEST / width.max(1.));
            let pixels = |x: f32| (x * scale).round().max(16.) as u32;
            w.view.scale = scale;
            w.view.room = (pixels(width), pixels(height));
            w.view.since = Instant::now();
        });
    }
    {
        let c = ctrl.clone();
        state.on_point(move |what, x, y| point(&c, what, [x, y]));
    }
    {
        let change = on_page.clone();
        state.on_nudge(move |x, y| change(&|e| e.nudge([x, y], Instant::now())));
    }
    {
        let change = on_page.clone();
        state.on_choose(move |row| {
            change(&|e| {
                let to = from_front(e, row);
                if to < e.design.layers.len() {
                    e.at = to;
                }
            });
        });
    }
    {
        let change = on_page.clone();
        state.on_show(move |row, on| change(&|e| e.show(from_front(e, row), on)));
    }
    {
        let change = on_page.clone();
        state.on_shift(move |to_front| change(&|e| e.shift(to_front)));
    }
    {
        let change = on_page.clone();
        state.on_remove(move || change(&Editor::remove));
    }
    {
        let change = on_page.clone();
        state.on_undo(move || change(&Editor::undo));
    }
    {
        let change = on_page.clone();
        state.on_redo(move || change(&Editor::redo));
    }
    {
        let change = on_page.clone();
        state.on_rename(move |title| change(&|e| e.rename(&title, Instant::now())));
    }
    {
        let set = set.clone();
        state.on_set_on(move |row, on| {
            set(&|w| Some((w.rows.item(at(row))?.key.clone(), json!(on))));
        });
    }
    {
        let set = set.clone();
        state.on_set_number(move |row, n| set(&|w| w.rows.number(at(row), n.into())));
    }
    {
        let set = set.clone();
        state.on_set_choice(move |row, choice| set(&|w| w.rows.choice(at(row), at(choice))));
    }
    {
        state.on_set_text(move |row, text| {
            set(&|w| Some((w.rows.item(at(row))?.key.clone(), json!(text.as_str()))));
        });
    }
    {
        let c = ctrl.clone();
        state.on_pick_color(move |row| {
            ask_for(&c, at(row), |owner, _, now| {
                let rgb = dialogs::color(owner, source::color(now))?;
                Some(Ok(source::color_value(Maker::Naptop, rgb)))
            });
        });
    }
    {
        let c = ctrl.clone();
        state.on_pick_file(move |row| {
            let lang = c.borrow().lang;
            ask_for(&c, at(row), move |owner, kind, _| {
                Some(pick(owner, kind, lang)?.map(|path| json!(path)))
            });
        });
    }
    {
        let change = on_page.clone();
        state.on_add_reaction(move || change(&Editor::add_reaction));
    }
    {
        let change = on_page.clone();
        state.on_remove_reaction(move |i| change(&|e| e.remove_reaction(at(i))));
    }
    {
        let change = on_page.clone();
        state.on_set_cause(move |i, cause| {
            if let Some(cause) = CAUSES.get(at(cause)) {
                change(&|e| e.set_reaction(at(i), "to", json!(cause), Instant::now()));
            }
        });
    }
    {
        let change = on_page.clone();
        state.on_set_change(move |i, what| {
            if let Some(what) = CHANGES.get(at(what)) {
                change(&|e| e.set_reaction(at(i), "change", json!(what), Instant::now()));
            }
        });
    }
    state.on_set_amount(move |i, choice| {
        on_page(&|e| {
            let old = e.chosen().and_then(|l| l.reactions().get(at(i)).copied());
            let by =
                old.and_then(|(_, _, by)| layers::amounts(by.into()).0.get(at(choice)).copied());
            if let Some(by) = by {
                e.set_reaction(at(i), "by", number_value(by), Instant::now());
            }
        });
    });
    {
        let c = ctrl.clone();
        state.on_set_pretend(move |on| {
            let mut c = c.borrow_mut();
            let general = &c.page_settings.general;
            let (sound, sensitivity) = (general.sound, general.sensitivity);
            let Some(w) = &mut c.create else { return };
            w.pretend = on;
            if let (false, Some(cage)) = (on, &w.view.cage) {
                // Until something plays, there is silence and no song.
                cage.live().write(Some(&[0.; 128]), None);
                cage.song(&Song {
                    title: String::new(),
                    artist: String::new(),
                    album: String::new(),
                    state: Playback::Stopped,
                    cover: Vec::new(),
                });
                w.view.song = None;
            }
            w.listen(sound, sensitivity);
        });
    }
    {
        let c = ctrl.clone();
        state.on_use_it(move || use_it(&c));
    }
    {
        let c = ctrl.clone();
        state.on_export(move || export(&c));
    }
    {
        let c = ctrl.clone();
        state.on_edit_code(move || edit_code(&c));
    }
}

impl Controller {
    /// The words of the page that Rust knows.
    pub(super) fn name_kinds(&self) {
        if let Some(win) = self.weak.upgrade() {
            let row = |(icon, name): (char, &str)| KindRow {
                icon: icon.to_string().into(),
                name: name.into(),
            };
            let all: VecModel<KindRow> = layers::kinds(self.lang).into_iter().map(row).collect();
            win.global::<CreateState>().set_kinds(ModelRc::new(all));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{
        Call, HeadlessPlatform, SUNSET, Scratch, landscape, test_services, write_bmp_rgb,
    };
    use super::super::{ACTIVE_CTRL, AdjustState, Services, Status, select_bundled_lang, wire};
    use super::*;
    use crate::desktop::Monitor;
    use crate::settings::Settings;
    use slint::language::ColorScheme;
    use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
    use slint::platform::{Key, PointerEventButton, WindowAdapter, WindowEvent};
    use slint::{LogicalPosition, PhysicalSize};
    use std::os::windows::fs::OpenOptionsExt;
    use std::sync::mpsc::{self, Receiver};

    /// The window without a screen. Everything else is real: the page, the files, the preview.
    struct Stage {
        win: SettingsWindow,
        ctrl: Rc<RefCell<Controller>>,
        inner: Rc<MinimalSoftwareWindow>,
        clock: Arc<AtomicU64>,
        begun: Instant,
        calls: Receiver<Call>,
        data: PathBuf,
        _scratch: Scratch,
    }

    impl Stage {
        fn new(name: &str) -> Stage {
            let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-ui");
            let data = data.join(name);
            let _ = fs::remove_dir_all(&data);
            fs::create_dir_all(&data).unwrap();
            let inner = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
            let clock = Arc::new(AtomicU64::new(0));
            let (to, calls) = mpsc::channel();
            slint::platform::set_platform(Box::new(HeadlessPlatform {
                window: inner.clone(),
                clock_ms: clock.clone(),
                calls: Some(to),
            }))
            .unwrap();
            let win = SettingsWindow::new().unwrap();
            let scratch = Scratch::new(name);
            let settings = Settings::open(scratch.key()).unwrap();
            let folder = data.clone();
            let services = Services {
                data_dir: Arc::new(move || Some(folder.clone())),
                ..test_services()
            };
            let mut ctrl = Controller::for_test(settings, services);
            ctrl.weak = win.as_weak();
            let ctrl = Rc::new(RefCell::new(ctrl));
            ACTIVE_CTRL.with(|slot| *slot.borrow_mut() = Some(Rc::downgrade(&ctrl)));
            wire(&win, &ctrl);
            select_bundled_lang(Lang::Vi);
            win.set_tiles(ModelRc::from(ctrl.borrow().lib.tiles_model.clone()));
            win.set_can_create(true);
            ctrl.borrow().name_kinds();
            win.global::<Palette>().set_color_scheme(ColorScheme::Dark);
            inner.set_size(PhysicalSize::new(900, 600));
            Stage {
                win,
                ctrl,
                inner,
                clock,
                begun: Instant::now(),
                calls,
                data,
                _scratch: scratch,
            }
        }

        fn state(&self) -> CreateState<'_> {
            self.win.global::<CreateState>()
        }

        /// Lets everything go on for a moment.
        fn step(&self) {
            while let Ok(call) = self.calls.try_recv() {
                call();
            }
            let now = self.begun.elapsed().as_millis() as u64;
            self.clock.store(now, Relaxed);
            slint::platform::update_timers_and_animations();
            self.draw();
            std::thread::sleep(Duration::from_millis(2));
        }

        fn draw(&self) -> Option<SharedPixelBuffer<Rgb8Pixel>> {
            let size = self.inner.size();
            let mut all = SharedPixelBuffer::<Rgb8Pixel>::new(size.width, size.height);
            let drawn = self.inner.draw_if_needed(|r| {
                r.render(all.make_mut_slice(), size.width as usize);
            });
            drawn.then_some(all)
        }

        #[track_caller]
        fn until(&self, what: &str, is_there: impl Fn() -> bool) {
            let end = Instant::now() + Duration::from_secs(20);
            loop {
                self.step();
                if is_there() {
                    return;
                }
                assert!(Instant::now() < end, "{what} did not come");
            }
        }

        #[track_caller]
        fn wait(&self, what: &str, until: impl Fn(&Work) -> bool) {
            self.until(what, || {
                self.ctrl.borrow().create.as_ref().is_some_and(&until)
            });
        }

        fn rest(&self, ms: u64) {
            let end = Instant::now() + Duration::from_millis(ms);
            while Instant::now() < end {
                self.step();
            }
        }

        fn picture(&self, name: &str, width: u32, height: u32) {
            self.inner.set_size(PhysicalSize::new(width, height));
            // The preview is made again for another size, and things fade in.
            self.rest(700);
            if self.ctrl.borrow().create.is_some() {
                self.wait("the preview", |w| {
                    w.view.size == w.view.room
                        && w.view
                            .picture
                            .as_ref()
                            .is_some_and(|p| p.size == w.view.size)
                });
                self.rest(400);
            }
            self.inner.request_redraw();
            let all = self.draw().unwrap();
            let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/ui");
            fs::create_dir_all(&folder).unwrap();
            let file = folder.join(format!("{name}.bmp"));
            write_bmp_rgb(&file, width, height, all.as_slice());
        }

        fn key(&self, text: impl Into<SharedString>) {
            let text = text.into();
            let window = self.inner.window();
            window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
            window.dispatch_event(WindowEvent::KeyReleased { text });
            self.step();
        }

        fn keys(&self, keys: &[Key]) {
            keys.iter().for_each(|k| self.key(*k));
        }

        fn with_control(&self, key: &str) {
            let control: SharedString = Key::Control.into();
            let text = control.clone();
            let window = self.inner.window();
            window.dispatch_event(WindowEvent::KeyPressed { text });
            self.key(key);
            window.dispatch_event(WindowEvent::KeyReleased { text: control });
        }

        /// Pulls from one place of the preview to another, both 0 to 1.
        fn drag(&self, from: [f32; 2], to: [f32; 2]) {
            let [left, top, width, height] = self.preview();
            let at = |p: [f32; 2]| LogicalPosition::new(left + p[0] * width, top + p[1] * height);
            let window = self.inner.window();
            let button = PointerEventButton::Left;
            window.dispatch_event(WindowEvent::PointerMoved { position: at(from) });
            window.dispatch_event(WindowEvent::PointerPressed {
                position: at(from),
                button,
            });
            for i in 1..=5 {
                let part = i as f32 / 5.;
                let p = [0, 1].map(|k| from[k] + (to[k] - from[k]) * part);
                window.dispatch_event(WindowEvent::PointerMoved { position: at(p) });
                self.step();
            }
            window.dispatch_event(WindowEvent::PointerReleased {
                position: at(to),
                button,
            });
            self.step();
        }

        /// Where the preview is on the page.
        fn preview(&self) -> [f32; 4] {
            let c = self.ctrl.borrow();
            let view = &c.create.as_ref().unwrap().view;
            let (width, height) = (view.room.0 as f32, view.room.1 as f32);
            [24., 68., width, height]
        }

        fn file(&self) -> Design {
            let c = self.ctrl.borrow();
            let folder = &c.create.as_ref().unwrap().folder;
            Design::read(&fs::read_to_string(folder.join(native::FILE)).unwrap()).unwrap()
        }

        fn wallpapers(&self) -> Vec<String> {
            let all = fs::read_dir(self.data.join("Wallpapers"));
            let name = |e: io::Result<fs::DirEntry>| e.unwrap().file_name().into_string().unwrap();
            all.map_or(Vec::new(), |all| all.map(name).collect())
        }
    }

    impl Drop for Stage {
        fn drop(&mut self) {
            self.ctrl.borrow_mut().create = None;
            ACTIVE_CTRL.with(|slot| *slot.borrow_mut() = None);
        }
    }

    fn folder(name: &str) -> PathBuf {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-files/create");
        let folder = folder.join(name);
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn a_file_is_written_whole_or_not_at_all() {
        let folder = folder("Nền #1 100% đẹp");
        let file = folder.join(native::FILE);
        store(&folder, "one").unwrap();
        store(&folder, "two").unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "two");
        // While another program holds on to it, the old one stays and nothing is left over.
        let mut other = fs::OpenOptions::new();
        let held = other.read(true).share_mode(1).open(&file).unwrap();
        assert!(store(&folder, "three").is_err());
        drop(held);
        assert_eq!(fs::read_to_string(&file).unwrap(), "two");
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        assert!(store(&folder.join("gone"), "x").is_err());
    }

    #[test]
    fn a_script_is_made_once_and_never_written_over() {
        let folder = folder("script");
        fs::write(folder.join("script.js"), "mine").unwrap();
        let mut design = native::template(Template::Snow, Lang::Vi);
        let file = script(&folder, &mut design, Lang::Vi).unwrap();
        assert_eq!(design.script.as_deref(), Some("script 2.js"));
        assert_eq!(file, folder.join("script 2.js"));
        assert_eq!(
            fs::read_to_string(folder.join("script.js")).unwrap(),
            "mine"
        );
        fs::write(&file, "also mine").unwrap();
        assert_eq!(script(&folder, &mut design, Lang::En).unwrap(), file);
        assert_eq!(fs::read_to_string(&file).unwrap(), "also mine");
        // One that went missing starts from the sample again.
        fs::remove_file(&file).unwrap();
        script(&folder, &mut design, Lang::Vi).unwrap();
        let sample = native::sample_script(Lang::Vi);
        assert_eq!(fs::read_to_string(&file).unwrap(), sample);
    }

    #[test]
    fn files_go_to_the_layer_that_waits_for_them() {
        assert_eq!(kind_of(r"D:\Phim\biển.MP4"), Some("video"));
        assert_eq!(kind_of("a.png"), Some("picture"));
        assert_eq!(kind_of("a.hlsl"), Some("shader"));
        assert_eq!((kind_of("a.exe"), kind_of("mp4")), (None, None));
        let mut e = Editor::new(native::template(Template::ClockOnVideo, Lang::Vi));
        add_file(&mut e, "video", "Video", "a.mp4", false);
        assert_eq!((e.design.layers.len(), e.at), (3, 0));
        assert_eq!(e.design.layers[0].text("file"), "a.mp4");
        add_file(&mut e, "video", "Video", "b.mp4", false);
        assert_eq!((e.design.layers.len(), e.at), (4, 1));
        assert_eq!(e.design.layers[1].text("file"), "b.mp4");
        assert_eq!(number(&e.design, 1, "width"), 100.);
        // It must not hide the wallpaper that it lies on.
        add_file(&mut e, "video", "Video", "c.mp4", true);
        assert_eq!(e.design.layers[2].text("file"), "c.mp4");
        assert_eq!(number(&e.design, 2, "width"), 40.);
        let why = check("bài hát.mp3", "", Lang::Vi).unwrap_err();
        assert!(why.starts_with("Không dùng được bài hát.mp3"), "{why}");
    }

    #[test]
    fn made_up_music_moves_and_stays_in_its_range() {
        let all: Vec<Levels> = (0..300).map(|i| music(i as f32 / 30.)).collect();
        let every = all.iter().flatten();
        assert!(every.clone().all(|x| (0. ..=1.).contains(x)));
        for i in [0, 20, 63, 64, 127] {
            let one = all.iter().map(|l| l[i]);
            let (low, high) = one.fold((1f32, 0f32), |(a, b), x| (a.min(x), b.max(x)));
            assert!(high - low > 0.2, "{i}: {low} to {high}");
        }
    }

    fn number(design: &Design, layer: usize, key: &str) -> f64 {
        design.layers[layer].values()[key].as_f64().unwrap()
    }

    #[test]
    #[ignore = "needs a graphics card, run it alone"]
    fn a_wallpaper_is_made_from_a_template() {
        let s = Stage::new("create");
        s.win.set_page(Page::Library);
        open(&s.ctrl, None);
        s.picture("create-templates-dark-900x600-vi", 900, 600);
        // The arrow back, the clock on a video, the sound wave.
        s.keys(&[Key::Tab, Key::Tab, Key::Tab, Key::Return]);
        s.wait("the first picture", |w| w.view.picture.is_some());
        s.wait("the places of the layers", |w| w.view.places.len() == 3);
        assert_eq!(s.wallpapers(), ["Sóng nhạc"]);
        s.picture("create-wave-dark-900x600-vi", 900, 600);
        assert_eq!(s.state().get_message(), "");

        // Nothing was changed, so nothing stays.
        s.key(Key::Escape);
        assert!(s.state().get_choosing() && s.wallpapers().is_empty());
        assert!(s.ctrl.borrow().settings.library().is_empty());

        // Pulling the bars stores the wallpaper, and takes it into the library.
        s.keys(&[Key::Tab, Key::Tab, Key::Tab, Key::Return]);
        s.wait("the places of the layers", |w| w.view.places.len() == 3);
        let before = s.file();
        s.drag([0.5, 0.6], [0.4, 0.3]);
        s.wait("the file", |w| w.changed.is_none() && !w.fresh);
        let after = s.file();
        let moved = |key: &str| number(&after, 1, key) - number(&before, 1, key);
        assert!((moved("x") + 10.).abs() < 0.5, "{}", moved("x"));
        assert!((moved("y") + 30.).abs() < 0.5, "{}", moved("y"));
        assert_eq!(s.state().get_status(), "Đã lưu");
        assert_eq!(s.ctrl.borrow().settings.library().len(), 1);
        assert_eq!(s.state().get_name(), "Thanh nhạc");

        // The arrow keys go on from there, then everything is taken back.
        s.keys(&[Key::LeftArrow, Key::LeftArrow]);
        s.wait("the file", |w| w.changed.is_none());
        let less = number(&after, 1, "x") - number(&s.file(), 1, "x");
        assert!((less - 0.4).abs() < 0.01, "{less}");
        s.with_control("z");
        s.with_control("z");
        s.wait("the file", |w| w.changed.is_none());
        assert_eq!(s.file(), before);
        s.with_control("y");
        s.wait("the file", |w| w.changed.is_none());
        assert_eq!(s.file(), after);

        // An editor writes the file.
        let mut other = after.clone();
        other.title = "Tên khác".into();
        other.layers[0]
            .json
            .insert("color".into(), json!("#004020"));
        let folder = s.data.join("Wallpapers").join("Sóng nhạc");
        fs::write(folder.join(native::FILE), other.text()).unwrap();
        s.wait("the other title", |w| w.editor.design == other);
        assert_eq!(s.state().get_title(), "Tên khác");
        // One with a mistake does not take anything away.
        fs::write(folder.join(native::FILE), "{ \"naptop\": 1,\n nonsense").unwrap();
        s.wait("the mistake", |w| !w.wrong.is_empty());
        let message = s.state().get_message();
        assert!(message.contains("naptop.json:2"), "{message}");
        assert_eq!(
            s.ctrl.borrow().create.as_ref().unwrap().editor.design,
            other
        );
        fs::write(folder.join(native::FILE), other.text()).unwrap();
        s.wait("the end of the mistake", |w| w.wrong.is_empty());

        // Going back keeps it, with a picture for the library.
        s.key(Key::Escape);
        s.rest(50);
        assert_eq!(s.win.get_page(), Page::Library);
        assert!(s.ctrl.borrow().create.is_none());
        assert!(probe::thumbnail(&folder.join(watch::PREVIEW).to_string_lossy()).is_some());
        assert_eq!(
            s.ctrl.borrow().title(&s.ctrl.borrow().lib.items[0]),
            "Tên khác"
        );
    }

    #[test]
    #[ignore = "needs a graphics card, run it alone"]
    fn every_kind_of_layer_has_its_place_on_the_page() {
        let s = Stage::new("create-kinds");
        start(&s.ctrl, 3);
        s.wait("the first picture", |w| w.view.picture.is_some());
        s.keys(&[Key::Escape]);
        assert!(s.state().get_choosing(), "it was not changed");
        start(&s.ctrl, 3);
        s.wait("the first picture", |w| w.view.picture.is_some());
        change(&s.ctrl, |e| {
            e.set("color", json!("#2B2D63"), Instant::now());
            e.set("color2", json!("#B0506E"), Instant::now());
        });
        let samples = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/samples");
        let picture = s.data.join("ảnh nền.jpg");
        let sky = |i: u32| [90 + (i / 640 / 6) as u8, 60, (i % 640 / 8) as u8, 255];
        let pixels: Vec<u8> = (0..640 * 360).flat_map(sky).collect();
        {
            let _com = ComScope::init_sta().unwrap();
            still::save_jpeg(&picture, (640, 360), &pixels).unwrap();
        }
        for (i, kind) in KINDS.into_iter().enumerate() {
            let before = s.state().get_layers().row_count();
            match kind {
                // Their dialogs would wait for a person.
                "video" => take(&s, &samples.join("60.mp4")),
                "picture" => take(&s, &picture),
                _ => s.state().invoke_add(i as i32),
            }
            s.wait(kind, |w| {
                let count = w.editor.design.layers.len();
                count == before + 1 && w.view.places.len() == count
            });
            let c = s.ctrl.borrow();
            let w = c.create.as_ref().unwrap();
            assert_eq!(w.editor.chosen().unwrap().kind(), kind);
            assert!(w.rows.model.row_count() > 3, "{kind}");
            drop(c);
            s.picture(&format!("create-{kind}-dark-900x600-vi"), 900, 600);
            assert_eq!(s.state().get_message(), "", "{kind}");
            s.state().invoke_remove();
        }
    }

    #[test]
    #[ignore = "needs a graphics card, run it alone"]
    fn the_picture_of_the_guides() {
        let s = Stage::new("create-guide");
        for (lang, code) in [(Lang::Vi, "vi"), (Lang::En, "en")] {
            s.ctrl.borrow_mut().lang = lang;
            select_bundled_lang(lang);
            s.ctrl.borrow().name_kinds();
            let say = |vi: &'static str, en: &'static str| match lang {
                Lang::Vi => vi,
                Lang::En => en,
            };
            let folder = s.data.join("Wallpapers").join(code);
            fs::create_dir_all(&folder).unwrap();
            let sea = landscape((1280, 720), SUNSET.0, SUNSET.1, SUNSET.2, SUNSET.3);
            write_bmp_rgb(&folder.join("sea.bmp"), 1280, 720, sea.as_slice());
            let design = json!({
                "naptop": 1,
                "title": say("Hoàng hôn trên biển", "Sunset over the sea"),
                "layers": [
                    { "name": say("Biển", "Sea"), "type": "picture", "file": "sea.bmp" },
                    { "name": say("Thanh nhạc", "Bars"), "type": "bars", "y": 88, "width": 70,
                      "size": 16, "color": "#FFE3B8" },
                    { "name": say("Ngày", "Date"), "type": "date", "y": 49, "size": 5 },
                    { "name": say("Đồng hồ", "Clock"), "type": "clock", "y": 28, "size": 26,
                      "react": [{ "to": "bass", "change": "size", "by": 10 }] },
                ],
            });
            let design = Design::read(&design.to_string()).unwrap();
            store(&folder, &design.text()).unwrap();
            begin(&s.ctrl, &folder, design, false, None);
            s.wait("the places of the layers", |w| w.view.places.len() == 4);
            s.picture(&format!("readme-create-{code}"), 960, 700);
            assert_eq!(s.state().get_message(), "");
            s.key(Key::Escape);
            s.rest(50);
        }
    }

    #[test]
    #[ignore = "needs a graphics card, run it alone"]
    fn layers_go_on_top_of_a_wallpaper() {
        let s = Stage::new("create-on-top");
        let scene = r#"{"general":{"orthogonalprojection":{"width":160,"height":90}},"objects":[
            {"id":1,"image":"models/color.json","origin":"80 45 0","size":"160 90","color":"0.2 0.4 0.6"}]}"#;
        let folder = s.data.join("Biển đêm");
        for (name, text) in [
            (
                "project.json",
                r#"{"type":"scene","file":"scene.json","title":"Biển đêm"}"#,
            ),
            ("scene.json", scene),
            (
                "models/color.json",
                r#"{"material":"materials/color.json","solidlayer":true}"#,
            ),
            (
                "materials/color.json",
                r#"{"passes":[{"shader":"naptop_fill"}]}"#,
            ),
        ] {
            let file = folder.join(name);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }
        let path = folder.join("project.json").to_string_lossy().into_owned();
        let reloads = Arc::new(AtomicU64::new(0));
        {
            let (mut c, reloads) = (s.ctrl.borrow_mut(), reloads.clone());
            c.settings.add(&path).unwrap();
            c.lib.items = c.settings.library();
            let rect = Rect::new(0, 0, 1920, 1080);
            c.monitors = vec![Monitor {
                id: "one".into(),
                rect,
                work: rect,
                primary: true,
                handle: Default::default(),
                refresh: 60,
                card: None,
            }];
            c.lib.slots = vec![(Some(path.clone()), Status::Playing)];
            c.services.notify_reload = Arc::new(move || {
                reloads.fetch_add(1, Relaxed);
            });
            c.services.recycle = Arc::new(|folder| {
                fs::remove_dir_all(folder).unwrap();
                Ok(())
            });
        }
        let panel = s.win.global::<AdjustState>();
        let to_panel = || s.until("the panel", || s.win.get_page() == Page::Adjust);
        let top = || s.ctrl.borrow().settings.adjust(&path).top;
        adjust::open(&s.ctrl, 1);
        to_panel();
        assert!(!panel.get_has_layers() && !panel.get_on_top());
        s.picture("adjust-add-layer-dark-900x600-vi", 900, 600);

        // Nothing stays of a page that somebody only looked at.
        panel.invoke_edit_layers();
        assert_eq!(s.wallpapers(), ["Lớp trên Biển đêm"]);
        s.wait("the wallpaper below", |w| {
            let first = w.view.picture.as_ref().map(|p| &p.bgra[..3]);
            first.is_some_and(|p| p[0].abs_diff(153) < 6 && p[2].abs_diff(51) < 6)
        });
        s.picture("create-on-top-nothing-dark-900x600-vi", 900, 600);
        s.state().invoke_back();
        to_panel();
        assert_eq!((s.wallpapers(), top()), (vec![], None));

        // Video, picture, colour, clock. The menu is open already.
        panel.invoke_edit_layers();
        s.rest(30);
        s.keys(&[Key::Tab, Key::Tab, Key::Tab, Key::Return]);
        s.wait("the file", |w| !w.fresh && w.changed.is_none());
        let file = s.data.join(r"Wallpapers\Lớp trên Biển đêm\naptop.json");
        assert_eq!(s.file().layers[0].kind(), "clock");
        assert_eq!(top().as_deref(), file.to_str());
        assert_eq!(s.ctrl.borrow().settings.library(), [&*path]);
        assert_eq!(s.ctrl.borrow().lib.items.len(), 1);
        s.state().invoke_add(2);
        s.wait("the file", |w| w.changed.is_none());
        assert_eq!(s.file().layers.len(), 2);
        s.wait("the colour on the wallpaper", |w| {
            let all = w.view.picture.as_ref().unwrap();
            let (w, h) = (all.size.0 as usize, all.size.1 as usize);
            let blue = |x: usize, y: usize| all.bgra[(y * w + x) * 4];
            blue(2, 2) > 140 && blue(w / 3, h * 2 / 5) < 120
        });
        // The layers are followed by themselves once they are there.
        assert_eq!(reloads.load(Relaxed), 1);
        s.picture("create-on-top-dark-900x600-vi", 900, 600);
        s.picture("create-on-top-dark-640x480-vi", 640, 480);
        s.key(Key::Escape);
        to_panel();
        assert!(panel.get_on_top());
        s.picture("adjust-edit-layers-dark-900x600-vi", 900, 600);
        panel.invoke_reset();
        adjust::close(&s.ctrl);
        assert_eq!(top().as_deref(), file.to_str(), "they are no setting");

        // With the last one everything goes.
        adjust::open(&s.ctrl, 1);
        s.until("the panel", || s.ctrl.borrow().panel.is_some());
        panel.invoke_edit_layers();
        s.wait("the wallpaper below", |w| w.view.picture.is_some());
        assert_eq!(s.state().get_layers().row_count(), 2);
        s.state().invoke_remove();
        s.state().invoke_remove();
        s.state().invoke_back();
        to_panel();
        assert_eq!((s.wallpapers(), top()), (vec![], None));
        assert!(!panel.get_on_top());
        assert_eq!(s.ctrl.borrow().settings.library(), [&*path]);

        s.ctrl.borrow_mut().lang = Lang::En;
        select_bundled_lang(Lang::En);
        s.ctrl.borrow().name_kinds();
        let palette = s.win.global::<Palette>();
        palette.set_color_scheme(ColorScheme::Light);
        s.picture("adjust-add-layer-light-640x480-en", 640, 480);
        panel.invoke_edit_layers();
        s.wait("the wallpaper below", |w| w.view.picture.is_some());
        s.picture("create-on-top-nothing-light-640x480-en", 640, 480);
    }

    #[test]
    #[ignore = "needs a graphics card, run it alone"]
    fn the_page_can_be_used_without_a_mouse() {
        let s = Stage::new("create-keys");
        open(&s.ctrl, None);
        s.rest(30);
        use Key::*;
        let layers = |s: &Stage| -> Vec<String> {
            let all = s.state().get_layers();
            all.iter().map(|l| l.name.into()).collect()
        };
        // Past the arrow and three templates to the empty one.
        s.keys(&[Tab, Tab, Tab, Tab, Tab, Return]);
        s.wait("the first picture", |w| w.view.picture.is_some());
        assert_eq!(layers(&s), ["Màu"]);
        // The arrow, the title, the code, the button to use it, the preview, the music, the export,
        // the bin, and the button that adds a layer.
        s.keys(&[Tab; 9]);
        s.key(Return);
        s.rest(30);
        s.picture("create-add-dark-900x600-vi", 900, 600);
        s.key(Escape);
        assert!(!s.state().get_choosing(), "only the menu closes");
        s.rest(30);
        // Video, picture, colour, clock.
        s.key(Return);
        s.rest(30);
        s.keys(&[Tab, Tab, Tab, Return]);
        s.rest(30);
        assert_eq!(layers(&s), ["Đồng hồ", "Màu"]);
        // The keyboard is on the new layer.
        s.key(Space);
        assert!(!s.state().get_layers().row_data(0).unwrap().shown);
        s.key(Space);
        s.keys(&[DownArrow]);
        s.rest(30);
        assert_eq!(
            (s.state().get_at(), s.state().get_name()),
            (1, "Màu".into())
        );
        s.keys(&[DownArrow, UpArrow]);
        s.rest(30);
        assert_eq!(s.state().get_at(), 0);
        s.key(Delete);
        s.rest(30);
        s.key(Delete);
        s.rest(30);
        assert_eq!(layers(&s), [""; 0]);
        s.picture("create-nothing-dark-900x600-vi", 900, 600);
        // Nothing is left, so the keyboard is on the button that adds one.
        s.key(Return);
        s.rest(30);
        s.keys(&[Tab, Tab, Tab, Return]);
        s.rest(30);
        assert_eq!(layers(&s), ["Đồng hồ"]);
        let undo = |s: &Stage| {
            s.rest(60);
            s.with_control("z");
            layers(s)
        };
        assert_eq!(undo(&s), [""; 0]);
        assert_eq!(undo(&s), ["Màu"]);
        assert_eq!(undo(&s), ["Đồng hồ", "Màu"]);
    }

    #[test]
    #[ignore = "needs a graphics card, run it alone"]
    fn the_page_in_other_sizes_colours_and_words() {
        let s = Stage::new("create-looks");
        open(&s.ctrl, None);
        s.picture("create-templates-dark-640x480-vi", 640, 480);
        start(&s.ctrl, 1);
        s.wait("the places of the layers", |w| w.view.places.len() == 3);
        s.picture("create-dark-640x480-vi", 640, 480);
        // Two reactions, and a mistake in the script.
        s.state().invoke_choose(1);
        s.state().invoke_add_reaction();
        s.state().invoke_add_reaction();
        s.state().invoke_set_cause(1, 5);
        s.state().invoke_set_change(1, 4);
        s.state().invoke_set_amount(1, 3);
        let react = json!([{ "to": "bass", "change": "size", "by": 10 },
            { "to": "mouse y", "change": "rotation", "by": -10 }]);
        let design = s
            .ctrl
            .borrow()
            .create
            .as_ref()
            .unwrap()
            .editor
            .design
            .clone();
        assert_eq!(design.layers[1].json["react"], react);
        let folder = s.data.join("Wallpapers").join("Sóng nhạc");
        fs::write(folder.join("script.js"), "// one\nlet a = ;\n").unwrap();
        let mut broken = design;
        broken.script = Some("script.js".into());
        change(&s.ctrl, |e| e.replace(broken));
        s.wait("the mistake", |w| !w.trouble.is_empty());
        s.state().set_scroll_y(-400.);
        s.picture("create-mistake-dark-900x600-vi", 900, 600);
        let message = s.state().get_message();
        assert!(message.contains("script.js:2"), "{message}");
        // Somebody repairs it in an editor.
        fs::write(folder.join("script.js"), "// one\nlet a = 1;\n").unwrap();
        s.wait("the end of the mistake", |w| w.trouble.is_empty());

        s.ctrl.borrow_mut().lang = Lang::En;
        select_bundled_lang(Lang::En);
        s.ctrl.borrow().name_kinds();
        s.win
            .global::<Palette>()
            .set_color_scheme(ColorScheme::Light);
        change(&s.ctrl, |_| {});
        s.state().set_scroll_y(0.);
        s.picture("create-light-900x600-en", 900, 600);
        s.win.set_dragging(true);
        s.picture("create-dragging-light-900x600-en", 900, 600);
        s.win.set_dragging(false);
        s.picture("create-light-1500x900-en", 1500, 900);
        s.key(Key::Escape);
        s.rest(30);
        assert_eq!(s.win.get_page(), Page::Library);
        open(&s.ctrl, None);
        s.picture("create-templates-light-900x600-en", 900, 600);
    }

    /// As if this file had been dropped on the window.
    fn take(s: &Stage, file: &Path) {
        assert!(take_files(&s.ctrl, &[file.to_string_lossy().into_owned()]));
    }
}
