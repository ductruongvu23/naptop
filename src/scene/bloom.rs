//! The glow around the bright parts of a scene.

use super::compose::{Found, Sight, Use, Wish};
use super::engine::Scene;
use super::gpu::{Blend, Draw, Target};
use super::layer::{Material, Name};
use std::rc::Rc;

/// The shaders for it.
pub struct Glow {
    bright: Material,
    down: Material,
    across: Material,
    soft: Material,
    join: Material,
}

impl Default for Glow {
    fn default() -> Glow {
        let new = |name| Material::new(name, Blend::Off);
        Glow {
            bright: new("downsample_quarter_bloom"),
            down: new("downsample_eighth_blur_v"),
            across: new("blur_h_bloom"),
            soft: new("hdr_downsample"),
            join: new("combine_hdr"),
        }
    }
}

type More<'a> = &'a dyn Fn(&str) -> Option<Vec<f32>>;

impl Scene {
    /// A draw that covers all of a picture and reads one or two others.
    fn over(
        &self,
        material: &Material,
        extra: &[(&'static str, i64)],
        from: [Option<&Sight>; 2],
        blend: Blend,
        more: More,
    ) -> Option<Draw> {
        let find = |i: usize, _: Option<&Name>| match from.get(i).copied().flatten() {
            Some(s) => Found::Is(s.clone()),
            None => Found::Nothing,
        };
        self.draw(Wish {
            extra,
            blend,
            more,
            ..Wish::new(material, &find)
        })
    }

    /// Adds the glow to what is on the screen.
    pub fn glow(&self, screen: &Rc<Target>) -> Option<()> {
        let from = self.behind(None)?;
        let (w, h) = (screen.w, screen.h);
        let pixel = [1. / w as f32, 1. / h as f32];
        let part = |i, n: u32| self.target(Use::Glow(i), (w / n).max(1), (h / n).max(1), None);
        let (quarter, first, second) = (part(0, 4)?, part(1, 8)?, part(2, 8)?);
        let numbers = |key: &str| match key {
            "g_TexelSize" => Some(pixel.to_vec()),
            "g_BloomStrength" => Some(vec![self.about("bloomstrength", 2.)]),
            "g_BloomThreshold" => Some(vec![self.about("bloomthreshold", 0.65)]),
            "g_BloomTint" => Some(self.about_three("bloomtint", 1.).to_vec()),
            _ => None,
        };
        let g = &self.glow;
        let sight = |t: &Target| Sight::of(t, t.w as f32, t.h as f32);
        for (m, from, to) in [
            (&g.bright, from, &quarter),
            (&g.down, sight(&quarter), &first),
            (&g.across, sight(&first), &second),
        ] {
            let d = self.over(m, &[], [Some(&from), None], Blend::Off, &numbers)?;
            self.plan().draw(d, to, None);
        }
        let last = sight(&second);
        let d = self.over(
            &self.copying,
            &[],
            [Some(&last), None],
            Blend::Add,
            &numbers,
        )?;
        self.plan().paint(d, screen, None);
        Some(())
    }

    /// The same for colours that are brighter than white. Draws the finished picture on `to`.
    pub fn deep_glow(&self, to: &Rc<Target>) -> Option<()> {
        let screen = self.behind(None)?;
        let threshold = self.about("bloomhdrthreshold", 1.);
        let knee = threshold * self.about("bloomhdrfeather", 0.1);
        let numbers = |step: [f32; 2], key: &str| match key {
            "g_RenderVar0" => Some(vec![-step[0], -step[1], step[0], step[1]]),
            "g_BloomStrength" => Some(vec![self.about("bloomhdrstrength", 2.)]),
            "g_BloomBlendParams" => {
                let bend = 0.25 / (knee + 1e-5);
                Some(vec![threshold, threshold - knee, knee * 2., bend])
            }
            "g_BloomTint" => Some(self.about_three("bloomtint", 1.).to_vec()),
            "g_BloomScatter" => Some(vec![self.about("bloomhdrscatter", 1.)]),
            "g_TexelSize" => Some(step.to_vec()),
            _ => None,
        };
        let rounds = self.about("bloomhdriterations", 8.).clamp(1., 12.) as usize;
        let sight = |t: &Target| Sight::of(t, t.w as f32, t.h as f32);
        let g = &self.glow;
        let mut steps: Vec<Rc<Target>> = Vec::new();
        for i in 0..rounds {
            let (w, h) = (to.w >> (i + 1), to.h >> (i + 1));
            if w < 2 || h < 2 {
                break;
            }
            let from = steps.last().map_or_else(|| screen.clone(), |t| sight(t));
            let step = [1. / from.size[0], 1. / from.size[1]];
            let extra: &[(&'static str, i64)] = if i == 0 { &[("BLOOM", 1)] } else { &[] };
            let more = |key: &str| numbers(step, key);
            let d = self.over(&g.soft, extra, [Some(&from), None], Blend::Off, &more)?;
            let t = self.target(Use::Glow(i), w, h, None)?;
            self.plan().draw(d, &t, None);
            steps.push(t);
        }
        for i in (1..steps.len()).rev() {
            let from = sight(&steps[i]);
            let more = |key: &str| numbers([0.5 / from.size[0], 0.5 / from.size[1]], key);
            let up = [("UPSAMPLE", 1)];
            let d = self.over(&g.soft, &up, [Some(&from), None], Blend::Add, &more)?;
            self.plan().paint(d, &steps[i - 1], None);
        }
        let all = sight(steps.first()?);
        let more = |key: &str| numbers([1. / to.w as f32, 1. / to.h as f32], key);
        let both = [Some(&screen), Some(&all)];
        let d = self.over(&g.join, &[("LINEAR", 1)], both, Blend::Off, &more)?;
        self.plan().draw(d, to, None);
        Some(())
    }
}
