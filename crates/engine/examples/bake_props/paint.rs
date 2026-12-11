//! The textures the baker paints for the models it makes.

use glam::Vec2;

use super::grow::Rng;
use super::{LAYER, Rgba};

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
pub(crate) fn blades() -> Rgba {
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


/// A layer painted texel by texel: `texel(at)` gives linear colour and
/// coverage at `at`, from 0 to 1 across the layer.
fn texels(texel: impl Fn(Vec2) -> [f32; 4]) -> Rgba {
    let side = LAYER as f32;
    let pixels = (0..LAYER * LAYER)
        .flat_map(|i| {
            let at = Vec2::new((i % LAYER) as f32 + 0.5, (i / LAYER) as f32 + 0.5) / side;
            let [r, g, b, a] = texel(at);
            [
                super::to_srgb(r),
                super::to_srgb(g),
                super::to_srgb(b),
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

/// Smooth value noise in [0, 1] over `at` from 0 to 1, `cells` across
/// each way, that wraps at the layer's edges: a layer that repeats down
/// a trunk shows no seam.
fn tiled(at: Vec2, cells: [u32; 2], salt: u64) -> f32 {
    let g = at * Vec2::new(cells[0] as f32, cells[1] as f32);
    let (x0, y0) = (g.x.floor(), g.y.floor());
    let lattice = |x: f32, y: f32| {
        let x = (x as i64).rem_euclid(i64::from(cells[0])) as u64;
        let y = (y as i64).rem_euclid(i64::from(cells[1])) as u64;
        Rng(salt ^ (x << 20) ^ (y << 40)).unit()
    };
    let s = |t: f32| t * t * (3.0 - 2.0 * t);
    let (sx, sy) = (s(g.x - x0), s(g.y - y0));
    let top = lattice(x0, y0) + (lattice(x0 + 1.0, y0) - lattice(x0, y0)) * sx;
    let bottom = lattice(x0, y0 + 1.0) + (lattice(x0 + 1.0, y0 + 1.0) - lattice(x0, y0 + 1.0)) * sx;
    top + (bottom - top) * sy
}

fn smoothstep(lo: f32, hi: f32, x: f32) -> f32 {
    let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

/// Brown bark split by furrows that wander as they run along the wood
/// (v), the plates between them broken across. It repeats both ways.
pub(crate) fn furrowed_bark() -> Rgba {
    const PLATE: [f32; 3] = [0.16, 0.1, 0.06];
    const FURROW: [f32; 3] = [0.035, 0.025, 0.018];
    texels(|at| {
        let wander = tiled(at, [3, 4], 11) - 0.5;
        let across = (std::f32::consts::PI * (at.x * 6.0 + wander * 0.9)).sin().abs();
        let broken = tiled(at, [12, 10], 12);
        let ridge = smoothstep(0.18, 0.55, across + (broken - 0.5) * 0.5);
        let tone = 0.75 + 0.5 * tiled(at, [24, 16], 13);
        let [r, g, b] = mix3(FURROW, PLATE.map(|c| c * tone), ridge);
        [r, g, b, 1.0]
    })
}

/// The cut end of a trunk or bough: growth rings out to a rim of bark,
/// filling the layer's inscribed circle.
pub(crate) fn end_grain() -> Rgba {
    const SAPWOOD: [f32; 3] = [0.45, 0.32, 0.18];
    const RING: [f32; 3] = [0.25, 0.15, 0.08];
    texels(|at| {
        let from = (at - Vec2::splat(0.5)) * 2.0;
        let d = from.length() + (tiled(at, [8, 8], 21) - 0.5) * 0.04;
        let rings = smoothstep(0.55, 0.9, (d * 9.0 * std::f32::consts::TAU).sin() * 0.5 + 0.5);
        let wood = mix3(SAPWOOD, RING, rings * 0.6 + smoothstep(0.35, 0.0, d) * 0.3);
        let [r, g, b] = mix3(wood, [0.06, 0.04, 0.03], smoothstep(0.86, 0.92, d));
        [r, g, b, 1.0]
    })
}
