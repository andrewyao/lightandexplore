//! Renders every kind of loot lying on the ground to contact sheets, so a
//! change to how loot looks can be judged by eye.
//!
//! cargo run --release -p client --example loot -- <out-dir>
//!
//! Writes, a tile per kind:
//! - `goods.png`: gold, every potion, and every material, close up from a
//!   three-quarter view above.
//! - `items.png`: every base at mundane grade, then a sword of every grade.
//! - `goods-follow.png`, `items-follow.png`: the same, each lying three
//!   metres ahead of a hero, from the game's follow camera in a 1280 x 720
//!   window, cropped to the loot and doubled so its pixels show.
//! - `field.png`: everything at once, strewn ahead of a hero, the whole
//!   follow-camera window.

use std::path::PathBuf;

use client::draw::{class_color, environment, follow, lying};
use lightrender::figure::{Character, Figure, Outfit, Paint, Pose};
use lightrender::{Environment, Instance, Offscreen, SceneDraw, View, Wedge, write_png};
use game::item::{Base, Grade, Material, Potion};
use game::stats::Class;
use game::world::{Biome, Theme};
use game::{Body, LootKind};
use glam::{Mat4, Vec3};

const TILE: [u32; 2] = [300, 300];
const WINDOW: [u32; 2] = [1280, 720];
const ZOOM: u32 = 2;
const PER_ROW: usize = 6;
/// How far ahead of the hero loot lies in a follow-camera shot.
const AHEAD: f32 = 3.0;

#[derive(Debug)]
struct Sheet {
    cols: u32,
    rows: u32,
    rgba: Vec<u8>,
}

impl Sheet {
    fn new(cols: usize, rows: usize) -> Sheet {
        let (cols, rows) = (cols as u32, rows as u32);
        Sheet {
            cols,
            rows,
            rgba: vec![0; (cols * TILE[0] * rows * TILE[1] * 4) as usize],
        }
    }

    fn size(&self) -> [u32; 2] {
        [self.cols * TILE[0], self.rows * TILE[1]]
    }

    fn put(&mut self, i: usize, shot: &Shot) {
        let (col, row) = (i as u32 % self.cols, i as u32 / self.cols);
        let width = self.size()[0];
        for y in 0..TILE[1] {
            for x in 0..TILE[0] {
                let [sx, sy] = [shot.from[0] + x / shot.zoom, shot.from[1] + y / shot.zoom];
                let s = ((sy * shot.size[0] + sx) * 4) as usize;
                let d = (((row * TILE[1] + y) * width + col * TILE[0] + x) * 4) as usize;
                self.rgba[d..d + 4].copy_from_slice(&shot.rgba[s..s + 4]);
            }
        }
    }

    fn write(&self, path: PathBuf) -> std::io::Result<()> {
        write_png(&path, self.size(), &self.rgba)?;
        println!("wrote {}", path.display());
        Ok(())
    }
}

#[derive(Debug)]
struct Shot {
    rgba: Vec<u8>,
    size: [u32; 2],
    from: [u32; 2],
    zoom: u32,
}

fn hero() -> Figure {
    Figure {
        character: Character::Man,
        feet: Vec3::ZERO,
        yaw: 0.0,
        paint: Paint::suit(class_color(Class::Fighter)),
        pose: Pose::default(),
        outfit: Outfit::Peasant,
        scale: 1.0,
    }
}

#[derive(Debug)]
struct Stage {
    close: Offscreen,
    window: Offscreen,
    env: Environment,
}

impl Stage {
    fn render(&mut self, window: bool, view: &View, loot: &[(LootKind, Vec3)], figures: &[Figure]) -> Vec<u8> {
        let mut instances: Vec<Instance> = Vec::new();
        let mut wedges: Vec<Wedge> = Vec::new();
        for (i, &(kind, at)) in loot.iter().enumerate() {
            lying(
                kind,
                Mat4::from_translation(at) * Mat4::from_rotation_y(0.5 + i as f32 * 0.7),
                &mut instances,
                &mut wedges,
            );
        }
        let off = if window { &mut self.window } else { &mut self.close };
        off.render(
            view,
            &SceneDraw {
                instances: &instances,
                models: &[],
                figures,
                wedges: &wedges,
                veils: &[],
                lights: &[],
                env: self.env,
                seconds: 0.0,
            },
        )
    }

    /// From the front three-quarter above, `back` times a metre and a half
    /// away.
    fn close(&mut self, kind: LootKind, back: f32) -> Shot {
        let target = Vec3::Y * 0.2;
        let view = View::look(target + Vec3::new(0.75, 0.85, 1.05) * back, target, self.close.aspect());
        Shot {
            rgba: self.render(false, &view, &[(kind, Vec3::ZERO)], &[]),
            size: TILE,
            from: [0, 0],
            zoom: 1,
        }
    }

    fn follow_view(&self) -> View {
        follow(Body::default(), 0.0, 0.0, 0.0).view(self.window.aspect())
    }

    fn follow(&mut self, kind: LootKind) -> Shot {
        let at = lightrender::facing(0.0) * AHEAD;
        let view = self.follow_view();
        let rgba = self.render(true, &view, &[(kind, at)], &[hero()]);
        let [x, y] = view.project(at, WINDOW).expect("loot ahead of the eye");
        let [w, h] = TILE.map(|t| t / ZOOM);
        Shot {
            rgba,
            size: WINDOW,
            from: [
                (x as u32).saturating_sub(w / 2).min(WINDOW[0] - w),
                (y as u32).saturating_sub(h / 2).min(WINDOW[1] - h),
            ],
            zoom: ZOOM,
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = PathBuf::from(std::env::args().nth(1).ok_or("usage: loot <out-dir>")?);
    let mut stage = Stage {
        close: Offscreen::new(art::installed(), TILE)?,
        window: Offscreen::new(art::installed(), WINDOW)?,
        env: environment(Theme::Grassland, Biome::Meadow),
    };
    let goods: Vec<LootKind> = [LootKind::Gold]
        .into_iter()
        .chain(Potion::ALL.map(LootKind::Potion))
        .chain(Material::ALL.map(LootKind::Material))
        .collect();
    let items: Vec<LootKind> = Base::ALL
        .map(|b| LootKind::Item(b, Grade::Mundane))
        .into_iter()
        .chain(Grade::ALL.map(|g| LootKind::Item(Base::Sword, g)))
        .collect();
    for (name, kinds, back) in [("goods", &goods, 0.55), ("items", &items, 0.8)] {
        let rows = kinds.len().div_ceil(PER_ROW);
        let mut close = Sheet::new(PER_ROW, rows);
        let mut behind = Sheet::new(PER_ROW, rows);
        for (i, &kind) in kinds.iter().enumerate() {
            close.put(i, &stage.close(kind, back));
            behind.put(i, &stage.follow(kind));
        }
        close.write(dir.join(format!("{name}.png")))?;
        behind.write(dir.join(format!("{name}-follow.png")))?;
    }

    let strewn: Vec<(LootKind, Vec3)> = goods
        .iter()
        .chain(&items[..Base::ALL.len()])
        .enumerate()
        .map(|(i, &kind)| {
            let (col, row) = ((i % 8) as f32, (i / 8) as f32);
            (kind, Vec3::new((col - 3.5) * 1.1, 0.0, 2.5 + row * 1.2))
        })
        .collect();
    let view = stage.follow_view();
    let rgba = stage.render(true, &view, &strewn, &[hero()]);
    let path = dir.join("field.png");
    write_png(&path, WINDOW, &rgba)?;
    println!("wrote {}", path.display());
    Ok(())
}
