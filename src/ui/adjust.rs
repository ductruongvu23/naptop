//! The panel that changes the wallpaper that is playing.

use super::library::{Known, thumb_to_image};
use super::settings::{card_index, card_names, open_external};
use super::{
    AdjustState, Controller, OptionKind, OptionRow, Page, SettingsWindow, create, on_ui, same_path,
};
use crate::dialogs;
use crate::look::{Adjust, Fit, Level};
use crate::probe::{self, Verdict};
use crate::source::{self, Control, FileKind, Item, Kind, Maker, Problem, Source};
use crate::text;
use crate::{library as files, scene::native};
use serde_json::{Value, json};
use slint::{Color, ComponentHandle, Image, Model, ModelRc, SharedString, Timer, VecModel};
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// While the person moves a slider, the wallpaper follows this often.
const SAVE_EVERY: Duration = Duration::from_millis(100);

pub(super) struct Panel {
    /// As the library writes it.
    path: String,
    /// Without its items, which are in `rows`.
    source: Source,
    adjust: Adjust,
    rows: Rows,
    /// Why a video was not taken.
    message: String,
    unsaved: bool,
    saved: Option<Instant>,
    timer: Timer,
}

pub(super) fn file_name(path: &str) -> String {
    let name = Path::new(path).file_name();
    name.map_or_else(|| path.to_string(), |n| n.to_string_lossy().into_owned())
}

/// A number as people write it, without the digits that only computers make.
pub(super) fn number_text(n: f64) -> String {
    let text = format!("{n:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// The nearest value that the slider can have.
pub(super) fn snap(n: f64, min: f64, max: f64, step: f64) -> f64 {
    let n = if step > 0.0 {
        min + ((n - min) / step).round() * step
    } else {
        n
    };
    // 0.1 + 0.2 should be 0.3.
    ((n * 1e6).round() / 1e6).clamp(min, max.max(min))
}

pub(super) fn number_value(n: f64) -> Value {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        json!(n as i64)
    } else {
        json!(n)
    }
}

pub(super) fn slint_color([r, g, b]: [u8; 3]) -> Color {
    Color::from_rgb_u8(r, g, b)
}

pub(super) fn choices<'a>(labels: impl Iterator<Item = &'a str>) -> ModelRc<SharedString> {
    ModelRc::new(labels.map(SharedString::from).collect::<VecModel<_>>())
}

/// Two values of an option that mean the same, such as 1 and 1.0.
fn same(a: &Value, b: &Value) -> bool {
    match (a.as_f64(), b.as_f64()) {
        (Some(a), Some(b)) => a == b,
        _ => a == b,
    }
}

/// What can be changed about a wallpaper or a layer, and the rows of the page for it.
pub(super) struct Rows {
    pub items: Vec<Item>,
    /// For each row, its place in `items`.
    shown: Vec<usize>,
    pub model: Rc<VecModel<OptionRow>>,
}

fn row(item: &Item, value: &Value, own: bool) -> OptionRow {
    let text = || value.as_str().unwrap_or_default();
    let mut row = OptionRow {
        label: item.label.as_str().into(),
        ..OptionRow::default()
    };
    row.kind = match &item.control {
        Control::Heading => OptionKind::Heading,
        Control::Note => OptionKind::Note,
        Control::Switch => {
            row.on = value.as_bool().unwrap_or(false);
            OptionKind::Switch
        }
        &Control::Slider { min, max, step } => {
            let n = value.as_f64().unwrap_or(min);
            row.number = n as f32;
            row.text = number_text(n).into();
            (row.min, row.max, row.step) = (min as f32, max as f32, step as f32);
            OptionKind::Slider
        }
        Control::List(options) => {
            let at = options.iter().position(|(_, v)| same(v, value));
            row.choice = at.map_or(-1, |i| i as i32);
            row.choices = choices(options.iter().map(|(label, _)| label.as_str()));
            OptionKind::List
        }
        Control::Color => {
            row.color = slint_color(source::color(value));
            OptionKind::Color
        }
        Control::Text => {
            row.text = text().into();
            OptionKind::Text
        }
        Control::File(_) | Control::Folder => {
            row.text = file_name(text()).into();
            row.on = own;
            OptionKind::File
        }
    };
    row
}

impl Rows {
    pub fn new(items: Vec<Item>) -> Rows {
        Rows {
            items,
            shown: Vec::new(),
            model: Rc::default(),
        }
    }

    /// Brings the rows up to date. Rows that stay keep their controls, one of which the person may
    /// just be holding. `value` also says whether it is what the person chose.
    pub fn refresh(&mut self, value: impl Fn(&Item) -> (Value, bool)) {
        let of = |key: &str| Some(value(self.items.iter().find(|i| i.key == key)?).0);
        let items = self.items.iter().enumerate();
        let next: Vec<usize> = items
            .filter(|(_, item)| source::shown(&item.condition, &of))
            .map(|(i, _)| i)
            .collect();
        for (at, &i) in next.iter().enumerate() {
            while self.shown.get(at).is_some_and(|&old| old < i) {
                self.shown.remove(at);
                self.model.remove(at);
            }
            let (value, own) = value(&self.items[i]);
            let mut row = row(&self.items[i], &value, own);
            if self.shown.get(at) != Some(&i) {
                self.shown.insert(at, i);
                self.model.insert(at, row);
            } else if let Some(old) = self.model.row_data(at) {
                row.choices = old.choices.clone(); // They never change.
                if row != old {
                    self.model.set_row_data(at, row);
                }
            }
        }
        while self.shown.len() > next.len() {
            self.shown.pop();
            self.model.remove(self.shown.len());
        }
    }

    pub fn item(&self, row: usize) -> Option<&Item> {
        self.items.get(*self.shown.get(row)?)
    }

    /// What the person did with the control of a row, as the value that its author expects.
    pub fn number(&self, row: usize, n: f64) -> Option<(String, Value)> {
        let item = self.item(row)?;
        match item.control {
            Control::Slider { min, max, step } => {
                Some((item.key.clone(), number_value(snap(n, min, max, step))))
            }
            _ => None,
        }
    }

    pub fn choice(&self, row: usize, choice: usize) -> Option<(String, Value)> {
        let item = self.item(row)?;
        match &item.control {
            Control::List(options) => Some((item.key.clone(), options.get(choice)?.1.clone())),
            _ => None,
        }
    }
}

impl Panel {
    fn new(path: String, mut source: Source, adjust: Adjust) -> Panel {
        let mut panel = Panel {
            path,
            rows: Rows::new(std::mem::take(&mut source.items)),
            source,
            adjust,
            message: String::new(),
            unsaved: false,
            saved: None,
            timer: Timer::default(),
        };
        panel.refresh();
        panel
    }

    fn value(&self, item: &Item) -> Value {
        let chosen = self.adjust.set.get(&item.key);
        chosen.unwrap_or(&item.default).clone()
    }

    fn refresh(&mut self) {
        let chosen = &self.adjust.set;
        self.rows.refresh(|item| match chosen.get(&item.key) {
            Some(value) => (value.clone(), true),
            None => (item.default.clone(), false),
        });
    }

    fn set(&mut self, key: &str, value: Value) {
        let default = self.rows.items.iter().find(|i| i.key == key);
        if default.is_some_and(|i| same(&i.default, &value)) {
            self.adjust.set.remove(key);
        } else {
            self.adjust.set.insert(key.to_string(), value);
        }
        self.refresh();
    }

    fn set_number(&mut self, row: usize, n: f64) {
        if let Some((key, value)) = self.rows.number(row, n) {
            self.set(&key, value);
        }
    }

    fn set_choice(&mut self, row: usize, choice: usize) {
        if let Some((key, value)) = self.rows.choice(row, choice) {
            self.set(&key, value);
        }
    }

    fn set_value(&mut self, row: usize, value: Value) {
        if let Some(key) = self.rows.item(row).map(|i| i.key.clone()) {
            self.set(&key, value);
        }
    }

    fn reset(&mut self) {
        // Layers are no setting, somebody made them.
        self.adjust = Adjust {
            top: self.adjust.top.take(),
            ..Adjust::default()
        };
        self.message.clear();
        self.refresh();
    }
}

impl Controller {
    fn sync_panel(&self) {
        let (Some(win), Some(p)) = (self.weak.upgrade(), &self.panel) else {
            return;
        };
        let state = win.global::<AdjustState>();
        state.set_title(p.source.title.as_str().into());
        state.set_is_video(p.source.kind == Kind::Video);
        state.set_is_web(p.source.kind == Kind::Web);
        state.set_has_layers(p.source.maker == Maker::Naptop);
        state.set_on_top(p.adjust.top.is_some());
        let own = files::is_own(&p.source.dir) && p.source.kind != Kind::Video;
        // What is inside of a package cannot be edited.
        state.set_has_code(own && p.source.main_file().is_file());
        state.set_rows(ModelRc::from(p.rows.model.clone()));
        let fit = Fit::ALL.iter().position(|&f| f == p.adjust.fit);
        state.set_fit(fit.unwrap_or(0) as i32);
        state.set_level(p.adjust.level.map_or(0, |l| l.number() as i32 + 1));
        let (cards, t) = (&self.page_settings.cards, text::strings(self.lang));
        let names = card_names(&[t.as_usual, t.card_of_display], cards);
        state.set_cards(choices(names.iter().map(String::as_str)));
        let card = p.adjust.card.as_deref();
        state.set_card(card.map_or(0, |id| card_index(cards, id, 2)));
        state.set_net(p.adjust.net);
        let back = p.adjust.back.as_deref();
        state.set_back_name(back.map(file_name).unwrap_or_default().into());
        state.set_back_missing(back.is_some_and(|b| !Path::new(b).exists()));
        self.show_trouble();
    }

    /// Mistakes in the code of an own wallpaper come and go while its author works on it.
    pub(super) fn show_trouble(&self) {
        let (Some(win), Some(p)) = (self.weak.upgrade(), &self.panel) else {
            return;
        };
        let text = match self.settings.trouble(&p.path) {
            Some(trouble) => text::in_code(&trouble, self.lang),
            None => p.message.clone(),
        };
        win.global::<AdjustState>().set_message(text.into());
    }

    fn save_panel(&mut self) {
        let Some(p) = &mut self.panel else { return };
        if !std::mem::take(&mut p.unsaved) {
            return;
        }
        p.saved = Some(Instant::now());
        match self.settings.set_adjust(&p.path, &p.adjust) {
            Ok(()) => (self.services.notify_reload)(),
            Err(err) => self.record_save_error(err),
        }
    }
}

/// The person changed something. The first and the last of many changes are stored at once.
fn changed(ctrl: &Rc<RefCell<Controller>>) {
    let mut c = ctrl.borrow_mut();
    let Some(p) = &mut c.panel else { return };
    p.unsaved = true;
    let since = p.saved.map_or(SAVE_EVERY, |t| t.elapsed());
    if since >= SAVE_EVERY {
        c.save_panel();
    } else if !p.timer.running() {
        let weak = Rc::downgrade(ctrl);
        let wait = SAVE_EVERY - since;
        p.timer.start(slint::TimerMode::SingleShot, wait, move || {
            if let Some(ctrl) = weak.upgrade() {
                ctrl.borrow_mut().save_panel();
            }
        });
    }
}

fn read_back_picture(path: Option<String>) {
    std::thread::spawn(move || {
        let thumb = path.as_deref().and_then(probe::thumbnail);
        on_ui(move |ctrl| {
            let c = ctrl.borrow();
            if let (Some(win), Some(p)) = (c.weak.upgrade(), &c.panel)
                && p.adjust.back == path
            {
                let picture = thumb.as_ref().map(thumb_to_image).unwrap_or_default();
                win.global::<AdjustState>().set_back_picture(picture);
            }
        });
    });
}

/// Shows the panel for tile `index` of the library.
pub(super) fn open(ctrl: &Rc<RefCell<Controller>>, index: usize) {
    let (path, lang) = {
        let c = ctrl.borrow();
        let Some(path) = index.checked_sub(1).and_then(|i| c.lib.items.get(i)) else {
            return;
        };
        (path.clone(), c.lang)
    };
    std::thread::spawn(move || {
        let source = source::open(Path::new(&path), lang);
        on_ui(move |ctrl| match source {
            Ok(source) => show(&ctrl, path, source),
            Err(problem) => {
                let known = Known {
                    title: ctrl.borrow().title(&path),
                    picture: None,
                    problem: Some(problem),
                };
                ctrl.borrow_mut().learn(&path, known);
                leave(&ctrl);
            }
        });
    });
}

fn show(ctrl: &Rc<RefCell<Controller>>, path: String, source: Source) {
    let mut c = ctrl.borrow_mut();
    c.save_panel(); // That of another wallpaper.
    if !c.used().iter().any(|p| same_path(p, &path)) {
        return; // Another wallpaper was chosen while the files were read.
    }
    let adjust = c.settings.adjust(&path);
    let back = adjust.back.clone();
    c.panel = Some(Panel::new(path, source, adjust));
    c.sync_panel();
    if let Some(win) = c.weak.upgrade() {
        let state = win.global::<AdjustState>();
        state.set_back_picture(Image::default());
        state.set_scroll_y(0.0);
        win.set_page(Page::Adjust);
    }
    if back.is_some() {
        read_back_picture(back);
    }
}

fn leave(ctrl: &Rc<RefCell<Controller>>) {
    close(ctrl);
    if let Some(win) = ctrl.borrow().weak.upgrade()
        && win.get_page() == Page::Adjust
    {
        win.set_page(Page::Library);
    }
}

/// Another wallpaper or display was chosen: the panel follows, or closes when there is nothing to
/// change.
pub(super) fn follow(ctrl: &Rc<RefCell<Controller>>) {
    let next = {
        let c = ctrl.borrow();
        let Some(p) = &c.panel else { return };
        let used = c.used();
        if used.iter().any(|u| same_path(u, &p.path)) {
            return;
        }
        used.iter().find_map(|u| c.tile_of(u))
    };
    // A removed wallpaper leaves nothing behind, not even the change of a moment ago.
    {
        let mut c = ctrl.borrow_mut();
        let removed = c
            .panel
            .as_ref()
            .is_some_and(|p| c.tile_of(&p.path).is_none());
        if removed && let Some(p) = &mut c.panel {
            p.unsaved = false;
        }
    }
    match next {
        Some(index) => open(ctrl, index),
        None => leave(ctrl),
    }
}

/// Stores what is not stored yet. The panel or the window is closed.
pub(super) fn close(ctrl: &Rc<RefCell<Controller>>) {
    let mut c = ctrl.borrow_mut();
    c.save_panel();
    c.panel = None;
}

/// Runs a dialog of Windows, then `done` with its answer, if the panel still shows this wallpaper.
fn ask<T: Send + 'static>(
    ctrl: &Rc<RefCell<Controller>>,
    dialog: impl FnOnce(dialogs::Owner) -> Option<T> + Send + 'static,
    done: impl FnOnce(&mut Panel, T) + Send + 'static,
) {
    let (owner, path) = {
        let c = ctrl.borrow();
        let Some(p) = &c.panel else { return };
        (c.owner(), p.path.clone())
    };
    super::ask(owner, dialog, move |ctrl, answer| {
        let back = {
            let mut c = ctrl.borrow_mut();
            let Some(p) = c.panel.as_mut().filter(|p| p.path == path) else {
                return;
            };
            let before = p.adjust.back.clone();
            done(p, answer);
            let after = p.adjust.back.clone();
            c.sync_panel();
            (after != before).then_some(after)
        };
        changed(&ctrl);
        if let Some(back) = back {
            read_back_picture(back);
        }
    });
}

fn pick_file(ctrl: &Rc<RefCell<Controller>>, row: usize) {
    let (kind, videos, pictures) = {
        let c = ctrl.borrow();
        let item = c.panel.as_ref().and_then(|p| p.rows.item(row));
        let kind = match item.map(|i| &i.control) {
            Some(Control::File(kind)) => Some(*kind),
            Some(Control::Folder) => None,
            _ => return,
        };
        let t = text::strings(c.lang);
        (kind, t.videos, t.pictures)
    };
    let dialog = move |owner| {
        let both = [dialogs::PICTURES, dialogs::VIDEOS].join(";");
        let filters: &[(&str, &str)] = match kind {
            None => &[],
            Some(FileKind::Any) => &[("*.*", "*.*")],
            Some(FileKind::Picture) => &[(pictures, dialogs::PICTURES)],
            Some(FileKind::Video) => &[(videos, dialogs::VIDEOS)],
            Some(FileKind::PictureOrVideo) => {
                &[(&format!("{pictures}, {}", videos.to_lowercase()), &both)]
            }
        };
        dialogs::open(owner, filters, false).pop()
    };
    ask(ctrl, dialog, move |p, path| p.set_value(row, json!(path)));
}

fn pick_back(ctrl: &Rc<RefCell<Controller>>) {
    let lang = ctrl.borrow().lang;
    let t = text::strings(lang);
    let dialog = move |owner| {
        let path = dialogs::open(owner, &[(t.videos, dialogs::VIDEOS)], false).pop()?;
        let verdict = probe::check(&path);
        Some((path, verdict))
    };
    ask(ctrl, dialog, move |p, (path, verdict)| {
        let problem = match verdict {
            Verdict::Playable => {
                p.message.clear();
                p.adjust.back = Some(path);
                return;
            }
            Verdict::NeedsCodec(codec) => Problem::NeedsCodec(codec),
            Verdict::Unreadable => Problem::Unreadable,
        };
        let title = t.not_added.replace("{file}", &file_name(&path));
        p.message = format!("{title}\n{}", text::reason(&problem, lang).long);
    });
}

/// Opens the files of an own wallpaper where they can be edited.
fn edit_code(ctrl: &Rc<RefCell<Controller>>) {
    let c = ctrl.borrow();
    let Some(p) = &c.panel else { return };
    let main = p.source.main_file();
    let mut file = main.clone();
    if p.source.maker == Maker::Naptop
        && let Ok(text) = std::fs::read_to_string(&main)
        && let Ok(old) = native::Design::read(&text)
    {
        let mut new = old.clone();
        let script = create::script(&p.source.dir, &mut new, c.lang);
        let stored = new == old || create::store(&p.source.dir, &new.text()).is_ok();
        file = script.ok().filter(|_| stored).unwrap_or(file);
    }
    open_external(&p.source.dir.to_string_lossy());
    super::edit_file(&file);
}

/// Says why something that the person wanted did not work.
pub(super) fn tell(ctrl: &Rc<RefCell<Controller>>, message: String) {
    let mut c = ctrl.borrow_mut();
    if let Some(p) = &mut c.panel {
        p.message = message;
        c.show_trouble();
    }
}

pub(super) fn wire(window: &SettingsWindow, ctrl: &Rc<RefCell<Controller>>) {
    let state = window.global::<AdjustState>();
    let at = |row: i32| usize::try_from(row).unwrap_or(usize::MAX);
    // Changes the panel, shows what follows from that, and stores it.
    let change = {
        let ctrl = ctrl.clone();
        move |f: &dyn Fn(&mut Panel)| {
            {
                let mut c = ctrl.borrow_mut();
                let Some(p) = &mut c.panel else { return };
                f(p);
            }
            changed(&ctrl);
        }
    };
    {
        let weak = window.as_weak();
        state.on_back(move || {
            if let Some(w) = weak.upgrade() {
                w.set_page(Page::Library);
            }
        });
    }
    {
        let change = change.clone();
        state.on_set_on(move |row, on| change(&|p| p.set_value(at(row), json!(on))));
    }
    {
        let change = change.clone();
        state.on_set_number(move |row, n| change(&|p| p.set_number(at(row), f64::from(n))));
    }
    {
        let change = change.clone();
        state.on_set_choice(move |row, choice| change(&|p| p.set_choice(at(row), at(choice))));
    }
    {
        let change = change.clone();
        state.on_set_text(move |row, text| {
            change(&|p| p.set_value(at(row), json!(text.as_str())));
        });
    }
    {
        let change = change.clone();
        state.on_clear_file(move |row| {
            change(&|p| {
                if let Some(default) = p.rows.item(at(row)).map(|i| i.default.clone()) {
                    p.set_value(at(row), default);
                }
            });
        });
    }
    {
        let change = change.clone();
        state.on_set_fit(move |i| {
            change(&|p| p.adjust.fit = Fit::ALL.get(at(i)).copied().unwrap_or_default());
        });
    }
    {
        let change = change.clone();
        // The first choice follows the settings of the app.
        state.on_set_level(move |i| {
            change(&|p| p.adjust.level = Level::ALL.get(at(i - 1)).copied());
        });
    }
    {
        let (change, c) = (change.clone(), ctrl.clone());
        state.on_set_card(move |i| {
            let card = {
                let cards = &c.borrow().page_settings.cards;
                let one = cards.get(at(i - 2)).map(|c| c.id.clone());
                (i > 0).then(|| one.unwrap_or_default())
            };
            change(&|p| p.adjust.card = card.clone());
        });
    }
    {
        let change = change.clone();
        state.on_set_net(move |on| change(&|p| p.adjust.net = on));
    }
    {
        let (change, c) = (change.clone(), ctrl.clone());
        state.on_clear_back(move || {
            change(&|p| p.adjust.back = None);
            c.borrow().sync_panel();
        });
    }
    {
        let c = ctrl.clone();
        state.on_reset(move || {
            change(&Panel::reset);
            c.borrow().sync_panel();
        });
    }
    {
        let c = ctrl.clone();
        state.on_pick_color(move |row| {
            let row = at(row);
            let now = {
                let c = c.borrow();
                let Some(p) = &c.panel else { return };
                let Some(item) = p.rows.item(row) else { return };
                source::color(&p.value(item))
            };
            let dialog = move |owner| dialogs::color(owner, now);
            ask(&c, dialog, move |p, rgb| {
                p.set_value(row, source::color_value(p.source.maker, rgb));
            });
        });
    }
    {
        let c = ctrl.clone();
        state.on_pick_file(move |row| pick_file(&c, at(row)));
    }
    {
        let c = ctrl.clone();
        state.on_pick_back(move || pick_back(&c));
    }
    {
        let c = ctrl.clone();
        state.on_edit_layers(move || {
            let panel = c.borrow().panel.as_ref().map(|p| {
                let mut source = p.source.clone();
                source.items.clone_from(&p.rows.items);
                (p.path.clone(), source, p.adjust.clone())
            });
            match panel {
                Some((_, own, _)) if own.maker == Maker::Naptop => {
                    create::open(&c, Some(&own.path));
                }
                Some((path, source, adjust)) => create::open_on_top(&c, path, source, adjust),
                None => {}
            }
        });
    }
    {
        let c = ctrl.clone();
        state.on_edit_code(move || edit_code(&c));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cards::Card;
    use crate::settings::Settings;
    use crate::ui::tests::{HeadlessPlatform, Scratch, test_services};
    use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn item(key: &str, control: Control, default: Value) -> Item {
        Item {
            key: key.into(),
            label: key.into(),
            control,
            default,
            condition: String::new(),
        }
    }

    fn source(items: Vec<Item>) -> Source {
        Source {
            path: r"D:\a\project.json".into(),
            kind: Kind::Scene,
            maker: Maker::Engine,
            title: "Biển #1 100%".into(),
            dir: r"D:\a".into(),
            file: "scene.json".into(),
            own: r"D:\a".into(),
            preview: None,
            items,
        }
    }

    fn panel(items: Vec<Item>) -> Panel {
        Panel::new(
            r"D:\a\project.json".into(),
            source(items),
            Adjust::default(),
        )
    }

    fn labels(p: &Panel) -> Vec<String> {
        p.rows.model.iter().map(|r| r.label.to_string()).collect()
    }

    #[test]
    fn every_control_gives_the_value_its_author_expects() {
        let slider = |min, max, step| Control::Slider { min, max, step };
        let list = Control::List(vec![
            ("Tuyết".into(), json!("snow")),
            ("Mưa".into(), json!("rain")),
        ]);
        let mut p = panel(vec![
            item("head", Control::Heading, Value::Null),
            item("on", Control::Switch, json!(true)),
            item("size", slider(0.0, 100.0, 1.0), json!(50)),
            item("fine", slider(0.0, 1.0, 0.1), json!(0.5)),
            item("kind", list, json!("snow")),
            item("color", Control::Color, json!("1 1 1")),
            item("text", Control::Text, json!("xin chào")),
            item("file", Control::File(FileKind::Picture), json!("a/b.png")),
        ]);
        let row = |p: &Panel, i| p.rows.model.row_data(i).unwrap();
        assert_eq!(row(&p, 0).kind, OptionKind::Heading);
        assert_eq!(row(&p, 7).text, "b.png");
        assert!(!row(&p, 7).on, "the author's own file cannot be taken away");

        p.set_value(1, json!(false));
        p.set_number(2, 72.4);
        p.set_number(3, 0.299_999);
        p.set_choice(4, 1);
        p.set_value(5, source::color_value(Maker::Engine, [255, 0, 0]));
        p.set_value(6, json!("Nền #1 100%"));
        p.set_value(7, json!(r"D:\Ảnh\hoa.png"));
        let set = Value::Object(p.adjust.set.clone());
        assert_eq!(
            set,
            json!({"on": false, "size": 72, "fine": 0.3, "kind": "rain", "color": "1 0 0",
                   "text": "Nền #1 100%", "file": r"D:\Ảnh\hoa.png"})
        );
        assert_eq!(row(&p, 2).text, "72");
        assert_eq!(row(&p, 4).choice, 1);
        assert_eq!(row(&p, 5).color, slint_color([255, 0, 0]));
        assert!(row(&p, 7).on && row(&p, 7).text == "hoa.png");

        // Beyond the ends, and rows and choices that are not there.
        p.set_number(2, 1e9);
        assert_eq!(p.adjust.set["size"], json!(100));
        p.set_number(2, f64::from(f32::NEG_INFINITY));
        assert_eq!(p.adjust.set["size"], json!(0));
        p.set_choice(4, 9);
        p.set_choice(99, 0);
        p.set_value(99, json!(1));
        assert_eq!(p.adjust.set["kind"], json!("rain"));

        // What the author wanted anyway is not stored.
        p.set_number(2, 50.0);
        p.set_value(1, json!(true));
        p.set_choice(4, 0);
        assert_eq!(p.adjust.set.len(), 4);
        p.adjust.top = Some("a".into());
        p.reset();
        assert_eq!(p.adjust.text(), r#"{"top":"a"}"#);
        assert_eq!(row(&p, 6).text, "xin chào");
    }

    #[test]
    fn options_come_and_go_with_their_condition() {
        let when = |key: &str, condition: &str| Item {
            condition: condition.into(),
            ..item(key, Control::Text, json!(""))
        };
        let mut p = panel(vec![
            when("snow only", "weather.value == true"),
            item("weather", Control::Switch, json!(false)),
            when("a", "weather.value == true"),
            when("b", "weather.value == false"),
            when("c", "weather.value == true"),
        ]);
        assert_eq!(labels(&p), ["weather", "b"]);
        p.set_value(0, json!(true));
        assert_eq!(labels(&p), ["snow only", "weather", "a", "c"]);
        assert!(p.rows.model.row_data(1).unwrap().on);
        p.set_value(1, json!(false));
        assert_eq!(labels(&p), ["weather", "b"]);
        // The row that a text goes to is counted among those that are shown.
        p.set_value(1, json!("chữ"));
        assert_eq!(p.adjust.set.get("b"), Some(&json!("chữ")));
    }

    #[test]
    fn numbers_look_like_people_write_them() {
        assert_eq!(number_text(3.0), "3");
        assert_eq!(number_text(0.1 + 0.2), "0.3");
        assert_eq!(number_text(-12.345), "-12.35");
        assert_eq!(number_value(4.0).to_string(), "4");
        assert_eq!(snap(0.1 + 0.2, 0.0, 1.0, 0.1), 0.3);
        assert_eq!(snap(7.0, 5.0, 1.0, 0.0), 5.0); // An author who mixed up the ends.
    }

    /// Through the window, the way a click comes.
    #[test]
    fn what_is_picked_for_one_wallpaper_is_stored() {
        slint::platform::set_platform(Box::new(HeadlessPlatform {
            window: MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer),
            clock_ms: Arc::default(),
            calls: None,
        }))
        .unwrap();
        let scratch = Scratch::new("ui_panel_lists");
        let settings = Settings::open(scratch.key()).unwrap();
        let path = r"D:\a\project.json";
        settings.add(path).unwrap();
        let win = SettingsWindow::new().unwrap();
        let mut ctrl = Controller::for_test(settings, test_services());
        ctrl.weak = win.as_weak();
        ctrl.page_settings.cards = Vec::from(["a", "b"].map(|id| Card {
            id: id.into(),
            name: id.into(),
            luid: Default::default(),
        }));
        let ctrl = Rc::new(RefCell::new(ctrl));
        wire(&win, &ctrl);
        let state = win.global::<AdjustState>();
        for (i, card) in [(3, Some("b")), (2, Some("a")), (1, Some("")), (0, None)] {
            ctrl.borrow_mut().panel = Some(panel(vec![]));
            state.invoke_set_fit(1);
            state.invoke_set_level(2);
            state.invoke_set_card(i);
            state.invoke_set_net(true);
            close(&ctrl);
            let stored = ctrl.borrow().settings.adjust(path);
            assert_eq!(stored.card.as_deref(), card);
            let others = (stored.fit, stored.level, stored.net);
            assert_eq!(others, (Fit::ALL[1], Some(Level::ALL[1]), true));
        }
    }

    #[test]
    fn the_last_of_many_quick_changes_is_kept() {
        let scratch = Scratch::new("ui_quick_changes");
        let settings = Settings::open(scratch.key()).unwrap();
        let path = r"D:\a\project.json";
        settings.add(path).unwrap();
        let reloads = Arc::new(AtomicUsize::new(0));
        let mut services = test_services();
        {
            let reloads = reloads.clone();
            services.notify_reload = Arc::new(move || {
                reloads.fetch_add(1, Ordering::Relaxed);
            });
        }
        let ctrl = Rc::new(RefCell::new(Controller::for_test(settings, services)));
        let slider = Control::Slider {
            min: 0.0,
            max: 1000.0,
            step: 1.0,
        };
        ctrl.borrow_mut().panel = Some(panel(vec![item("size", slider, json!(0))]));
        for n in 1..=200 {
            let mut c = ctrl.borrow_mut();
            c.panel.as_mut().unwrap().set_number(0, f64::from(n));
            drop(c);
            changed(&ctrl);
            if n == 1 {
                let stored = ctrl.borrow().settings.adjust(path);
                assert_eq!(stored.set["size"], json!(1), "the first one at once");
            }
        }
        close(&ctrl);
        let stored = ctrl.borrow().settings.adjust(path);
        assert_eq!(stored.set["size"], json!(200));
        let reloads = reloads.load(Ordering::Relaxed);
        assert!((2..=20).contains(&reloads), "{reloads}");
    }
}
