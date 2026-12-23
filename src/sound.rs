//! Turns what the PC plays into 128 numbers. Nothing is recorded.
#![allow(unsafe_code)]

use std::time::Instant;

/// 64 numbers for the left side and 64 for the right, low to high, each 0..=1.
pub type Levels = [f32; 128];

/// Listens to the default speaker while something plays. Belongs to one thread with COM started.
pub struct Ear {}

impl Ear {
    pub fn new() -> Ear {
        todo!()
    }

    /// The levels right now. Called for every picture.
    pub fn hear(&mut self, _now: Instant) -> Levels {
        todo!()
    }
}

/// The levels of the newest samples of both sides, not smoothed.
pub fn bands(_left: &[f32], _right: &[f32], _rate: f32) -> Levels {
    todo!()
}
