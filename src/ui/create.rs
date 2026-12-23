//! The page that makes a wallpaper out of layers.

use super::{Controller, CreateState, Page, SettingsWindow};
use slint::ComponentHandle;
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

/// Shows the page for the `naptop.json` of a wallpaper, or lets the person choose a template first.
pub(super) fn open(_ctrl: &Rc<RefCell<Controller>>, _wallpaper: Option<&Path>) {}

/// Stores what is not stored yet and stops the preview. The page or the window is about to close.
pub(super) fn close(_ctrl: &Rc<RefCell<Controller>>) {}

pub(super) fn wire(window: &SettingsWindow, ctrl: &Rc<RefCell<Controller>>) {
    let (weak, ctrl) = (window.as_weak(), ctrl.clone());
    window.global::<CreateState>().on_back(move || {
        close(&ctrl);
        if let Some(w) = weak.upgrade() {
            w.set_page(Page::Library);
        }
    });
}
