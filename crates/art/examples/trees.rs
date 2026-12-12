//! Renders every grown tree in a row, from eye level and from above, so a
//! change to how trees grow can be judged by eye.
//!
//! cargo run --release -p art --example trees -- <out.png>

use art::{Model, TreeKind};
use lightrender::{Environment, Offscreen, Placed, SceneDraw, View, write_png};
use glam::Vec3;

const SHOT: [u32; 2] = [1440, 480];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out = std::env::args().nth(1).ok_or("usage: trees <out.png>")?;
    let mut off = Offscreen::new(art::installed(), SHOT)?;
    let tints = [[0.58, 0.72, 0.26], [0.92, 0.45, 0.1], [0.26, 0.42, 0.24]];
    let models: Vec<Placed> = TreeKind::ALL
        .into_iter()
        .enumerate()
        .flat_map(|(k, kind)| {
            (0..TreeKind::VARIANTS).map(move |n| {
                let x = (k as f32 * 3.0 + n as f32 - 4.0) * 7.0;
                let mut p = Placed::new(Model::tree(kind, n), Vec3::new(x, 0.0, 0.0), 0.0, Vec3::ONE);
                p.tint = tints[k];
                p
            })
        })
        .collect();
    let env = Environment {
        fog: [200.0, 300.0],
        ..Environment::default()
    };
    let mut sheet = Vec::new();
    for eye in [Vec3::new(0.0, 3.0, 26.0), Vec3::new(0.0, 30.0, 18.0)] {
        let view = View::look(eye, Vec3::new(0.0, 5.0, 0.0), off.aspect());
        sheet.extend(off.render(
            &view,
            &SceneDraw {
                instances: &[],
                models: &models,
                figures: &[],
                wedges: &[],
                veils: &[],
                lights: &[],
                env,
                seconds: 0.0,
            },
        ));
    }
    write_png(std::path::Path::new(&out), [SHOT[0], SHOT[1] * 2], &sheet)?;
    Ok(())
}
