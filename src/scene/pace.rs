//! Watches how hard the graphics card works, and says when to draw fewer pixels or pictures.

use crate::look::Look;
use std::time::Duration;

/// How long it has to be too much before something changes.
const PATIENCE: Duration = Duration::from_secs(5);

/// Per cent of the display's size, from the best to the worst.
const SIZES: [u32; 3] = [100, 75, 50];

/// No wallpaper gets slower than one picture in this time, whatever its limit says.
const SLOWEST: Duration = Duration::from_secs(1);

pub struct Pace {
    auto: bool,
    /// The most of the card's time in per cent, or 0 for all of it.
    share: u32,
    size: usize,
    /// How long every picture has taken too long.
    slow: Duration,
    /// How long the card needs for one picture, over about the last second.
    cost: Option<Duration>,
    /// How many times that Windows counts for it.
    more: f64,
}

impl Pace {
    pub fn new(look: Look) -> Pace {
        Pace {
            auto: look.auto,
            share: look.share,
            size: 0,
            slow: Duration::ZERO,
            cost: None,
            more: 1.,
        }
    }

    /// How long it is from one picture to the next, so that the card gets no more to do than it may.
    pub fn between(&self, usual: Duration) -> Duration {
        match (self.share, self.cost) {
            (1.., Some(cost)) => {
                usual.max((cost.mul_f64(self.more) * 100 / self.share).min(SLOWEST))
            }
            _ => usual,
        }
    }

    /// Windows counted that the card worked on this for so many per cent of the last seconds. That is
    /// what people see in Task Manager, so it is the number that has to stay within the limit.
    pub fn busy(&mut self, percent: f64, usual: Duration) {
        if let Some(cost) = self.cost.filter(|c| !c.is_zero() && percent > 0.) {
            let told = cost.as_secs_f64() / self.between(usual).as_secs_f64() * 100.;
            self.more = (percent / told).clamp(0.25, 4.);
        }
    }

    /// Tells how long the card drew one picture and how long it usually has for it. Gives the new size
    /// when it is time to go down. It never goes up again by itself, that would go back and forth.
    pub fn drawn(&mut self, card: Duration, between: Duration) -> Option<u32> {
        let new = self.between(between).as_secs_f64().clamp(0.05, 1.);
        self.cost = Some(
            self.cost
                .map_or(card, |old| old.mul_f64(1. - new) + card.mul_f64(new)),
        );
        // Fewer pixels come before fewer pictures.
        let most = match self.share {
            1..33 => self.share,
            _ => 33,
        };
        if !self.auto || card * 100 <= between * most {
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

    fn pace(auto: bool, share: u32) -> Pace {
        Pace::new(Look {
            auto,
            share,
            ..Look::default()
        })
    }

    #[test]
    fn a_limit_makes_room_between_the_pictures() {
        let ms = Duration::from_millis;
        let mut p = pace(false, 20);
        assert_eq!(p.between(ms(33)), ms(33));
        p.drawn(ms(10), ms(33));
        assert_eq!(p.between(ms(33)), ms(50));
        // One slow picture hardly counts, but when they stay slow, the rate follows within seconds.
        p.drawn(ms(40), ms(33));
        assert!(p.between(ms(33)) < ms(60));
        seconds(&mut p, 50, 40);
        assert!(p.between(ms(33)) > ms(190));
        seconds(&mut p, 50, 2);
        assert_eq!(p.between(ms(33)), ms(33));
        p.drawn(ms(900), ms(33));
        seconds(&mut p, 50, 900);
        assert_eq!(p.between(ms(33)), SLOWEST);

        let mut free = pace(false, 0);
        free.drawn(ms(900), ms(33));
        assert_eq!(free.between(ms(33)), ms(33));
    }

    #[test]
    fn what_windows_counts_has_the_last_word() {
        let ms = Duration::from_millis;
        let near = |p: &Pace, want| p.between(ms(33)).abs_diff(ms(want)) < ms(1);
        let mut p = pace(false, 20);
        p.busy(90., ms(33));
        p.drawn(ms(10), ms(33));
        assert!(near(&p, 50));
        // 28 % of 50 ms are 14 ms for each picture.
        p.busy(28., ms(33));
        assert!(near(&p, 70));
        p.busy(20., ms(33));
        assert!(near(&p, 70));
        p.busy(0., ms(33));
        assert!(near(&p, 70));
        p.busy(10., ms(33));
        assert!(near(&p, 35));
    }

    #[test]
    fn goes_down_sooner_when_it_may_take_less() {
        assert_eq!(seconds(&mut pace(true, 20), 50, 25), [75]);
        assert!(seconds(&mut pace(true, 0), 200, 25).is_empty());
        assert!(seconds(&mut pace(true, 75), 200, 25).is_empty());
    }

    #[test]
    fn goes_down_after_five_bad_seconds() {
        let mut p = pace(true, 0);
        assert!(seconds(&mut p, 49, 40).is_empty());
        assert!(seconds(&mut p, 1, 30).is_empty());
        assert!(seconds(&mut p, 49, 40).is_empty());
        assert_eq!(seconds(&mut p, 1, 40), [75]);
        assert_eq!(seconds(&mut p, 50, 40), [50]);
        assert!(seconds(&mut p, 200, 40).is_empty());
        assert!(seconds(&mut pace(false, 0), 200, 90).is_empty());
    }
}
