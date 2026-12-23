//! Everything that adds wallpapers: files, folders, and those of Wallpaper Engine.

use super::{AddState, Controller, Page, SettingsWindow};
use slint::ComponentHandle;
use std::cell::RefCell;
use std::rc::Rc;

/// What "Thêm hình nền" does.
pub(super) fn open(ctrl: &Rc<RefCell<Controller>>) {
    super::library::pick_files(ctrl);
}

pub(super) fn wire(window: &SettingsWindow, _ctrl: &Rc<RefCell<Controller>>) {
    let weak = window.as_weak();
    window.global::<AddState>().on_back(move || {
        if let Some(w) = weak.upgrade() {
            w.set_page(Page::Library);
        }
    });
}
