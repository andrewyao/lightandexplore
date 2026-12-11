//! The models the baker makes itself rather than reads from a GLB, and the
//! textures it paints for them.

use engine::Material;
use glam::{Vec2, Vec3};

use super::{LAYER, Layers, Model, Result, Rgba, Vertex, snorm};

type Make = fn(&mut Layers) -> Result<Model>;

/// Every generated model, by the name `@NAME` gives it on the command line.
const GENERATED: [(&str, Make); 1] = [("grass", grass)];

pub(crate) fn find(name: &str) -> Option<Make> {
    GENERATED.iter().find(|(n, _)| *n == name).map(|&(_, make)| make)
}

/// SplitMix64: the same seed paints and grows the same bytes on every
/// machine.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }

    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.unit()
    }
}

/// A layer being painted: premultiplied linear colour and coverage, so
/// strokes laid over each other blend as paint does.
struct Canvas {
    texels: Vec<[f32; 4]>,
}

impl Canvas {
    fn new() -> Canvas {
        Canvas {
            texels: vec![[0.0; 4]; (LAYER * LAYER) as usize],
        }
    }

    /// One stroke along `path` (texels, y down), `width(t)` across at `t`
    /// of the way along, coloured `color(t, across)` where `across` runs
    /// from 0 on its spine to 1 at its edge.
    fn stroke(
        &mut self,
        path: impl Fn(f32) -> Vec2,
        width: impl Fn(f32) -> f32,
        color: impl Fn(f32, f32) -> [f32; 3],
    ) {
        let side = LAYER as i32;
        let length = (0..16)
            .map(|i| path(i as f32 / 16.0).distance(path((i + 1) as f32 / 16.0)))
            .sum::<f32>();
        let steps = (length * 2.0).ceil().max(2.0) as usize;
        // Each texel takes the stamp that covers it most, so the stroke's
        // own overlapping stamps don't build up.
        let mut cover: std::collections::BTreeMap<(i32, i32), (f32, [f32; 3])> = Default::default();
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let (c, r) = (path(t), width(t) / 2.0);
            let reach = r.ceil() as i32 + 1;
            for y in (c.y as i32 - reach).max(0)..=(c.y as i32 + reach).min(side - 1) {
                for x in (c.x as i32 - reach).max(0)..=(c.x as i32 + reach).min(side - 1) {
                    let d = Vec2::new(x as f32 + 0.5, y as f32 + 0.5).distance(c);
                    let k = (r - d + 0.5).clamp(0.0, 1.0);
                    let held = cover.entry((x, y)).or_insert((0.0, [0.0; 3]));
                    if k > held.0 {
                        *held = (k, color(t, (d / r.max(0.5)).min(1.0)));
                    }
                }
            }
        }
        for ((x, y), (k, rgb)) in cover {
            let texel = &mut self.texels[(y * side + x) as usize];
            for (c, v) in texel.iter_mut().zip([rgb[0], rgb[1], rgb[2], 1.0]) {
                *c = v * k + *c * (1.0 - k);
            }
        }
    }

    fn image(&self) -> Rgba {
        let pixels = self
            .texels
            .iter()
            .flat_map(|&[r, g, b, a]| {
                let w = a.max(1e-6);
                [
                    super::to_srgb(r / w),
                    super::to_srgb(g / w),
                    super::to_srgb(b / w),
                    (a.clamp(0.0, 1.0) * 255.0).round() as u8,
                ]
            })
            .collect();
        Rgba {
            width: LAYER,
            height: LAYER,
            pixels,
        }
    }
}

/// A grass card's blades, roots along the bottom edge and tips fanning up
/// and out. The colour is only each blade's light and shade: the shader
/// tints the roots the colour of the land they grow from and lightens
/// toward the tips.
fn paint_blades() -> Rgba {
    let mut rng = Rng(0x6a55);
    let mut canvas = Canvas::new();
    let side = LAYER as f32;
    const BLADES: usize = 44;
    for i in 0..BLADES {
        let root = Vec2::new(rng.range(0.2, 0.8) * side, side - 1.0);
        let out = (root.x - side / 2.0) / (side / 2.0);
        let tall = rng.range(0.4, 0.97) * side;
        let tip = Vec2::new(
            (root.x + (out * 0.9 + rng.range(-0.25, 0.25)) * tall * 0.45).clamp(4.0, side - 4.0),
            side - tall,
        );
        // The blade rises straight, then bends toward its tip.
        let bend = Vec2::new(root.x + (tip.x - root.x) * 0.15, side - tall * 0.65);
        let wide = rng.range(8.0, 14.0);
        // Those painted first stand behind, in the clump's shade.
        let value = 0.7 + 0.3 * i as f32 / BLADES as f32 + rng.range(-0.06, 0.0);
        let dry = rng.unit() < 0.2;
        canvas.stroke(
            |t| root * (1.0 - t) * (1.0 - t) + bend * 2.0 * t * (1.0 - t) + tip * t * t,
            |t| wide * (1.0 - t).powf(0.8),
            |_, across| {
                let v = value * (1.0 - 0.15 * across);
                if dry {
                    [v, v * 0.92, v * 0.65]
                } else {
                    [v * 0.92, v, v * 0.88]
                }
            },
        );
    }
    canvas.image()
}

/// A clump of grass: three cards crossed at 60 degrees, each folded down
/// its middle so the clump has depth from every side, 12 triangles. Every
/// normal points up, so the clump takes the light just as the land under
/// it does and its roots melt into the ground.
fn grass(layers: &mut Layers) -> Result<Model> {
    let layer = layers.painted("grass blades", paint_blades())?;
    const WIDE: f32 = 1.0;
    const TALL: f32 = 0.6;
    // How far each half of a card folds back from flat.
    const FOLD: f32 = 0.35;
    let mut out = Model {
        vertices: Vec::new(),
        indices: Vec::new(),
    };
    for card in 0..3 {
        let turn = glam::Quat::from_rotation_y(card as f32 * std::f32::consts::FRAC_PI_3);
        for half in [-1.0f32, 1.0] {
            let edge = Vec3::new(half * WIDE / 2.0 * FOLD.cos(), 0.0, WIDE / 2.0 * FOLD.sin());
            let corners = [
                (Vec3::ZERO, 0.5, 1.0),
                (edge, 0.5 + half / 2.0, 1.0),
                (edge * 1.2 + Vec3::Y * TALL, 0.5 + half / 2.0, 0.0),
                (Vec3::Y * TALL, 0.5, 0.0),
            ];
            let base = u16::try_from(out.vertices.len())?;
            for (p, u, v) in corners {
                out.vertices.push(Vertex {
                    position: (turn * p).to_array(),
                    normal: snorm(Vec3::Y),
                    uv: [u, v],
                    layer,
                    shade: 255,
                    material: Material::Grass,
                });
            }
            out.indices.extend([0, 1, 2, 0, 2, 3].map(|i| base + i));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_grass_clump_is_twelve_triangles_of_blades_dense_at_the_root() {
        let mut layers = Layers::default();
        let clump = grass(&mut layers).unwrap();
        assert_eq!(clump.indices.len() / 3, 12);
        assert!(clump.vertices.iter().all(|v| v.normal == snorm(Vec3::Y)));

        let image = &layers.images[usize::from(clump.vertices[0].layer)];
        let row = |y: u32| {
            let at = (y * LAYER * 4) as usize;
            let row = &image.pixels[at..at + (LAYER * 4) as usize];
            row.chunks_exact(4).filter(|t| t[3] >= 128).count() as f32 / LAYER as f32
        };
        // Blades crowd at the root and thin out to a few tips; most of
        // the card is clear.
        let (root, mid, top) = (row(LAYER - 4), row(LAYER / 2), row(LAYER / 16));
        assert!(root > 0.3 && root > mid && mid > top, "{root} {mid} {top}");
        let opaque = (0..LAYER).map(row).sum::<f32>() / LAYER as f32;
        assert!((0.05..0.5).contains(&opaque), "{opaque} of the card is blade");
    }
}
