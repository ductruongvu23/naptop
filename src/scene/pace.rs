//! Watches how hard the graphics card works, and says when to draw fewer pixels.

use std::time::Duration;

/// How long it has to be too much before something changes.
const PATIENCE: Duration = Duration::from_secs(5);

/// Per cent of the display's size, from the best to the worst.
const SIZES: [u32; 3] = [100, 75, 50];

pub struct Pace {
    auto: bool,
    size: usize,
    /// How long every picture has taken too long.
    slow: Duration,
}

impl Pace {
    pub fn new(auto: bool) -> Pace {
        Pace {
            auto,
            size: 0,
            slow: Duration::ZERO,
        }
    }

    /// Tells how long the card drew one picture and how long it had for it. Gives the new size when it
    /// is time to go down. It never goes up again by itself, that would go back and forth.
    pub fn drawn(&mut self, card: Duration, between: Duration) -> Option<u32> {
        if !self.auto || card * 3 <= between {
            self.slow = Duration::ZERO;
            return None;
        }
        self.slow += between.max(card);
        if self.slow < PATIENCE || self.size + 1 == SIZES.len() {
            return None;
        }
        self.slow = Duration::ZERO;
        self.size += 1;
        Some(SIZES[self.size])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seconds(p: &mut Pace, tenths: u32, card: u64) -> Vec<u32> {
        (0..tenths)
            .filter_map(|_| p.drawn(Duration::from_millis(card), Duration::from_millis(100)))
            .collect()
    }

    #[test]
    fn goes_down_after_five_bad_seconds() {
        let mut p = Pace::new(true);
        assert!(seconds(&mut p, 49, 40).is_empty());
        assert!(seconds(&mut p, 1, 30).is_empty());
        assert!(seconds(&mut p, 49, 40).is_empty());
        assert_eq!(seconds(&mut p, 1, 40), [75]);
        assert_eq!(seconds(&mut p, 50, 40), [50]);
        assert!(seconds(&mut p, 200, 40).is_empty());
        assert!(seconds(&mut Pace::new(false), 200, 90).is_empty());
    }
}
