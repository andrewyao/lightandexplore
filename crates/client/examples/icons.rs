//! Bakes every item's look turning round once, as the strips the Hero
//! panel shows them by: `ICON_FRAMES` square frames side by side, cut out
//! of a transparent ground.
//!
//! cargo run --release -p client --example icons -- crates/client/icons [<sheet.png>]
//!
//! Needs `cwebp` on the path: the strips are kept as lossy WebP.
//!
//! Each frame is drawn twice, over black and over white, with the same
//! light: where the two differ is background. A sheet, if asked for, lays
//! every strip's quarter turns over the panel's colour, to judge by eye.

use std::collections::BTreeSet;
use std::f32::consts::TAU;
use std::path::{Path, PathBuf};
use std::process::Command;

use client::draw::{ICON_FRAMES, ICON_PX, corners, icon_file, look, loot_parts, reach};
use lightrender::{Environment, Instance, Offscreen, SceneDraw, View, write_png};
use game::LootKind;
use game::item::{Base, Grade};
use glam::{Mat4, Vec3};

/// Drawn this many times larger, then averaged down, for smooth edges.
const SUPER: u32 = 3;
/// How far above level the eye looks down on a thing that stands up, and
/// on one that lies flat, so a blade keeps its length as it turns toward
/// the eye.
const PITCH: [f32; 2] = [0.5, 1.0];
/// How far across the frame, centre to edge, the turning item reaches.
const FILL: f32 = 0.9;
/// The panel's ink, for the sheet.
const INK: [f32; 3] = [0.10, 0.12, 0.17];

fn to_linear(c: u8) -> f32 {
    let c = f32::from(c) / 255.0;
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn to_srgb(c: f32) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let s = if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
    (s * 255.0).round() as u8
}

/// A frame as linear premultiplied colour and coverage, from the same
/// draw over black and over white.
fn matte(black: &[u8], white: &[u8]) -> Vec<[f32; 4]> {
    let lin = |px: &[u8]| [to_linear(px[0]), to_linear(px[1]), to_linear(px[2])];
    // A corner is always background: what the backdrops became once drawn.
    let (k0, w0) = (lin(&black[..4]), lin(&white[..4]));
    black
        .as_chunks::<4>()
        .0
        .iter()
        .zip(white.as_chunks::<4>().0)
        .map(|(k, w)| {
            let (k, w) = (lin(k), lin(w));
            let through = (0..3).map(|i| (w[i] - k[i]) / (w0[i] - k0[i]).max(1e-3)).sum::<f32>() / 3.0;
            let lit = (0..3).map(|i| k[i] - k0[i]).fold(0.0, f32::max);
            // Glow over nothing is light with no cover: keep it as faint cover.
            let a = (1.0 - through).max(lit).clamp(0.0, 1.0);
            [k[0] - k0[0] * (1.0 - a), k[1] - k0[1] * (1.0 - a), k[2] - k0[2] * (1.0 - a), a].map(|c| c.max(0.0))
        })
        .collect()
}

/// `big`, `SUPER` times `ICON_PX` square, averaged down to `ICON_PX`.
fn shrink(big: &[[f32; 4]]) -> Vec<[f32; 4]> {
    let (n, side) = (ICON_PX as usize, (ICON_PX * SUPER) as usize);
    let s = SUPER as usize;
    let mut out = vec![[0.0; 4]; n * n];
    for (i, px) in out.iter_mut().enumerate() {
        let (x, y) = (i % n, i / n);
        for dy in 0..s {
            for dx in 0..s {
                let b = big[(y * s + dy) * side + x * s + dx];
                for c in 0..4 {
                    px[c] += b[c] / (s * s) as f32;
                }
            }
        }
    }
    out
}

/// Straight sRGB with alpha, as a PNG holds it.
fn straight(px: [f32; 4]) -> [u8; 4] {
    let a = px[3];
    if a <= 1.0 / 255.0 {
        return [0; 4];
    }
    [to_srgb(px[0] / a), to_srgb(px[1] / a), to_srgb(px[2] / a), (a * 255.0).round() as u8]
}

/// Over the panel's ink, as sRGB.
fn over_ink(px: [f32; 4]) -> [u8; 4] {
    let c = |i: usize| to_srgb(px[i] + to_linear_f(INK[i]) * (1.0 - px[3]));
    [c(0), c(1), c(2), 255]
}

fn to_linear_f(c: f32) -> f32 {
    to_linear((c * 255.0).round() as u8)
}

struct Stage {
    off: Offscreen,
    env: Environment,
}

impl Stage {
    fn draw(&mut self, view: &View, instances: &[Instance], seconds: f32, backdrop: [f32; 3]) -> Vec<u8> {
        self.off.set_backdrop(Some(backdrop));
        self.off.render(
            view,
            &SceneDraw {
                instances,
                models: &[],
                figures: &[],
                wedges: &[],
                veils: &[],
                lights: &[],
                env: self.env,
                seconds,
            },
        )
    }

    /// `parts` turned `frame` steps of a whole turn, framed by `shot`.
    fn frame(&mut self, parts: &[Instance], shot: &Shot, frame: u32) -> Vec<[f32; 4]> {
        let turned: Vec<Instance> = parts
            .iter()
            .map(|p| Instance {
                model: shot.turn(frame) * p.model,
                ..*p
            })
            .collect();
        let seconds = frame as f32 / ICON_FRAMES as f32 * 4.0;
        let black = self.draw(&shot.view, &turned, seconds, [0.0; 3]);
        let white = self.draw(&shot.view, &turned, seconds, [1.0; 3]);
        shrink(&matte(&black, &white))
    }
}

/// Where the eye stands for every frame of one item.
struct Shot {
    mid: Vec3,
    view: View,
}

impl Shot {
    /// Looking down on `parts` turning about the upright through their
    /// middle, as near as leaves them filling the frame at their widest.
    fn new(parts: &[Instance]) -> Shot {
        let (mid, r) = reach(parts);
        let (lo, hi) = corners(parts).fold((Vec3::MAX, Vec3::MIN), |(lo, hi), c| (lo.min(c), hi.max(c)));
        let size = hi - lo;
        let pitch = PITCH[usize::from(size.y < 0.4 * size.x.max(size.z))];
        let dir = Vec3::new(0.0, pitch.sin(), pitch.cos());
        let shot = |back: f32| Shot {
            mid,
            view: View::look(dir * back, Vec3::ZERO, 1.0),
        };
        let swept: Vec<Vec3> = (0..ICON_FRAMES)
            .flat_map(|f| corners(parts).map(move |c| turn(mid, f).transform_point3(c)))
            .collect();
        let fills = |back: f32| {
            let view = shot(back).view;
            swept.iter().all(|&p| {
                let q = view.view_proj().project_point3(p);
                q.x.abs() <= FILL && q.y.abs() <= FILL && (p - dir * back).dot(dir) < 0.0
            })
        };
        let (mut near, mut far) = (r * 0.5, r * 8.0);
        for _ in 0..40 {
            let back = (near + far) / 2.0;
            if fills(back) { far = back } else { near = back }
        }
        shot(far)
    }

    fn turn(&self, frame: u32) -> Mat4 {
        turn(self.mid, frame)
    }
}

/// `frame` steps of a whole turn about the upright through `mid`, which
/// comes to the origin.
fn turn(mid: Vec3, frame: u32) -> Mat4 {
    Mat4::from_rotation_y(frame as f32 / ICON_FRAMES as f32 * TAU) * Mat4::from_translation(-mid)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let dir = PathBuf::from(args.next().ok_or("usage: icons <out-dir> [<sheet.png>]")?);
    let sheet = args.next().map(PathBuf::from);
    let mut stage = Stage {
        off: Offscreen::new(art::installed(), [ICON_PX * SUPER; 2])?,
        env: Environment::default(),
    };
    let looks: BTreeSet<(Base, Grade)> = Base::ALL.into_iter().flat_map(|b| Grade::ALL.map(|g| (b, look(b, g)))).collect();
    let (n, frames) = (ICON_PX as usize, ICON_FRAMES as usize);
    let mut firsts = Vec::new();
    for &(base, grade) in &looks {
        let parts = loot_parts(LootKind::Item(base, grade));
        let shot = Shot::new(&parts);
        let mut strip = vec![0u8; n * n * frames * 4];
        for f in 0..frames {
            let px = stage.frame(&parts, &shot, f as u32);
            for (i, &p) in px.iter().enumerate() {
                let (x, y) = (i % n, i / n);
                let d = (y * n * frames + f * n + x) * 4;
                strip[d..d + 4].copy_from_slice(&straight(p));
            }
            if f % (frames / 4) == 0 {
                firsts.push(px);
            }
        }
        let png = dir.join(icon_file(base, grade)).with_extension("png");
        write_png(&png, [ICON_PX * ICON_FRAMES, ICON_PX], &strip)?;
        squeeze(&png)?;
        println!("wrote {}", png.with_extension("webp").display());
    }
    if let Some(path) = sheet {
        let cols = 16;
        let rows = firsts.len().div_ceil(cols);
        let width = cols * n;
        let mut rgba = vec![0u8; width * rows * n * 4];
        for (k, px) in firsts.iter().enumerate() {
            let (col, row) = (k % cols, k / cols);
            for (i, &p) in px.iter().enumerate() {
                let (x, y) = (i % n, i / n);
                let d = ((row * n + y) * width + col * n + x) * 4;
                rgba[d..d + 4].copy_from_slice(&over_ink(p));
            }
        }
        write_png(&path, [width as u32, (rows * n) as u32], &rgba)?;
        println!("wrote {}", path.display());
    }
    Ok(())
}

/// `png` as a lossy WebP beside it, a third the size, and the PNG gone.
fn squeeze(png: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let webp = png.with_extension("webp");
    let ok = Command::new("cwebp")
        .args(["-quiet", "-q", "85", "-alpha_q", "100", "-m", "6"])
        .arg(png)
        .arg("-o")
        .arg(&webp)
        .status()
        .map_err(|e| format!("cwebp (brew install webp): {e}"))?
        .success();
    if !ok {
        return Err(format!("cwebp failed on {}", png.display()).into());
    }
    std::fs::remove_file(png)?;
    Ok(())
}
