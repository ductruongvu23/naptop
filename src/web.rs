//! Web wallpapers in WebView2, drawn into a visual of the wallpaper window.
//! Everything runs on the thread that owns the windows, and nothing here waits.
#![allow(unsafe_code)]

use crate::look::Adjust;
use crate::song::Song;
use crate::sound::Levels;
use crate::source::Source;
use crate::text::Lang;
use std::path::PathBuf;
use windows::Win32::Foundation::HWND;
use windows_core::IUnknown;

pub struct Order {
    pub source: Source,
    pub adjust: Adjust,
    /// Pictures per second.
    pub fps: u32,
    /// Of the display, in pixels.
    pub size: (u32, u32),
    /// Part of `size` the page is drawn at: 100, 75 or 50.
    pub percent: u32,
    /// A video plays behind the page, so its background must let it through.
    pub over_video: bool,
    pub lang: Lang,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    Shown,
    Failed(i32),
    Wants {
        sound: bool,
        song: bool,
    },
    /// An error in the code of the page, for people who edit it.
    Trouble(String),
}

/// The browsers of all web wallpapers.
pub struct Web {}

/// One page. Dropping it closes it.
pub struct Page {}

/// Whether WebView2 is on this PC.
pub fn available() -> bool {
    todo!()
}

impl Web {
    /// `data` is the folder for the browser's own files.
    pub fn new(_data: PathBuf) -> Web {
        todo!()
    }

    /// `visual` is an IDCompositionVisual of the caller. `tell` may be called at any time, also from
    /// inside other calls, so it must only post.
    pub fn open(
        &self,
        _order: Order,
        _window: HWND,
        _visual: &IUnknown,
        _tell: Box<dyn Fn(News)>,
    ) -> Page {
        todo!()
    }
}

impl Page {
    /// The person changed something in the author's own items.
    pub fn set(&self, _adjust: &Adjust) {
        todo!()
    }

    pub fn play(&self) {
        todo!()
    }

    pub fn pause(&self) {
        todo!()
    }

    pub fn sound(&self, _levels: &Levels) {
        todo!()
    }

    pub fn song(&self, _song: &Song) {
        todo!()
    }

    /// In pixels of the display.
    pub fn mouse(&self, _x: i32, _y: i32, _down: bool) {
        todo!()
    }

    /// What is on the screen, as a PNG file. None when the page cannot say.
    pub fn picture(&self, _done: Box<dyn FnOnce(Option<Vec<u8>>)>) {
        todo!()
    }
}
