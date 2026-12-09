//! Renders every weapon in a hero's hand to contact sheets, so a change to
//! how weapons look or sit can be judged by eye.
//!
//! cargo run --release -p client --example armory -- <out-dir> [--cinematic] [--spirit]
//!
//! `--cinematic` grades every shot as a guardian fight does; `--spirit`
//! makes every weapon spirit grade, its blade or head forged with embers.
//!
//! Writes, a tile per weapon (the shield rides with a sword):
//! - `idle.png`: standing, close up from the front three-quarter.
//! - `run.png`: mid-stride, the same view.
//! - `follow.png`: standing, from the game's follow camera in a 1280 x 720
//!   window, cropped to the hero and doubled so its pixels show.
//! - `swing.png`: a row per melee weapon through its swing, close up, and
//!   in the last two columns running, from the follow camera.
//! - `fire.png`: each ranged weapon shooting on the run, close up, then
//!   from the follow camera.
//! - `bow.png`: drawing the bow, from the side, then from the follow camera.

use std::f32::consts::FRAC_PI_2;
use std::path::PathBuf;

use client::draw::{class_color, follow, held};
use engine::figure::{Character, Figure, Hands, Outfit, Pose};
use engine::{Environment, Instance, Offscreen, SceneDraw, View, write_png};
use game::item::{Base, Grade};
use game::stats::Class;
use game::{Body, Vec2};
use glam::Vec3;

const TILE: [u32; 2] = [300, 300];
const WINDOW: [u32; 2] = [1280, 720];
/// How much a follow-camera crop is enlarged in its tile.
const ZOOM: u32 = 2;
const PER_ROW: usize = 6;

/// Tiles laid out in rows, as one RGBA image.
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

    /// Fills tile `i`, counting along rows, from `shot`.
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

/// A rendered frame and the window of it a tile shows.
#[derive(Debug)]
struct Shot {
    rgba: Vec<u8>,
    size: [u32; 2],
    from: [u32; 2],
    zoom: u32,
}

/// What one hero carries.
#[derive(Copy, Clone, Debug)]
struct Kit {
    weapon: Base,
    shielded: bool,
}

const fn kit(weapon: Base) -> Kit {
    Kit { weapon, shielded: false }
}

const KITS: [Kit; 11] = [
    kit(Base::Sword),
    kit(Base::Axe),
    kit(Base::Blade),
    Kit { weapon: Base::Sword, shielded: true },
    kit(Base::Staff),
    kit(Base::Bow),
    kit(Base::Gun),
    kit(Base::MachineGun),
    kit(Base::Wrench),
    kit(Base::FlameThrower),
    kit(Base::ArcGun),
];

fn at_draw(pull: f32) -> Hands {
    Hands::Bow { raise: 1.0, pull, fetch: 0.0 }
}

fn hero(i: usize, kit: Kit, pose: Pose) -> Figure {
    let class = Class::ALL.into_iter().find(|c| kit.weapon.usable_by(*c)).unwrap_or(Class::Fighter);
    Figure {
        character: if i.is_multiple_of(2) { Character::Man } else { Character::Woman },
        feet: Vec3::ZERO,
        yaw: 0.0,
        color: class_color(class),
        pose,
        outfit: Outfit::Peasant,
    }
}

#[derive(Debug)]
struct Stage {
    close: Offscreen,
    window: Offscreen,
    env: Environment,
    /// How well every weapon was made.
    make: Grade,
}

impl Stage {
    fn draw(&mut self, window: bool, view: &View, f: Figure, kit: Kit, swing: Option<f32>) -> Vec<u8> {
        let mut instances: Vec<Instance> = Vec::new();
        let light = held(&f, Some((kit.weapon, self.make)), 0, kit.shielded, swing, &mut instances);
        let off = if window { &mut self.window } else { &mut self.close };
        off.render(
            view,
            &SceneDraw {
                instances: &instances,
                models: &[],
                figures: &[f],
                wedges: &[],
                lights: light.as_slice(),
                env: self.env,
                seconds: 0.0,
            },
        )
    }

    /// From `turn` radians round to the figure's left of straight ahead of
    /// it, a little above its chest.
    fn close(&mut self, f: Figure, kit: Kit, swing: Option<f32>, turn: f32) -> Shot {
        let target = f.feet + Vec3::Y * 0.6;
        let eye = target + Vec3::new(1.05 * turn.sin(), 0.2, 1.05 * turn.cos());
        let view = View::look(eye, target, self.close.aspect());
        Shot {
            rgba: self.draw(false, &view, f, kit, swing),
            size: TILE,
            from: [0, 0],
            zoom: 1,
        }
    }

    /// From where the game's camera sits behind the hero, cropped to it.
    fn follow(&mut self, f: Figure, kit: Kit, swing: Option<f32>) -> Shot {
        let body = Body {
            pos: Vec2::new(f.feet.x, f.feet.z),
            yaw: f.yaw,
            ..Body::default()
        };
        let view = follow(body, f.feet.y, f.yaw, 0.0).view(self.window.aspect());
        let rgba = self.draw(true, &view, f, kit, swing);
        let [x, y] = view.project(f.feet + Vec3::Y * 0.55, WINDOW).expect("hero ahead of the eye");
        let [w, h] = TILE.map(|t| t / ZOOM);
        Shot {
            rgba,
            size: WINDOW,
            from: [(x as u32).saturating_sub(w / 2).min(WINDOW[0] - w), (y as u32).saturating_sub(h / 2).min(WINDOW[1] - h)],
            zoom: ZOOM,
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (flags, dirs): (Vec<String>, Vec<String>) = std::env::args().skip(1).partition(|a| a.starts_with("--"));
    let dir = PathBuf::from(dirs.first().ok_or("usage: armory <out-dir> [--cinematic] [--spirit]")?);
    let on = |flag: &str| flags.iter().any(|f| f == flag);
    let mut stage = Stage {
        close: Offscreen::new(TILE)?,
        window: Offscreen::new(WINDOW)?,
        env: Environment {
            grade: if on("--cinematic") { engine::Grade::CINEMATIC } else { engine::Grade::NONE },
            ..Environment::default()
        },
        make: if on("--spirit") { Grade::Spirit } else { Grade::Mundane },
    };
    let running = Pose {
        phase: 0.3,
        speed: 4.0,
        ..Pose::default()
    };
    let rows = KITS.len().div_ceil(PER_ROW);

    let mut idle = Sheet::new(PER_ROW, rows);
    let mut run = Sheet::new(PER_ROW, rows);
    let mut behind = Sheet::new(PER_ROW, rows);
    for (i, &kit) in KITS.iter().enumerate() {
        idle.put(i, &stage.close(hero(i, kit, Pose::default()), kit, None, -0.45));
        run.put(i, &stage.close(hero(i, kit, running), kit, None, -0.45));
        behind.put(i, &stage.follow(hero(i, kit, Pose::default()), kit, None));
    }
    idle.write(dir.join("idle.png"))?;
    run.write(dir.join("run.png"))?;
    behind.write(dir.join("follow.png"))?;

    let melee: Vec<(usize, Kit)> = KITS.iter().copied().enumerate().filter(|(_, k)| !k.weapon.ranged() && !k.shielded).collect();
    let phases = [0.1, 0.3, 0.5, 0.7, 0.9];
    let from_behind = [0.4, 0.7];
    let cols = phases.len() + from_behind.len();
    let mut swing = Sheet::new(cols, melee.len());
    for (row, &(i, kit)) in melee.iter().enumerate() {
        for (col, &t) in phases.iter().enumerate() {
            swing.put(row * cols + col, &stage.close(hero(i, kit, Pose::default()), kit, Some(t), -0.3));
        }
        for (col, &t) in from_behind.iter().enumerate() {
            swing.put(row * cols + phases.len() + col, &stage.follow(hero(i, kit, running), kit, Some(t)));
        }
    }
    swing.write(dir.join("swing.png"))?;

    let ranged: Vec<(usize, Kit)> = KITS.iter().copied().enumerate().filter(|(_, k)| k.weapon.ranged()).collect();
    let mut fire = Sheet::new(ranged.len(), 2);
    for (col, &(i, kit)) in ranged.iter().enumerate() {
        fire.put(col, &stage.close(hero(i, kit, running), kit, Some(0.5), -0.45));
        fire.put(ranged.len() + col, &stage.follow(hero(i, kit, running), kit, Some(0.5)));
    }
    fire.write(dir.join("fire.png"))?;

    let (i, bow) = (5, KITS[5]);
    let aims = [0.0, 0.5, 1.0];
    let mut drawn = Sheet::new(aims.len() + 1, 1);
    for (col, &aim) in aims.iter().enumerate() {
        let f = hero(i, bow, Pose { hands: at_draw(aim), ..Pose::default() });
        drawn.put(col, &stage.close(f, bow, None, -FRAC_PI_2));
    }
    let f = hero(i, bow, Pose { hands: at_draw(1.0), ..Pose::default() });
    drawn.put(aims.len(), &stage.follow(f, bow, None));
    drawn.write(dir.join("bow.png"))?;
    Ok(())
}
