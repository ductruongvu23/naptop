//! Pictures cut into triangles that hang on bones.

use super::bytes::Reader;
use super::gpu::Vertex;
use super::math::{IDENTITY, Matrix, inverse, multiply, placed};
use super::value::{list, number, yes};
use serde_json::Value;

/// These numbers stand before the points and say how much each one brings along.
const FULL: u32 = 0x0180_000f;
const SHORT: u32 = 0x0180_0009;

struct Point {
    at: [f32; 3],
    uv: [f32; 2],
    bones: [usize; 4],
    weights: [f32; 4],
}

struct Bone {
    parent: Option<usize>,
    rest: Matrix,
    /// From the resting picture to the bone.
    back: Matrix,
}

/// Place, angles and scale of a bone.
type Pose = [f32; 9];

struct Move {
    id: i64,
    mode: Vec<u8>,
    fps: f32,
    length: f32,
    /// The frames of each bone.
    bones: Vec<Vec<Pose>>,
}

pub struct Puppet {
    points: Vec<Point>,
    /// Three points for each triangle.
    pub order: Vec<u32>,
    bones: Vec<Bone>,
    moves: Vec<Move>,
}

/// Goes behind a mark such as `MDLS0002`, which ends with a zero.
fn section(r: &mut Reader, name: &[u8]) -> Option<()> {
    r.find(name)?;
    r.take(5)?;
    r.u32()?;
    Some(())
}

impl Move {
    fn read(r: &mut Reader) -> Option<Move> {
        let mut id = 0;
        while id == 0 {
            id = r.u32()?;
        }
        r.u32()?;
        if r.word()?.is_empty() {
            r.word()?;
        }
        let mode = r.word()?.to_vec();
        let (fps, length) = (r.f32()?, r.u32()? as f32);
        r.u32()?;
        let mut bones = Vec::new();
        for _ in 0..r.u32()? {
            r.u32()?;
            let count = r.u32()? as usize / size_of::<Pose>();
            let frames = (0..count).map(|_| r.floats()).collect::<Option<_>>();
            bones.push(frames?);
        }
        Some(Move {
            id: id.into(),
            mode,
            fps,
            length,
            bones,
        })
    }

    fn pose(&self, bone: usize, time: f32) -> Option<Pose> {
        let frames = self.bones.get(bone).filter(|f| !f.is_empty())?;
        let (at, whole) = (time * self.fps, self.length.max(1.));
        let at = match &self.mode[..] {
            b"single" => at.clamp(0., whole),
            b"mirror" => whole - (at.rem_euclid(whole * 2.) - whole).abs(),
            _ => at.rem_euclid(whole),
        };
        let frame = |i: usize| &frames[i.min(frames.len() - 1)];
        Some(mix(frame(at as usize), frame(at as usize + 1), at.fract()))
    }
}

fn mix(a: &Pose, b: &Pose, t: f32) -> Pose {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

impl Puppet {
    pub fn read(bytes: &[u8]) -> Option<Puppet> {
        let mut r = Reader::new(bytes);
        let full = r.find(&FULL.to_le_bytes()).is_some();
        if !full {
            r.go_to(16);
            r.find(&SHORT.to_le_bytes())?;
        }
        let mut points = Vec::new();
        for _ in 0..r.u32()? / if full { 80 } else { 52 } {
            let at = r.floats()?;
            if full {
                r.take(28)?;
            }
            let mut bones = [0; 4];
            for b in &mut bones {
                *b = r.u32()? as usize;
            }
            points.push(Point {
                at,
                bones,
                weights: r.floats()?,
                uv: r.floats()?,
            });
        }
        let mut order = Vec::new();
        for _ in 0..r.u32()? / 6 {
            let three = [r.u16()?, r.u16()?, r.u16()?];
            if three.iter().all(|&i| usize::from(i) < points.len()) {
                order.extend(three.map(u32::from));
            }
        }
        section(&mut r, b"MDLS")?;
        let count = r.u16()?;
        r.u16()?;
        let (mut bones, mut world) = (Vec::new(), Vec::<Matrix>::new());
        for _ in 0..count {
            r.word()?;
            r.u32()?;
            let parent = Some(r.u32()? as usize).filter(|&p| p < world.len());
            if r.u32()? != 64 {
                return None;
            }
            let mut rest = IDENTITY;
            for row in &mut rest {
                *row = r.floats()?;
            }
            r.word()?;
            let whole = parent.map_or(rest, |p| multiply(&rest, &world[p]));
            bones.push(Bone {
                parent,
                rest,
                back: inverse(&whole),
            });
            world.push(whole);
        }
        let mut moves = Vec::new();
        // Without them the picture just stands still.
        if section(&mut r, b"MDLA").is_some() {
            for _ in 0..r.u32().unwrap_or(0) {
                let Some(m) = Move::read(&mut r) else { break };
                moves.push(m);
            }
        }
        Some(Puppet {
            points,
            order,
            bones,
            moves,
        })
    }

    /// The points at a moment. `layers` are the movements that the wallpaper turned on, one on top of
    /// the other.
    pub fn pose(&self, layers: &Value, time: f32) -> Vec<Vertex> {
        let on: Vec<_> = list(layers)
            .iter()
            .filter(|l| yes(&l["visible"]))
            .filter_map(|l| {
                let id = l["animation"].as_i64()?;
                let m = self.moves.iter().find(|m| m.id == id)?;
                let share = number(&l["blend"], 1.).clamp(0., 1.);
                Some((m, number(&l["rate"], 1.), share, l["additive"] == true))
            })
            .collect();
        let mut world: Vec<Matrix> = Vec::with_capacity(self.bones.len());
        for (i, bone) in self.bones.iter().enumerate() {
            let mut pose: Option<Pose> = None;
            for (m, rate, share, more) in &on {
                let Some(new) = m.pose(i, time * rate) else {
                    continue;
                };
                pose = Some(match pose {
                    None => new,
                    Some(old) if *more => {
                        let first = m.bones[i][0];
                        std::array::from_fn(|k| old[k] + (new[k] - first[k]) * share)
                    }
                    Some(old) => mix(&old, &new, *share),
                });
            }
            let own = pose.map_or(bone.rest, |p| {
                placed([p[0], p[1], p[2]], [p[3], p[4], p[5]], [p[6], p[7], p[8]])
            });
            world.push(bone.parent.map_or(own, |p| multiply(&own, &world[p])));
        }
        // Only what gives x and y, in the order in which it is added up: there can be 20,000 points.
        let skin: Vec<[[f32; 4]; 2]> = world
            .iter()
            .zip(&self.bones)
            .map(|(now, bone)| {
                let m = multiply(&bone.back, now);
                [0, 1].map(|j| m.map(|row| row[j]))
            })
            .collect();
        let place = |p: &Point| {
            let mut own = [[0.; 4]; 2];
            for (&b, &w) in p.bones.iter().zip(&p.weights) {
                let Some(m) = skin.get(b).filter(|_| w != 0.) else {
                    continue;
                };
                for j in 0..2 {
                    for i in 0..4 {
                        own[j][i] += w * m[j][i];
                    }
                }
            }
            let [x, y, z] = p.at;
            let [x, y] = own.map(|m| x * m[0] + y * m[1] + z * m[2] + m[3]);
            Vertex {
                at: [x, y, 0., 1.],
                uv: [p.uv[0], p.uv[1], 0., 1.],
                color: [1.; 4],
                ..Default::default()
            }
        };
        self.points.iter().map(place).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::f32::consts::FRAC_PI_2;

    /// Two bones, the second one 10 to the right of the first. One point hangs on it, 5 further.
    fn file() -> Vec<u8> {
        let mut b = b"MDLV0013\0".to_vec();
        let words = |b: &mut Vec<u8>, x: &[u32]| b.extend(x.iter().flat_map(|x| x.to_le_bytes()));
        let floats = |b: &mut Vec<u8>, x: &[f32]| b.extend(x.iter().flat_map(|x| x.to_le_bytes()));
        words(&mut b, &[0, 0, SHORT, 52 * 3]);
        for x in [15., 10., 0.] {
            floats(&mut b, &[x, 0., 0.]);
            words(&mut b, &[1, 0, 0, 0]);
            floats(&mut b, &[1., 0., 0., 0., 0.25, 0.75]);
        }
        words(&mut b, &[12]);
        b.extend([0u16, 1, 2, 0, 1, 9].iter().flat_map(|x| x.to_le_bytes()));
        b.extend(b"MDLS0002\0");
        words(&mut b, &[0, 2]);
        for (parent, x) in [(u32::MAX, 0.), (0, 10.)] {
            b.extend(b"bone\0");
            words(&mut b, &[0, parent, 64]);
            let mut m = IDENTITY;
            m[3][0] = x;
            floats(&mut b, m.as_flattened());
            b.push(0);
        }
        b.extend(b"MDLA0002\0");
        words(&mut b, &[0, 1, 7, 0]);
        b.extend(b"turn\0loop\0");
        floats(&mut b, &[10.]);
        words(&mut b, &[10, 0, 2]);
        for (x, turn) in [(0., 0.), (10., FRAC_PI_2)] {
            words(&mut b, &[0, 72]);
            for z in [0., turn] {
                floats(&mut b, &[x, 0., 0., 0., 0., z, 1., 1., 1.]);
            }
        }
        b
    }

    #[test]
    fn a_bone_takes_its_points_along() {
        let p = Puppet::read(&file()).unwrap();
        assert_eq!(p.order, [0, 1, 2]);
        let still = p.pose(&Value::Null, 3.);
        assert_eq!((still[0].at, still[0].uv[1]), ([15., 0., 0., 1.], 0.75));
        let layers = json!([{ "animation": 7, "rate": 1.0 }, { "animation": 8 }]);
        let turned = p.pose(&layers, 0.1)[0].at;
        assert!(
            (turned[0] - 10.).abs() < 1e-4 && (turned[1] - 5.).abs() < 1e-4,
            "{turned:?}"
        );
        let half = p.pose(&layers, 0.05)[0].at;
        assert!(
            (half[1] - 5. * (FRAC_PI_2 / 2.).sin()).abs() < 1e-4,
            "{half:?}"
        );
    }

    #[test]
    fn a_short_file_is_no_puppet() {
        let b = file();
        let bones = b.windows(4).position(|w| w == b"MDLA").unwrap();
        for n in (0..bones - 1).step_by(5) {
            assert!(Puppet::read(&b[..n]).is_none(), "{n}");
        }
        assert!(Puppet::read(&b[..bones + 60]).unwrap().moves.is_empty());
    }
}
