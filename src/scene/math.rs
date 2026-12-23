//! Matrices and boxes. Points are rows, so `multiply(a, b)` applies `a` first.

pub type Matrix = [[f32; 4]; 4];
/// Left, top, right and bottom as parts of a picture, 0 to 1.
pub type Part = [f32; 4];
/// The same in pixels.
pub type Pixels = [i32; 4];

pub const ALL: Part = [0., 0., 1., 1.];
pub const NOTHING: Part = [0.; 4];

pub const IDENTITY: Matrix = [
    [1., 0., 0., 0.],
    [0., 1., 0., 0.],
    [0., 0., 1., 0.],
    [0., 0., 0., 1.],
];

pub fn multiply(a: &Matrix, b: &Matrix) -> Matrix {
    let mut r = [[0.; 4]; 4];
    for (i, row) in r.iter_mut().enumerate() {
        for (j, x) in row.iter_mut().enumerate() {
            *x = (0..4).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    r
}

pub fn scaled(x: f32, y: f32, z: f32) -> Matrix {
    let mut m = IDENTITY;
    (m[0][0], m[1][1], m[2][2]) = (x, y, z);
    m
}

pub fn moved(x: f32, y: f32, z: f32) -> Matrix {
    let mut m = IDENTITY;
    m[3] = [x, y, z, 1.];
    m
}

/// Scales, turns around x, y and z, then moves.
pub fn placed(at: [f32; 3], angles: [f32; 3], scale: [f32; 3]) -> Matrix {
    let ((sx, cx), (sy, cy), (sz, cz)) = (
        angles[0].sin_cos(),
        angles[1].sin_cos(),
        angles[2].sin_cos(),
    );
    let around = |a: [f32; 3], b: [f32; 3], c: [f32; 3]| -> Matrix {
        [
            [a[0], a[1], a[2], 0.],
            [b[0], b[1], b[2], 0.],
            [c[0], c[1], c[2], 0.],
            [0., 0., 0., 1.],
        ]
    };
    let mut m = scaled(scale[0], scale[1], scale[2]);
    m = multiply(&m, &around([1., 0., 0.], [0., cx, sx], [0., -sx, cx]));
    m = multiply(&m, &around([cy, 0., -sy], [0., 1., 0.], [sy, 0., cy]));
    m = multiply(&m, &around([cz, sz, 0.], [-sz, cz, 0.], [0., 0., 1.]));
    m[3] = [at[0], at[1], at[2], 1.];
    m
}

/// Where a point of the plane lands.
pub fn apply(m: &Matrix, x: f32, y: f32) -> [f32; 2] {
    [
        x * m[0][0] + y * m[1][0] + m[3][0],
        x * m[0][1] + y * m[1][1] + m[3][1],
    ]
}

/// Where any point lands, not yet divided by the last number.
pub fn land(m: &Matrix, at: [f32; 3]) -> [f32; 4] {
    [0, 1, 2, 3].map(|j| (0..3).map(|k| at[k] * m[k][j]).sum::<f32>() + m[3][j])
}

/// Turns and stretches a way without moving it.
pub fn turn(m: &Matrix, way: [f32; 3]) -> [f32; 3] {
    [0, 1, 2].map(|j| (0..3).map(|k| way[k] * m[k][j]).sum())
}

/// How much a matrix stretches the x and the y axis.
pub fn stretch(m: &Matrix) -> [f32; 2] {
    [m[0][0].hypot(m[0][1]), m[1][0].hypot(m[1][1])]
}

/// The way back from where `apply` leads. None when it squeezes everything into a line.
pub fn back(m: &Matrix) -> Option<Matrix> {
    let mut plane = IDENTITY;
    for (row, from) in [0, 1, 3].map(|i| (i, m[i])) {
        plane[row][..2].copy_from_slice(&from[..2]);
    }
    let size = plane[0][0] * plane[1][1] - plane[0][1] * plane[1][0];
    (size.abs() > 1e-20).then(|| inverse(&plane))
}

/// The identity when there is no inverse.
pub fn inverse(m: &Matrix) -> Matrix {
    let (mut a, mut r) = (*m, IDENTITY);
    for i in 0..4 {
        let pivot = (i..4)
            .max_by(|&x, &y| a[x][i].abs().total_cmp(&a[y][i].abs()))
            .unwrap_or(i);
        if a[pivot][i].abs() < 1e-12 {
            return IDENTITY;
        }
        a.swap(i, pivot);
        r.swap(i, pivot);
        let d = a[i][i];
        for j in 0..4 {
            a[i][j] /= d;
            r[i][j] /= d;
        }
        let (row, other) = (a[i], r[i]);
        for k in (0..4).filter(|&k| k != i) {
            let f = a[k][i];
            for j in 0..4 {
                a[k][j] -= f * row[j];
                r[k][j] -= f * other[j];
            }
        }
    }
    r
}

pub fn is_empty(b: Part) -> bool {
    b[2] <= b[0] || b[3] <= b[1]
}

pub fn area(b: Part) -> f32 {
    if is_empty(b) {
        0.
    } else {
        (b[2] - b[0]) * (b[3] - b[1])
    }
}

pub fn meet(a: Part, b: Part) -> Part {
    [
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ]
}

pub fn join(a: Part, b: Part) -> Part {
    if is_empty(a) {
        b
    } else if is_empty(b) {
        a
    } else {
        [
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].max(b[2]),
            a[3].max(b[3]),
        ]
    }
}

/// Larger by `reach` on every side, or everything when nobody knows how far.
pub fn grow(b: Part, reach: Option<f32>) -> Part {
    match reach {
        Some(r) => meet([b[0] - r, b[1] - r, b[2] + r, b[3] + r], ALL),
        None => ALL,
    }
}

/// The pixels of a part, with one pixel to spare. None for the whole picture.
pub fn pixels(b: Part, w: u32, h: u32) -> Option<Pixels> {
    if b == ALL {
        return None;
    }
    let (fw, fh, w, h) = (w as f32, h as f32, w as i32, h as i32);
    let r = [
        ((b[0] * fw).floor() as i32 - 1).max(0),
        ((b[1] * fh).floor() as i32 - 1).max(0),
        ((b[2] * fw).ceil() as i32 + 1).min(w),
        ((b[3] * fh).ceil() as i32 + 1).min(h),
    ];
    (r != [0, 0, w, h]).then_some(r)
}

pub fn no_pixels(r: Pixels) -> bool {
    r[2] <= r[0] || r[3] <= r[1]
}

/// The smallest box around some points.
#[derive(Clone, Copy)]
pub struct Around([f32; 4]);

impl Around {
    pub fn nothing() -> Around {
        Around([f32::MAX, f32::MAX, f32::MIN, f32::MIN])
    }

    /// Takes in a point and `r` around it.
    pub fn add(&mut self, x: f32, y: f32, r: f32) {
        let b = &mut self.0;
        *b = [
            b[0].min(x - r),
            b[1].min(y - r),
            b[2].max(x + r),
            b[3].max(y + r),
        ];
    }

    pub fn part(self) -> Part {
        self.0
    }

    /// The pixels it touches on a screen of this size.
    pub fn on_screen(self, w: u32, h: u32) -> Pixels {
        let b = self.0;
        [
            (b[0].floor() as i32).saturating_sub(1).max(0),
            (b[1].floor() as i32).saturating_sub(1).max(0),
            (b[2].ceil() as i32).saturating_add(1).min(w as i32),
            (b[3].ceil() as i32).saturating_add(1).min(h as i32),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn scale_turn_move_in_this_order() {
        let quarter = std::f32::consts::FRAC_PI_2;
        let m = placed([10., 20., 0.], [0., 0., quarter], [2., 3., 1.]);
        let p = apply(&m, 1., 0.);
        assert!(near(p[0], 10.) && near(p[1], 22.), "{p:?}");
        let p = apply(&m, 0., 1.);
        assert!(near(p[0], 7.) && near(p[1], 20.), "{p:?}");
        let s = stretch(&m);
        assert!(near(s[0], 2.) && near(s[1], 3.));
        let same = multiply(&m, &inverse(&m));
        assert!(
            same.iter()
                .flatten()
                .zip(IDENTITY.iter().flatten())
                .all(|(a, b)| near(*a, *b))
        );
        assert_eq!(inverse(&[[0.; 4]; 4]), IDENTITY);
        // A layer that is tilted away from the screen.
        let m = placed([5., 6., 7.], [0.4, 0.3, 0.2], [2.; 3]);
        let there = apply(&m, 3., -4.);
        let p = apply(&back(&m).unwrap(), there[0], there[1]);
        assert!(near(p[0], 3.) && near(p[1], -4.), "{p:?}");
        assert!(back(&scaled(1., 0., 1.)).is_none());
    }

    #[test]
    fn boxes() {
        let (a, b) = ([0.1, 0.1, 0.5, 0.5], [0.4, 0.4, 0.9, 0.9]);
        assert_eq!(meet(a, b), [0.4, 0.4, 0.5, 0.5]);
        assert_eq!(join(a, b), [0.1, 0.1, 0.9, 0.9]);
        assert_eq!(join(NOTHING, b), b);
        assert!(is_empty(meet(a, [0.6, 0., 1., 1.])));
        assert_eq!(grow(a, None), ALL);
        assert_eq!(pixels(ALL, 100, 100), None);
        assert_eq!(pixels([0.5, 0.5, 1., 1.], 100, 50), Some([49, 24, 100, 50]));
        assert!(no_pixels(Around::nothing().on_screen(100, 100)));
    }
}
