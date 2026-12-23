//! Effect wallpapers. Everything here runs in the locked process, except `files`.

mod bloom;
mod bytes;
mod compose;
pub mod engine;
pub mod files;
mod film;
mod gpu;
mod layer;
mod math;
pub mod native;
mod pace;
mod particle;
mod plan;
mod puppet;
pub mod run;
mod script;
mod setting;
mod shader;
pub mod tex;
pub mod text;
mod value;

use std::fmt;

/// Something wrong in a file that a person wrote. Line 0 means the whole file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trouble {
    pub file: String,
    pub line: u32,
    pub text: String,
}

impl fmt::Display for Trouble {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self.line {
            0 => write!(f, "{}: {}", self.file, self.text),
            line => write!(f, "{}:{line}: {}", self.file, self.text),
        }
    }
}

/// What a wallpaper listens to. The rest does not have to be measured for it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Wants {
    pub sound: bool,
    pub mouse: bool,
    pub song: bool,
}
