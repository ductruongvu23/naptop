//! What one picture of a wallpaper needs, worked out before anything is drawn.
//!
//! Every result has a name made of all that goes into it: the same name means the same picture. That
//! is how work is found that was done for an earlier picture and does not have to be done again.

use super::gpu::{Draw, Gpu, Target, hash};
use super::math::Pixels;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use windows::Win32::Graphics::Direct3D11::ID3D11ShaderResourceView;
use windows_core::{Interface, Result};

enum What {
    Clear([f32; 4]),
    Copy(Rc<Target>),
    Draw(Draw),
}

struct Step {
    what: What,
    to: Rc<Target>,
    cut: Option<Pixels>,
    name: u64,
}

#[derive(Default)]
pub struct Plan {
    steps: Vec<Step>,
    /// What the pictures will hold after the steps so far, where that differs from `held`.
    planned: HashMap<usize, u64>,
    /// What they hold now.
    held: HashMap<usize, u64>,
    news: u64,
}

/// The name of a picture that one draw made.
pub fn fresh(draw: u64, cut: Option<Pixels>, to: &Target) -> u64 {
    hash((draw, cut, to.w, to.h))
}

fn key(view: &ID3D11ShaderResourceView) -> usize {
    view.as_raw() as usize
}

impl Plan {
    /// The name of what a picture holds after the steps so far.
    pub fn seen(&self, view: &ID3D11ShaderResourceView) -> u64 {
        let planned = self.planned.get(&key(view)).copied();
        planned.unwrap_or_else(|| self.held(view))
    }

    fn held(&self, view: &ID3D11ShaderResourceView) -> u64 {
        // A picture that nothing draws on never changes, so its address will do.
        let k = key(view);
        self.held.get(&k).copied().unwrap_or(k as u64)
    }

    /// The same before a certain step.
    pub fn before(&self, view: &ID3D11ShaderResourceView, step: usize) -> u64 {
        let k = key(view);
        let steps = &self.steps[..step.min(self.steps.len())];
        let last = steps.iter().rev().find(|s| key(&s.to.view) == k);
        last.map_or_else(|| self.held(view), |s| s.name)
    }

    /// A picture was made or changed outside of the plan. New ones may get the address of an old one.
    pub fn renew(&mut self, view: &ID3D11ShaderResourceView) {
        self.news += 1;
        self.held.insert(key(view), hash(("new", self.news)));
    }

    /// Number of steps so far.
    pub fn len(&self) -> usize {
        self.steps.len()
    }

    fn push(&mut self, what: What, to: &Rc<Target>, cut: Option<Pixels>, name: u64) {
        self.planned.insert(key(&to.view), name);
        self.steps.push(Step {
            what,
            to: to.clone(),
            cut,
            name,
        });
    }

    pub fn clear(&mut self, to: &Rc<Target>, color: [f32; 4]) {
        let name = hash(("clear", color.map(f32::to_bits)));
        self.push(What::Clear(color), to, None, name);
    }

    /// Makes a new picture. What was outside of `cut` does not matter any more.
    pub fn draw(&mut self, d: Draw, to: &Rc<Target>, cut: Option<Pixels>) {
        let name = fresh(d.name, cut, to);
        self.push(What::Draw(d), to, cut, name);
    }

    /// Draws over what is there.
    pub fn paint(&mut self, d: Draw, to: &Rc<Target>, cut: Option<Pixels>) {
        let name = hash((d.name, cut, to.w, to.h, self.seen(&to.view)));
        self.push(What::Draw(d), to, cut, name);
    }

    /// Copies pixels to the same place, unless they are there. `enough`: what lies outside of `cut`
    /// is right already.
    pub fn copy(&mut self, from: &Rc<Target>, to: &Rc<Target>, cut: Option<Pixels>, enough: bool) {
        let name = self.seen(&from.view);
        let name = match cut {
            Some(c) if !enough => hash((name, c)),
            _ => name,
        };
        if !enough && self.seen(&to.view) == name {
            return;
        }
        self.push(What::Copy(from.clone()), to, cut, name);
    }

    /// Takes out steps whose result is there already, but not those that fill `needed`.
    pub fn forget(&mut self, range: Range<usize>, needed: Option<&Target>) {
        let needed = needed.map(|t| key(&t.view));
        let mut dropped = Vec::new();
        let mut i = 0;
        self.steps.retain(|s| {
            let keep = !range.contains(&i) || Some(key(&s.to.view)) == needed;
            i += 1;
            if !keep {
                dropped.push(s.to.view.clone());
            }
            keep
        });
        for view in dropped {
            let name = self.before(&view, self.steps.len());
            self.planned.insert(key(&view), name);
        }
    }

    /// Does all steps.
    pub fn run(&mut self, gpu: &Gpu) -> Result<()> {
        self.planned.clear();
        for s in std::mem::take(&mut self.steps) {
            match &s.what {
                What::Clear(color) => gpu.clear(&s.to, *color),
                What::Copy(from) => gpu.copy(from, &s.to, s.cut)?,
                What::Draw(d) => gpu.draw(d, &s.to, s.cut)?,
            }
            self.held.insert(key(&s.to.view), s.name);
        }
        Ok(())
    }

    /// Does none of them.
    pub fn drop_all(&mut self) {
        self.planned.clear();
        self.steps.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::super::gpu::Card;
    use super::*;
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R8G8B8A8_UNORM;

    #[test]
    fn knows_what_is_there() {
        let gpu = Gpu::new(Card::Software).unwrap();
        let [a, b, c] = [0; 3].map(|_| {
            let format = DXGI_FORMAT_R8G8B8A8_UNORM;
            Rc::new(gpu.target(4, 4, 1, format).unwrap())
        });
        let mut p = Plan::default();
        p.clear(&a, [1., 0., 0., 1.]);
        p.copy(&a, &b, None, false);
        assert_eq!((p.seen(&a.view), p.len()), (p.seen(&b.view), 2));
        assert_ne!(p.before(&b.view, 1), p.seen(&b.view));
        p.run(&gpu).unwrap();
        assert_eq!(gpu.read(&b.texture).unwrap()[..4], [0, 0, 255, 255]);

        // The same again: the second picture is there already, the first one is not.
        p.clear(&a, [0., 1., 0., 1.]);
        let red = p.before(&b.view, 0);
        let from = p.len();
        p.clear(&c, [1., 0., 0., 1.]);
        p.copy(&c, &b, None, false);
        assert_eq!(p.seen(&b.view), red);
        p.forget(from..p.len(), Some(&a));
        assert_eq!((p.len(), p.seen(&b.view)), (1, red));
        p.run(&gpu).unwrap();
        assert_eq!(gpu.read(&a.texture).unwrap()[..4], [0, 255, 0, 255]);
        assert_eq!(gpu.read(&b.texture).unwrap()[..4], [0, 0, 255, 255]);

        let old = p.seen(&b.view);
        p.renew(&b.view);
        assert_ne!(p.seen(&b.view), old);
    }
}
