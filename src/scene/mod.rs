//! Effect wallpapers. Everything here runs in the locked process, except `files`.

mod bytes;
pub mod files;
mod film;
mod gpu;
mod math;
mod pace;
mod plan;
mod shader;
mod tex;

/// Something wrong in a file that a person wrote. Line 0 means the whole file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trouble {
    pub file: String,
    pub line: u32,
    pub text: String,
}
