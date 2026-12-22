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
