//! The page that adds wallpapers of Wallpaper Engine. They play from where they are.

use super::library::{self, thumb_to_image};
use super::{AddState, Controller, FoundTile, Page, SettingsWindow, on_ui, path_key};
use crate::source::{self, Problem};
use crate::text::{self, Lang};
use crate::{library as files, probe};
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;

struct Wallpaper {
    path: PathBuf,
    title: String,
    picture: Option<PathBuf>,
    problem: Option<Problem>,
}

/// What the page shows, in the order of its tiles.
#[derive(Default)]
pub(super) struct Found {
    all: Vec<Wallpaper>,
    tiles: Rc<VecModel<FoundTile>>,
    /// The tiles whose picture was read or is being read.
    asked: HashSet<usize>,
}

fn read(folder: &Path, lang: Lang) -> Wallpaper {
    let (title, picture) = source::label(folder);
    let (path, problem) = match source::open(folder, lang) {
        Ok(source) => (source.path, None),
        Err(problem) => (folder.to_path_buf(), Some(problem)),
    };
    Wallpaper {
        path,
        title,
        picture,
        problem,
    }
}

/// What "Thêm hình nền" does: shows the page, or lets the person choose files when this PC has no
/// wallpapers of Wallpaper Engine.
pub(super) fn open(ctrl: &Rc<RefCell<Controller>>) {
    let lang = {
        let mut c = ctrl.borrow_mut();
        if c.lib.busy || c.lib.picking {
            return;
        }
        c.set_busy(true);
        c.lang
    };
    std::thread::spawn(move || {
        let folders = files::engine_wallpapers();
        let mut all: Vec<_> = folders.iter().map(|f| read(f, lang)).collect();
        all.sort_by_cached_key(|w| (w.problem.is_some(), w.title.to_lowercase()));
        on_ui(move |ctrl| {
            ctrl.borrow_mut().set_busy(false);
            if all.is_empty() {
                library::pick_files(&ctrl);
            } else {
                ctrl.borrow_mut().show_found(all);
            }
        });
    });
}

/// The page is closed. Its pictures are not needed any more.
pub(super) fn close(ctrl: &Rc<RefCell<Controller>>) {
    let mut c = ctrl.borrow_mut();
    c.add = Found::default();
    c.sync_found();
}

impl Controller {
    fn show_found(&mut self, all: Vec<Wallpaper>) {
        let have: HashSet<String> = self.lib.items.iter().map(|p| path_key(p)).collect();
        let tile = |w: &Wallpaper| FoundTile {
            name: w.title.as_str().into(),
            picture: Image::default(),
            problem: w.problem.as_ref().map_or(SharedString::new(), |p| {
                text::reason(p, self.lang).short.into()
            }),
            added: have.contains(&path_key(&w.path.to_string_lossy())),
            chosen: false,
        };
        self.add = Found {
            tiles: Rc::new(all.iter().map(tile).collect::<VecModel<_>>()),
            all,
            asked: HashSet::new(),
        };
        self.sync_found();
        if let Some(win) = self.weak.upgrade() {
            win.set_page(Page::Add);
        }
    }

    fn sync_found(&self) {
        if let Some(win) = self.weak.upgrade() {
            let state = win.global::<AddState>();
            state.set_tiles(ModelRc::from(self.add.tiles.clone()));
            state.set_chosen(self.add.chosen().len() as i32);
        }
    }
}

impl Found {
    fn chosen(&self) -> Vec<String> {
        let both = self.all.iter().zip(self.tiles.iter());
        both.filter(|(_, tile)| tile.chosen)
            .map(|(w, _)| w.path.to_string_lossy().into_owned())
            .collect()
    }

    fn toggle(&self, index: usize) {
        if let Some(mut tile) = self.tiles.row_data(index)
            && tile.problem.is_empty()
            && !tile.added
        {
            tile.chosen = !tile.chosen;
            self.tiles.set_row_data(index, tile);
        }
    }

    fn pictures_to_read(&mut self, first: usize, last: usize) -> Vec<(usize, PathBuf)> {
        let on_screen = self.all.iter().enumerate().skip(first);
        on_screen
            .take((last + 1).saturating_sub(first))
            .filter_map(|(i, w)| Some((i, w.picture.clone()?)))
            .filter(|(i, _)| self.asked.insert(*i))
            .collect()
    }
}

fn load_pictures(ctrl: &Rc<RefCell<Controller>>, first: usize, last: usize) {
    let wanted = ctrl.borrow_mut().add.pictures_to_read(first, last);
    if wanted.is_empty() {
        return;
    }
    std::thread::spawn(move || {
        for (i, file) in wanted {
            let Some(thumb) = probe::thumbnail(&file.to_string_lossy()) else {
                continue;
            };
            on_ui(move |ctrl| {
                let c = ctrl.borrow();
                // The page may have been opened again, with other wallpapers.
                let same = c.add.all.get(i).and_then(|w| w.picture.as_ref()) == Some(&file);
                if same && let Some(mut tile) = c.add.tiles.row_data(i) {
                    tile.picture = thumb_to_image(&thumb);
                    c.add.tiles.set_row_data(i, tile);
                }
            });
        }
    });
}

pub(super) fn wire(window: &SettingsWindow, ctrl: &Rc<RefCell<Controller>>) {
    let state = window.global::<AddState>();
    {
        let weak = window.as_weak();
        state.on_back(move || {
            if let Some(w) = weak.upgrade() {
                w.set_page(Page::Library);
            }
        });
    }
    {
        let c = ctrl.clone();
        state.on_toggle(move |i| {
            let c = c.borrow();
            c.add.toggle(usize::try_from(i).unwrap_or(usize::MAX));
            c.sync_found();
        });
    }
    {
        let c = ctrl.clone();
        state.on_add(move || {
            let chosen = c.borrow().add.chosen();
            library::take_files(&c, chosen);
        });
    }
    {
        let c = ctrl.clone();
        state.on_pick_files(move || library::pick_files(&c));
    }
    {
        let c = ctrl.clone();
        state.on_seen(move |first, last| {
            let at = |n: i32| usize::try_from(n).unwrap_or(0);
            load_pictures(&c, at(first), at(last));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wallpaper(title: &str, problem: Option<Problem>) -> Wallpaper {
        Wallpaper {
            path: format!(r"D:\wallpapers\{title}\project.json").into(),
            title: title.into(),
            picture: Some(format!(r"D:\wallpapers\{title}\preview.jpg").into()),
            problem,
        }
    }

    #[test]
    fn only_what_plays_and_is_new_can_be_chosen() {
        let scratch = crate::ui::tests::Scratch::new("ui_found");
        let settings = crate::settings::Settings::open(scratch.key()).unwrap();
        settings.add(r"D:\Wallpapers\Sea\project.json").unwrap();
        let mut c = Controller::for_test(settings, crate::ui::tests::test_services());
        c.show_found(vec![
            wallpaper("sea", None),
            wallpaper("snow", None),
            wallpaper("stars", None),
            wallpaper("city", Some(Problem::ThreeD)),
        ]);
        for i in [0, 1, 2, 2, 3, 99] {
            c.add.toggle(i);
        }
        assert_eq!(c.add.chosen(), [r"D:\wallpapers\snow\project.json"]);
        let city = c.add.tiles.row_data(3).unwrap();
        assert_eq!(city.problem, "Nền 3D, chưa chạy được");

        let read = |c: &mut Controller, a, b| -> Vec<usize> {
            let wanted = c.add.pictures_to_read(a, b);
            wanted.into_iter().map(|(i, _)| i).collect()
        };
        assert_eq!(read(&mut c, 0, 1), [0, 1]);
        assert_eq!(read(&mut c, 1, 9), [2, 3], "each picture is read once");
        assert_eq!(read(&mut c, 9, 0), [0usize; 0]);
    }
}
