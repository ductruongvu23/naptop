//! Finds the wallpapers of Wallpaper Engine on this PC, and unpacks, packs and deletes wallpapers.
#![allow(unsafe_code)]

use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// A name in the archive that leads out of its folder, or a link.
    Unsafe(String),
    TooLarge,
    Empty,
    Tool(String),
}

/// Naptop's own folder, %LOCALAPPDATA%\Naptop.
pub fn data() -> Option<PathBuf> {
    todo!()
}

/// The folder of Wallpaper Engine.
pub fn engine() -> Option<PathBuf> {
    todo!()
}

/// The folders of all wallpapers that Wallpaper Engine has on this PC.
pub fn engine_wallpapers() -> Vec<PathBuf> {
    todo!()
}

/// Unpacks a .zip or .naptop into a new folder under `wallpapers`.
pub fn unpack(_archive: &Path, _wallpapers: &Path) -> Result<PathBuf, Trouble> {
    todo!()
}

/// Packs a wallpaper made in Naptop into one .naptop file, together with every file it uses.
pub fn pack(_folder: &Path, _target: &Path) -> Result<(), Trouble> {
    todo!()
}

/// A folder under `wallpapers` that does not exist yet, named after a title.
pub fn free_folder(_wallpapers: &Path, _title: &str) -> PathBuf {
    todo!()
}

/// Moves a folder to the recycle bin.
pub fn recycle(_folder: &Path) -> windows_core::Result<()> {
    todo!()
}
