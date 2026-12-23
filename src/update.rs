//! Asks GitHub for a newer Naptop, downloads it, checks it and starts its installer.
#![allow(unsafe_code)]

use std::path::{Path, PathBuf};

pub type Version = [u32; 3];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    /// The page that says what is new.
    pub page: String,
    pub url: String,
    pub size: u64,
    pub sha256: [u8; 32],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    Offline,
    NoRelease,
    /// What arrived is not what GitHub announced.
    Changed,
    Cancelled,
    File(i32),
}

/// `v0.2.0` or `0.2.0`, nothing else.
pub fn version(_text: &str) -> Option<Version> {
    todo!()
}

/// The version of this program.
pub fn current() -> Version {
    todo!()
}

/// What GitHub says about the newest release.
pub fn read(_json: &str) -> Result<Release, Trouble> {
    todo!()
}

/// None when this is the newest.
pub fn newer() -> Result<Option<Release>, Trouble> {
    todo!()
}

/// `tell` hears how many bytes have arrived and answers false to cancel.
pub fn download(
    _release: &Release,
    _folder: &Path,
    _tell: &dyn Fn(u64) -> bool,
) -> Result<PathBuf, Trouble> {
    todo!()
}

/// Starts the installer without questions. It closes Naptop, replaces it and starts it again.
pub fn install(_file: &Path) -> windows_core::Result<()> {
    todo!()
}
