#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Rect {
        Rect {
            left,
            top,
            right,
            bottom,
        }
    }

    pub fn size(self) -> (u32, u32) {
        let w = self.right.saturating_sub(self.left).max(0) as u32;
        let h = self.bottom.saturating_sub(self.top).max(0) as u32;
        (w, h)
    }
}

fn area_u64(r: Rect) -> u64 {
    if r.right <= r.left || r.bottom <= r.top {
        return 0;
    }
    let w = i64::from(r.right) - i64::from(r.left);
    let h = i64::from(r.bottom) - i64::from(r.top);
    (w as u64) * (h as u64)
}

#[allow(dead_code)] // Used by background loop in Task 6.
pub fn visible_fraction(area: Rect, covers: &[Rect]) -> f64 {
    let total = area_u64(area);
    if total == 0 {
        return 0.0;
    }

    let mut visible = vec![area];
    let mut next = Vec::new();

    for &cover in covers {
        if cover.right <= cover.left || cover.bottom <= cover.top {
            continue;
        }
        if cover.right <= area.left
            || cover.left >= area.right
            || cover.bottom <= area.top
            || cover.top >= area.bottom
        {
            continue;
        }

        next.clear();
        for piece in visible.drain(..) {
            let il = piece.left.max(cover.left);
            let it = piece.top.max(cover.top);
            let ir = piece.right.min(cover.right);
            let ib = piece.bottom.min(cover.bottom);
            if il >= ir || it >= ib {
                next.push(piece);
                continue;
            }
            if piece.top < it {
                next.push(Rect::new(piece.left, piece.top, piece.right, it));
            }
            if ib < piece.bottom {
                next.push(Rect::new(piece.left, ib, piece.right, piece.bottom));
            }
            if piece.left < il {
                next.push(Rect::new(piece.left, it, il, ib));
            }
            if ir < piece.right {
                next.push(Rect::new(ir, it, piece.right, ib));
            }
        }
        std::mem::swap(&mut visible, &mut next);
        if visible.is_empty() {
            return 0.0;
        }
    }

    let remaining: u64 = visible.into_iter().map(area_u64).sum();
    remaining as f64 / total as f64
}

#[allow(dead_code)] // Used by background loop in Task 6.
pub fn is_covered(work_area: Rect, covers: &[Rect]) -> bool {
    visible_fraction(work_area, covers) < 0.01
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORK: Rect = Rect::new(0, 0, 1920, 1032);

    #[test]
    fn bare_desktop_is_fully_visible() {
        assert_eq!(visible_fraction(WORK, &[]), 1.0);
    }

    #[test]
    fn maximized_window_covers() {
        assert!(is_covered(WORK, &[Rect::new(-8, -8, 1928, 1040)]));
    }

    #[test]
    fn two_snapped_halves_cover() {
        assert!(is_covered(
            WORK,
            &[Rect::new(0, 0, 960, 1032), Rect::new(960, 0, 1920, 1032)]
        ));
    }

    #[test]
    fn overlap_is_not_counted_twice() {
        let half = Rect::new(0, 0, 960, 1032);
        assert_eq!(visible_fraction(WORK, &[half, half]), 0.5);
    }

    #[test]
    fn window_on_another_monitor_does_not_count() {
        assert_eq!(visible_fraction(WORK, &[Rect::new(-1920, 0, 0, 1200)]), 1.0);
    }

    #[test]
    fn less_than_one_percent_left_is_covered() {
        assert!(is_covered(WORK, &[Rect::new(0, 0, 1920, 1022)])); // 10 / 1032 = 0.97 %
        assert!(!is_covered(WORK, &[Rect::new(0, 0, 1920, 1021)])); // 11 / 1032 = 1.07 %
    }

    #[test]
    fn monitor_left_of_the_main_one_works() {
        let work = Rect::new(-1920, 0, 0, 1152);
        assert!(is_covered(work, &[work]));
    }
}
