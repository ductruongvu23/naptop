//! The page that changes one wallpaper.

use super::{AdjustState, Controller, Page, SettingsWindow};
use slint::ComponentHandle;
use std::cell::RefCell;
use std::rc::Rc;

/// Shows the page for tile `index` of the library.
pub(super) fn open(_ctrl: &Rc<RefCell<Controller>>, _index: usize) {}

/// Stores what is not stored yet. The page or the window is about to close.
pub(super) fn close(_ctrl: &Rc<RefCell<Controller>>) {}

pub(super) fn wire(window: &SettingsWindow, ctrl: &Rc<RefCell<Controller>>) {
    let (weak, ctrl) = (window.as_weak(), ctrl.clone());
    window.global::<AdjustState>().on_back(move || {
        close(&ctrl);
        if let Some(w) = weak.upgrade() {
            w.set_page(Page::Library);
        }
    });
}
