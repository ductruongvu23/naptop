//! The song that any player on this PC reports to Windows.
#![allow(unsafe_code)]

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Playback {
    #[default]
    Stopped,
    Playing,
    Paused,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Song {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub state: Playback,
    /// The picture file as the player gave it, empty when there is none.
    pub cover: Vec<u8>,
}

/// Tells about every change until it is dropped.
pub struct Songs {}

impl Songs {
    pub fn start(_tell: impl Fn(Song) + Send + 'static) -> windows_core::Result<Songs> {
        todo!()
    }
}
