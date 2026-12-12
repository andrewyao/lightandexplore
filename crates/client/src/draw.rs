//! A frame of the game as the engine draws it: the chunks around you, every
//! actor as a figure with what it holds, health bars, shots, loot, and
//! passing effects.
//!
//! `game::Vec2(x, y)` is world `(x, height, y)`, the height the map's land
//! has there; both crates put yaw 0 on +Z.

use std::collections::BTreeMap;

use lightrender::figure::{self, Figure, Hands, Joint, Outfit, Paint, Pose, Sling, Stroke};
use art::{Model, TreeKind, Weapon};
use lightrender::{Environment, FollowCamera, Instance, Material, Placed, PointLight, SceneDraw, Shape, Terrain, Veil, Wedge};
use game::beast::Species;
use game::item::{Base, Grade, Potion, ShotLook};
use game::stats::Class;
use game::world::{Biome, Chunk, ChunkKey, HEIGHT_SIDE, HEIGHT_STEP, Map, PropKind, ROAD_WIDTH, Stage, Theme};
use game::{ActorState, Body, Event, FlightView, Look, LootKind, LootView, Vec2, ViewState, flag};
use glam::{Mat3, Mat4, Quat, Vec3};

use crate::gait::{self, Arrow, Gaits, Hold, character};

mod loot;
mod undergrowth;

pub use loot::{ICON_FRAMES, ICON_PX, corners, icon_file, look, loot_parts, lying, reach};

/// Chunks drawn around you, in rings.
pub const DRAW_RINGS: i32 = 3;
const EFFECT_MS: f64 = 450.0;
/// How long the cinematic grade takes to fade fully in or out.
const DRAMA_MS: f64 = 1500.0;

/// Where `p` lies on the land: at height 0 until its chunk arrives.
pub fn ground(map: &Map, p: Vec2) -> Vec3 {
    Vec3::new(p.x, map.height(p).unwrap_or(0.0), p.y)
}

/// Where an actor's feet are, in the air or on the land.
pub fn feet(b: Body) -> Vec3 {
    Vec3::new(b.pos.x, b.z, b.pos.y)
}

pub fn class_color(class: Class) -> [f32; 3] {
    match class {
        Class::Fighter => [0.72, 0.2, 0.14],
        Class::Healer => [0.92, 0.86, 0.6],
        Class::Archer => [0.24, 0.55, 0.26],
        Class::Mechanic => [0.3, 0.42, 0.66],
    }
}

/// What a hero of `class` wears. Until the figures asset dresses heroes as
/// Guards and Smiths, those draw as Peasants.
pub fn class_outfit(class: Class) -> Outfit {
    match class {
        Class::Fighter => Outfit::Guard,
        Class::Archer => Outfit::Ranger,
        Class::Healer => Outfit::Peasant,
        Class::Mechanic => Outfit::Smith,
    }
}

pub fn grade_color(g: Grade) -> [f32; 3] {
    match g {
        Grade::Crude => [0.55, 0.5, 0.45],
        Grade::Mundane => [0.92, 0.92, 0.9],
        Grade::Fine => [0.3, 0.9, 0.35],
        Grade::Superior => [0.3, 0.6, 1.0],
        Grade::Spirit => [1.0, 0.55, 1.0],
        Grade::Divine => [1.0, 0.8, 0.25],
    }
}

/// The hour the world is lit at.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Hour {
    Day,
    /// A low red sun, a violet sky burning orange at the horizon, long
    /// shadows and cool shade.
    Evening,
}

pub const HOUR: Hour = Hour::Evening;

/// The dusk grade: warm light, deeper contrast, blue in the shade, darker
/// corners, and a hot rim where the sun catches a figure's edge.
const DUSK: lightrender::Grade = lightrender::Grade {
    gain: [1.04, 0.9, 0.82],
    saturation: 1.12,
    contrast: 1.12,
    shadows: [0.86, 0.9, 1.12],
    vignette: 0.5,
    grain: 0.025,
    rim: [1.0, 0.5, 0.25, 1.3],
    bloom: 0.14,
};

impl Hour {
    /// `env` as it looks at this hour.
    pub fn light(self, env: Environment) -> Environment {
        match self {
            Hour::Day => env,
            Hour::Evening => Environment {
                sky: mix3(env.sky, [0.56, 0.47, 0.72], 0.7),
                ground: env.ground.map(|c| c * 0.85),
                sun: Vec3::new(-0.85, 0.45, 0.45),
                sun_color: [1.15, 0.64, 0.32],
                haze: [1.0, 0.42, 0.16, 0.8],
                fog: env.fog.map(|f| f * 0.8),
                grade: DUSK,
                ..env
            },
        }
    }
}

/// How a chunk of `theme`'s leg, growing `biome`, is lit.
pub fn environment(theme: Theme, biome: Biome) -> Environment {
    let env = HOUR.light(land_environment(theme, biome));
    if !theme.cave() {
        return env;
    }
    // Under a gorge's walls the evening sky is a dim band, and what light
    // there is falls from straight above, and from the cave's own glow.
    let (sky, sun_color, haze) = match theme {
        Theme::LavaCave => ([0.3, 0.11, 0.06], [1.0, 0.6, 0.4], [1.0, 0.35, 0.1, 0.35]),
        Theme::IceCave => ([0.32, 0.46, 0.6], [0.8, 0.9, 1.05], [0.6, 0.8, 1.0, 0.3]),
        _ => ([0.17, 0.14, 0.22], [0.75, 0.68, 0.85], [0.4, 0.3, 0.5, 0.3]),
    };
    Environment {
        sky,
        sun: Vec3::new(0.15, 1.0, 0.25),
        sun_color,
        haze,
        ..env
    }
}

fn land_environment(theme: Theme, biome: Biome) -> Environment {
    let base = Environment::default();
    let (sky, ground, fog, ground_material) = match theme {
        Theme::Grassland | Theme::SnowPeak => {
            let (sky, ground, fog) = match biome {
                Biome::Meadow => ([0.6, 0.78, 0.95], [0.36, 0.52, 0.24], [40.0, 115.0]),
                Biome::Forest => ([0.55, 0.7, 0.8], [0.22, 0.36, 0.17], [30.0, 100.0]),
                Biome::Hills => ([0.66, 0.76, 0.86], [0.46, 0.47, 0.32], [45.0, 120.0]),
                Biome::Marsh => ([0.55, 0.62, 0.6], [0.27, 0.35, 0.24], [22.0, 85.0]),
                Biome::Snow => ([0.8, 0.85, 0.93], [0.86, 0.88, 0.92], [28.0, 95.0]),
            };
            let m = if biome == Biome::Snow { Material::Plain } else { Material::Grass };
            (sky, ground, fog, m)
        }
        Theme::SpiderCave => ([0.17, 0.14, 0.22], [0.36, 0.32, 0.34], [20.0, 80.0], Material::Stone),
        Theme::LavaCave => ([0.3, 0.11, 0.06], [0.3, 0.2, 0.17], [20.0, 80.0], Material::Stone),
        Theme::IceCave => ([0.32, 0.46, 0.6], [0.74, 0.86, 0.96], [22.0, 85.0], Material::Plain),
        Theme::River => ([0.58, 0.76, 0.9], [0.28, 0.48, 0.26], [35.0, 110.0], Material::Grass),
        // High clear air, to see across the valley to its far rim.
        Theme::Valley => ([0.6, 0.8, 0.98], [0.33, 0.46, 0.25], [55.0, 150.0], Material::Grass),
    };
    Environment {
        sky,
        ground,
        fog,
        ground_material,
        ..base
    }
}

fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

fn ease_env(from: Environment, to: Environment, t: f32) -> Environment {
    Environment {
        sky: mix3(from.sky, to.sky, t),
        ground: mix3(from.ground, to.ground, t),
        fog: [from.fog[0] + (to.fog[0] - from.fog[0]) * t, from.fog[1] + (to.fog[1] - from.fog[1]) * t],
        grade: lightrender::Grade::lerp(&from.grade, &to.grade, t),
        ..to
    }
}

/// `drama` moved `dt_ms` along its fade toward 1 if `on`, else toward 0.
fn toward(drama: f32, on: bool, dt_ms: f64) -> f32 {
    let step = (dt_ms / DRAMA_MS) as f32;
    if on { (drama + step).min(1.0) } else { (drama - step).max(0.0) }
}

/// A thin box from `a` to `b`, `across` wide and tall.
fn rod(a: Vec3, b: Vec3, across: [f32; 2], color: [f32; 3], material: Material) -> Instance {
    let d = b - a;
    Instance {
        model: Mat4::from_scale_rotation_translation(
            Vec3::new(across[0], across[1], d.length().max(1e-4)),
            Quat::from_rotation_arc(Vec3::Z, d.normalize_or(Vec3::Z)),
            (a + b) / 2.0,
        ),
        ..Instance::new(Shape::Box, Vec3::ZERO, Vec3::ONE, 0.0, color)
    }
    .with_material(material)
}

/// A cylinder from `a` to `b`, `width` across.
fn along(a: Vec3, b: Vec3, width: f32, color: [f32; 3], material: Material) -> Instance {
    let d = b - a;
    Instance {
        model: Mat4::from_scale_rotation_translation(
            Vec3::new(width, d.length().max(1e-4), width),
            Quat::from_rotation_arc(Vec3::Y, d.normalize_or(Vec3::Y)),
            (a + b) / 2.0,
        ),
        ..Instance::new(Shape::Cylinder, Vec3::ZERO, Vec3::ONE, 0.0, color)
    }
    .with_material(material)
}

fn shape(shape: Shape, at: Vec3, size: Vec3, yaw: f32, color: [f32; 3], m: Material) -> Instance {
    Instance::new(shape, at, size, yaw, color).with_material(m)
}

/// The pale cloth of a flying robe, and its hem.
const ROBE: [f32; 3] = [0.84, 0.88, 0.94];
const ROBE_HEM: [f32; 3] = [0.32, 0.58, 0.84];

/// Two posts and a bar facing the road along `yaw`, three flying robes
/// hung from it.
fn robe_rack(art: &mut ChunkArt, at: Vec3, yaw: f32) {
    let side = lightrender::facing(yaw + std::f32::consts::FRAC_PI_2);
    for k in [-1.1, 1.1] {
        art.instances
            .push(rod(at + side * k, at + side * k + Vec3::Y * 2.2, [0.14, 0.14], WOOD, Material::Wood));
    }
    let bar = at + Vec3::Y * 2.05;
    art.instances.push(rod(bar - side * 1.3, bar + side * 1.3, [0.1, 0.1], WOOD, Material::Wood));
    for i in [-0.65, 0.0, 0.65] {
        let top = bar + side * i;
        art.instances.push(shape(
            Shape::Box,
            top - Vec3::Y * 0.65,
            Vec3::new(0.52, 1.25, 0.07),
            yaw,
            ROBE,
            Material::Fabric,
        ));
        art.instances.push(shape(
            Shape::Box,
            top - Vec3::Y * 1.25,
            Vec3::new(0.54, 0.1, 0.09),
            yaw,
            ROBE_HEM,
            Material::Fabric,
        ));
    }
}

/// The see-through tint of a flying robe worn open.
const ROBE_SPREAD: [f32; 4] = [0.5, 0.76, 1.0, 0.16];

/// A flying robe worn open by the flyer `f`, as a wingsuit: a wing from
/// each wrist to the shoulder and down to the thigh, and one between the
/// ankles, see-through and billowing in the air, hemmed along their
/// trailing edges.
fn wingsuit(f: &Figure, now_s: f32, out: &mut Vec<Veil>, hems: &mut Vec<Instance>) {
    let at = |j: Joint| figure::joint(f, j).map(|a| Vec3::from(a.translation));
    let (Some(hips), Some(feet)) = (at(Joint::Hips), at(Joint::LeftFoot).zip(at(Joint::RightFoot))) else {
        return;
    };
    let mut hem = |a: Vec3, b: Vec3| hems.push(rod(a, b, [0.012 * f.scale; 2], ROBE_HEM, Material::Fabric));
    let mut wing = |corners: [Vec3; 3], k: f32| {
        // Each wing fills with air from below, its middle rising and its
        // swell rippling.
        let swell = 0.06 + 0.025 * (now_s * 9.0 + k).sin();
        let middle = (corners[0] + corners[1] + corners[2]) / 3.0 + Vec3::Y * swell * f.scale;
        for i in 0..3 {
            out.push(Veil {
                corners: [corners[i], corners[(i + 1) % 3], middle],
                color: ROBE_SPREAD,
            });
        }
    };
    let sides = [(Joint::LeftShoulder, Joint::LeftHand, feet.0), (Joint::RightShoulder, Joint::RightHand, feet.1)];
    for (k, (shoulder, hand, foot)) in sides.into_iter().enumerate() {
        if let (Some(shoulder), Some(hand)) = (at(shoulder), at(hand)) {
            let thigh = hips.lerp(foot, 0.5);
            wing([shoulder, hand, thigh], k as f32);
            hem(hand, thigh);
        }
    }
    wing([hips, feet.0, feet.1], 2.0);
    hem(feet.0, feet.1);
}

/// A town's dressed stone, for walls, towers, and a city's houses.
const STONE: [f32; 3] = [0.62, 0.6, 0.56];
const SLATE: [f32; 3] = [0.3, 0.33, 0.38];

/// A house of `stage` filling the box `s` on `at`: its walls, its roof,
/// a door on its +Z face, and on a house of storeys a row of windows to
/// each above the ground.
fn house(art: &mut ChunkArt, at: Vec3, s: Vec3, stage: Stage) {
    let (wall, stuff, roof) = match stage {
        Stage::Hamlet => ([0.86, 0.8, 0.68], Material::Plaster, [0.55, 0.22, 0.16]),
        Stage::Village => ([0.9, 0.86, 0.76], Material::Plaster, [0.6, 0.26, 0.17]),
        Stage::Town => ([0.66, 0.36, 0.28], Material::Brick, [0.42, 0.2, 0.15]),
        Stage::City => (STONE, Material::Stone, SLATE),
    };
    art.instances.push(shape(Shape::Box, at + Vec3::Y * (s.y / 2.0), s, 0.0, wall, stuff));
    let ridge_along_z = s.z >= s.x;
    let pitch = if stage >= Stage::Town { 2.4 } else { 1.8 };
    let (span, yaw) = if ridge_along_z {
        (Vec3::new(s.x + 0.8, pitch, s.z + 0.8), 0.0)
    } else {
        (Vec3::new(s.z + 0.8, pitch, s.x + 0.8), std::f32::consts::FRAC_PI_2)
    };
    art.instances
        .push(shape(Shape::Prism, at + Vec3::Y * (s.y + pitch / 2.0), span, yaw, roof, Material::Tile));
    let face = at + Vec3::Z * (s.z / 2.0 + 0.02);
    art.instances.push(shape(
        Shape::Box,
        face + Vec3::Y * 1.0,
        Vec3::new(1.0, 2.0, 0.08),
        0.0,
        [0.35, 0.22, 0.12],
        Material::Wood,
    ));
    // A storey is about 3 m; the ground one has the door.
    let storeys = (s.y / 2.9).floor() as i32;
    let across = ((s.x - 1.0) / 1.8).floor().max(1.0) as i32;
    for k in 1..storeys {
        let y = k as f32 * 2.9 + 1.2;
        for j in 0..across {
            let x = (j as f32 + 0.5) / across as f32 * (s.x - 1.0) - (s.x - 1.0) / 2.0;
            art.instances.push(shape(
                Shape::Box,
                face + Vec3::new(x, y, 0.0),
                Vec3::new(0.7, 1.0, 0.08),
                0.0,
                [0.12, 0.13, 0.16],
                Material::Plain,
            ));
        }
    }
}

fn land_tile(c: &Chunk) -> [f32; 3] {
    environment(c.theme, c.biome).ground
}

/// The id a chunk's land goes by on the GPU.
fn land_id(k: ChunkKey) -> u64 {
    (u64::from(k.x as u32) << 32) | u64::from(k.z as u32)
}

/// `c`'s land, ringed by its neighbours' samples where they have arrived,
/// else by its own edge.
fn chunk_land(map: &Map, c: &Chunk) -> Terrain {
    let side = HEIGHT_SIDE as isize;
    let o = c.key.origin();
    let mut heights = Vec::with_capacity((HEIGHT_SIDE + 2).pow(2));
    for z in -1..=side {
        for x in -1..=side {
            let own = || c.sample(x.clamp(0, side - 1) as usize, z.clamp(0, side - 1) as usize);
            let inside = (0..side).contains(&x) && (0..side).contains(&z);
            let p = o + Vec2::new(x as f32, z as f32) * HEIGHT_STEP;
            heights.push(if inside { own() } else { map.height(p).unwrap_or_else(own) });
        }
    }
    Terrain {
        origin: glam::Vec2::new(o.x, o.y),
        step: HEIGHT_STEP,
        side: HEIGHT_SIDE,
        heights,
        color: land_tile(c),
        roads: c.roads.iter().map(|r| [glam::Vec2::new(r.a.x, r.a.y), glam::Vec2::new(r.b.x, r.b.y)]).collect(),
        road_width: ROAD_WIDTH,
        litter: match c.biome {
            Biome::Forest => 0.6,
            Biome::Marsh => 0.3,
            Biome::Hills => 0.15,
            Biome::Meadow => 0.07,
            Biome::Snow => 0.0,
        },
    }
}

/// What never changes in a chunk, built once when it arrives.
#[derive(Clone, Debug, Default)]
struct ChunkArt {
    instances: Vec<Instance>,
    models: Vec<Placed>,
    /// Grass and the like, drawn only near the hero.
    undergrowth: Vec<Placed>,
    /// What glows enough to light what is near it.
    lights: Vec<PointLight>,
}

/// How a biome's trees look: how many of its broadleaved trees are
/// birches, and the colours their leaves and a spruce's needles turn.
struct Canopy {
    birch: f32,
    broadleaf_leaves: &'static [[f32; 3]],
    birch_leaves: &'static [[f32; 3]],
    needles: [f32; 3],
}

/// The colours leaves turn.
mod leaf {
    pub const GREEN: [f32; 3] = [0.42, 0.62, 0.2];
    pub const DEEP_GREEN: [f32; 3] = [0.3, 0.48, 0.16];
    pub const LIGHT_GREEN: [f32; 3] = [0.58, 0.72, 0.26];
    pub const GOLD: [f32; 3] = [0.9, 0.68, 0.18];
    pub const ORANGE: [f32; 3] = [0.92, 0.45, 0.1];
    pub const RED: [f32; 3] = [0.75, 0.2, 0.08];
    pub const NEEDLES: [f32; 3] = [0.26, 0.42, 0.24];
}

/// The forest is in its autumn colours; the rest is still green.
fn canopy(biome: Biome) -> Canopy {
    match biome {
        Biome::Forest => Canopy {
            birch: 0.35,
            broadleaf_leaves: &[leaf::GREEN, leaf::GOLD, leaf::ORANGE, leaf::ORANGE, leaf::RED],
            birch_leaves: &[leaf::GOLD, leaf::GOLD, leaf::LIGHT_GREEN],
            needles: leaf::NEEDLES,
        },
        Biome::Meadow => Canopy {
            birch: 0.2,
            broadleaf_leaves: &[leaf::GREEN, leaf::GREEN, leaf::DEEP_GREEN, leaf::LIGHT_GREEN],
            birch_leaves: &[leaf::LIGHT_GREEN],
            needles: leaf::NEEDLES,
        },
        Biome::Hills => Canopy {
            birch: 0.5,
            broadleaf_leaves: &[leaf::GREEN, leaf::GOLD, leaf::LIGHT_GREEN],
            birch_leaves: &[leaf::GOLD, leaf::LIGHT_GREEN],
            needles: leaf::NEEDLES,
        },
        Biome::Marsh => Canopy {
            birch: 0.6,
            broadleaf_leaves: &[leaf::DEEP_GREEN, leaf::GREEN],
            birch_leaves: &[leaf::LIGHT_GREEN, leaf::GREEN],
            needles: leaf::DEEP_GREEN,
        },
        // Snow dusts the needles pale.
        Biome::Snow => Canopy {
            birch: 0.8,
            broadleaf_leaves: &[leaf::GOLD],
            birch_leaves: &[leaf::GOLD],
            needles: [0.62, 0.74, 0.7],
        },
    }
}

/// A cave's own colours: its spires' rock, how they are finished, and its
/// crystals' glow.
fn cave_colors(theme: Theme) -> ([f32; 3], Material, [f32; 3]) {
    match theme {
        Theme::LavaCave => ([0.16, 0.1, 0.09], Material::Ember, [1.0, 0.42, 0.08]),
        Theme::IceCave => ([0.7, 0.86, 1.0], Material::Water, [0.4, 0.85, 1.0]),
        _ => ([0.3, 0.27, 0.29], Material::Stone, [0.72, 0.35, 1.0]),
    }
}

fn chunk_art(c: &Chunk) -> ChunkArt {
    let mut art = ChunkArt {
        undergrowth: undergrowth::grow(c, land_tile(c)),
        ..ChunkArt::default()
    };
    // The chunk's own land, so what lies on its far edges stands on it
    // before the next chunk arrives.
    let ground = |p: Vec2| Vec3::new(p.x, c.height(p), p.y);
    if let Some((pool, level)) = c.pool {
        // One sheet over the whole chunk: the land hides it wherever it
        // stands above the surface.
        let (color, material) = match pool {
            game::world::Pool::Water => ([0.16, 0.34, 0.42], Material::Water),
            game::world::Pool::Lava => ([1.0, 0.36, 0.06], Material::Glow),
        };
        let o = c.key.center();
        art.instances.push(shape(
            Shape::Box,
            Vec3::new(o.x, level - 0.05, o.y),
            Vec3::new(game::world::CHUNK, 0.1, game::world::CHUNK),
            0.0,
            color,
            material,
        ));
    }
    for p in &c.props {
        let at = ground(p.pos);
        let s = Vec3::new(p.size.x, p.size.y, p.size.z);
        match p.kind {
            PropKind::Tree(v) | PropKind::Pine(v) => {
                let canopy = canopy(c.biome);
                let roll = undergrowth::roll(p.pos);
                let species = match p.kind {
                    PropKind::Pine(_) => TreeKind::Spruce,
                    _ if roll[0] < canopy.birch => TreeKind::Birch,
                    _ => TreeKind::Broadleaf,
                };
                let leaves = match species {
                    TreeKind::Birch => canopy.birch_leaves,
                    TreeKind::Broadleaf => canopy.broadleaf_leaves,
                    TreeKind::Spruce => &[canopy.needles][..],
                };
                let mut placed = Placed::new(Model::tree(species, v.wrapping_add((roll[1] * 255.0) as u8)), at, p.yaw, Vec3::splat(s.x));
                placed.tint = leaves[(roll[2] * leaves.len() as f32) as usize % leaves.len()];
                art.models.push(placed);
            }
            PropKind::Bush => art.models.push(Placed::new(Model::Bush, at, p.yaw, Vec3::splat(s.x))),
            PropKind::FlowerBush => art.models.push(Placed::new(Model::FlowerBush, at, p.yaw, Vec3::splat(s.x))),
            PropKind::Rock(v) => {
                let m = [Model::RockA, Model::RockB, Model::RockC][usize::from(v % 3)];
                art.models.push(Placed::new(m, at, p.yaw, Vec3::splat(s.x)));
            }
            PropKind::House(stage) => house(&mut art, at, s, stage),
            PropKind::Post(stage) if stage.stone() => {
                // A stretch of dressed stone, its yaw facing out of town,
                // a merlon on every other block.
                let block = Vec3::new(s.z, s.y, s.x);
                art.instances
                    .push(shape(Shape::Box, at + Vec3::Y * (s.y / 2.0), block, p.yaw, STONE, Material::Stone));
                art.instances.push(shape(
                    Shape::Box,
                    at + Vec3::Y * (s.y + 0.3) + lightrender::facing(p.yaw) * (s.x * 0.25),
                    Vec3::new(s.z * 0.5, 0.6, s.x * 0.5),
                    p.yaw,
                    STONE,
                    Material::Stone,
                ));
            }
            PropKind::Post(_) => {
                art.instances.push(shape(
                    Shape::Cylinder,
                    at + Vec3::Y * (s.y / 2.0),
                    Vec3::new(s.x, s.y, s.x),
                    0.0,
                    [0.45, 0.32, 0.2],
                    Material::Bark,
                ));
                art.instances.push(shape(
                    Shape::Cone,
                    at + Vec3::Y * (s.y + 0.2),
                    Vec3::new(s.x, 0.4, s.x),
                    0.0,
                    [0.45, 0.32, 0.2],
                    Material::Wood,
                ));
            }
            PropKind::Tower => {
                art.instances
                    .push(shape(Shape::Cylinder, at + Vec3::Y * (s.y / 2.0), s, 0.0, STONE, Material::Stone));
                // A jutting parapet, then a slate cap.
                art.instances.push(shape(
                    Shape::Cylinder,
                    at + Vec3::Y * (s.y + 0.4),
                    Vec3::new(s.x + 0.5, 0.8, s.z + 0.5),
                    0.0,
                    STONE,
                    Material::Stone,
                ));
                art.instances.push(shape(
                    Shape::Cone,
                    at + Vec3::Y * (s.y + 0.8 + s.x * 0.6),
                    Vec3::new(s.x + 0.7, s.x * 1.2, s.z + 0.7),
                    0.0,
                    SLATE,
                    Material::Tile,
                ));
            }
            PropKind::RobeRack => robe_rack(&mut art, at, p.yaw),
            PropKind::Pillar => art.instances.push(shape(
                Shape::Cylinder,
                at + Vec3::Y * (s.y / 2.0),
                Vec3::new(1.0, s.y, 1.0),
                p.yaw,
                [0.7, 0.68, 0.62],
                Material::Stone,
            )),
            PropKind::Campfire => {
                for i in 0..6 {
                    let a = i as f32 / 6.0 * std::f32::consts::TAU;
                    art.instances.push(shape(
                        Shape::Blob,
                        at + lightrender::facing(a) * 0.55 + Vec3::Y * 0.1,
                        Vec3::splat(0.3),
                        a,
                        [0.5, 0.48, 0.45],
                        Material::Stone,
                    ));
                }
                art.instances.push(shape(
                    Shape::Cone,
                    at + Vec3::Y * 0.4,
                    Vec3::new(0.6, 0.8, 0.6),
                    0.0,
                    [1.0, 0.5, 0.1],
                    Material::Glow,
                ));
            }
            PropKind::Stall => {
                art.instances.push(shape(
                    Shape::Box,
                    at + Vec3::Y * 0.5,
                    Vec3::new(s.x, 1.0, s.z),
                    p.yaw,
                    [0.5, 0.33, 0.2],
                    Material::Wood,
                ));
                art.instances.push(shape(
                    Shape::Prism,
                    at + Vec3::Y * 2.3,
                    Vec3::new(s.x + 0.4, 0.6, s.z + 0.6),
                    p.yaw + std::f32::consts::FRAC_PI_2,
                    [0.85, 0.3, 0.25],
                    Material::Fabric,
                ));
                for dx in [-1.0, 1.0] {
                    let side = Quat::from_rotation_y(p.yaw) * Vec3::new(dx * s.x / 2.0, 0.0, 0.0);
                    art.instances
                        .push(along(at + side, at + side + Vec3::Y * 2.1, 0.1, [0.4, 0.27, 0.15], Material::Wood));
                }
            }
            PropKind::Anvil => {
                art.instances.push(shape(
                    Shape::Box,
                    at + Vec3::Y * 0.35,
                    Vec3::new(0.5, 0.7, 0.4),
                    p.yaw,
                    [0.3, 0.3, 0.32],
                    Material::Metal,
                ));
                art.instances.push(shape(
                    Shape::Box,
                    at + Vec3::Y * 0.78,
                    Vec3::new(1.0, 0.16, 0.36),
                    p.yaw,
                    [0.25, 0.25, 0.27],
                    Material::Metal,
                ));
                art.instances.push(shape(
                    Shape::Blob,
                    at + Quat::from_rotation_y(p.yaw) * Vec3::new(1.4, 0.4, 0.0),
                    Vec3::new(1.0, 0.8, 1.0),
                    0.0,
                    [1.0, 0.42, 0.08],
                    Material::Glow,
                ));
            }
            PropKind::Waystone => {
                art.instances.push(shape(
                    Shape::Box,
                    at + Vec3::Y * 1.1,
                    Vec3::new(0.8, 2.2, 0.5),
                    0.3,
                    [0.6, 0.6, 0.62],
                    Material::Stone,
                ));
                art.instances.push(shape(
                    Shape::Torus,
                    at + Vec3::Y * 1.5,
                    Vec3::new(0.6, 0.6, 0.6),
                    0.3,
                    [0.35, 0.8, 1.0],
                    Material::Glow,
                ));
            }
            PropKind::Bones => {
                for i in 0..3 {
                    let a = p.yaw + i as f32 * 1.1;
                    art.instances.push(shape(
                        Shape::Capsule,
                        at + lightrender::facing(a) * 0.3 + Vec3::Y * 0.06,
                        Vec3::new(0.08, 0.25, 0.08),
                        a,
                        [0.9, 0.88, 0.8],
                        Material::Plain,
                    ));
                }
            }
            PropKind::Spire => {
                let (rock, finish, _) = cave_colors(c.theme);
                art.instances.push(shape(
                    Shape::Cone,
                    at + Vec3::Y * (1.6 * s.y),
                    Vec3::new(1.1 * s.x, 3.2 * s.y, 1.1 * s.x),
                    p.yaw,
                    rock,
                    finish,
                ));
            }
            PropKind::Crystal(v) => {
                let (_, _, glow) = cave_colors(c.theme);
                let shards = 3 + usize::from(v % 3);
                for i in 0..shards {
                    let a = p.yaw + i as f32 * 2.4;
                    let h = s.y * (0.9 + 0.35 * ((i * 7 + usize::from(v)) % 4) as f32);
                    let foot = at + lightrender::facing(a) * (0.25 * s.x) * (i.min(1) as f32);
                    let lean = lightrender::facing(a) * (0.35 * h) * (i.min(1) as f32);
                    art.instances.push(along(foot, foot + lean + Vec3::Y * h, 0.28 * s.x, glow, Material::Glow));
                }
                art.lights.push(PointLight {
                    pos: at + Vec3::Y * 1.2,
                    radius: 9.0,
                    color: glow,
                    intensity: 2.0,
                });
            }
            PropKind::Web => {
                let silk = [0.86, 0.86, 0.9];
                let mid = at + Vec3::Y * 1.4 * s.y;
                let r = 1.3 * s.x;
                let across = Quat::from_rotation_y(p.yaw);
                let spoke = |i: usize, k: f32| mid + across * (Vec3::new((i as f32 * 0.785).cos(), (i as f32 * 0.785).sin(), 0.0) * r * k);
                for i in 0..8 {
                    art.instances.push(along(mid, spoke(i, 1.0), 0.02, silk, Material::Plain));
                    for k in [0.35, 0.65, 0.95] {
                        art.instances.push(along(spoke(i, k), spoke(i + 1, k), 0.015, silk, Material::Plain));
                    }
                }
            }
            PropKind::Reed => {
                for i in 0..5 {
                    let a = p.yaw + i as f32 * 1.3;
                    let foot = at + lightrender::facing(a) * (0.2 + 0.08 * i as f32);
                    let tip = foot + lightrender::facing(a) * 0.15 + Vec3::Y * (1.1 + 0.15 * i as f32) * s.y;
                    art.instances.push(along(foot, tip, 0.05, [0.42, 0.5, 0.22], Material::Foliage));
                }
            }
            // Drawn each frame: they change.
            PropKind::Gate { .. } | PropKind::Chest | PropKind::Ore(_) | PropKind::Log | PropKind::Shrine => {}
        }
    }
    art
}

/// Props whose look changes: gates open, chests empty, ore runs out.
fn live_props(map: &Map, c: &Chunk, opened: &std::collections::BTreeSet<(ChunkKey, u16)>, now_s: f32, out: &mut Vec<Instance>) {
    for (i, p) in c.props.iter().enumerate() {
        let at = ground(map, p.pos);
        let used = opened.contains(&(c.key, i as u16));
        match p.kind {
            PropKind::Gate { town } => {
                if map.gate_open(town) {
                    continue;
                }
                // One plank of the gate, broad across the gap.
                out.push(shape(
                    Shape::Box,
                    at + Vec3::Y * 1.5,
                    Vec3::new(0.75, 3.0, 0.3),
                    p.yaw,
                    [0.32, 0.22, 0.14],
                    Material::Wood,
                ));
                out.push(shape(
                    Shape::Box,
                    at + Vec3::Y * 3.05,
                    Vec3::new(0.78, 0.15, 0.32),
                    p.yaw,
                    [0.95, 0.2, 0.15],
                    Material::Glow,
                ));
            }
            PropKind::Chest => {
                let wood = if used { [0.3, 0.22, 0.15] } else { [0.55, 0.36, 0.18] };
                out.push(shape(Shape::Box, at + Vec3::Y * 0.3, Vec3::new(0.9, 0.6, 0.6), p.yaw, wood, Material::Wood));
                if !used {
                    out.push(shape(
                        Shape::Box,
                        at + Vec3::Y * 0.62,
                        Vec3::new(0.95, 0.08, 0.65),
                        p.yaw,
                        [1.0, 0.8, 0.25],
                        Material::Glow,
                    ));
                }
            }
            PropKind::Ore(m) => {
                let tint = ore_color(m);
                let s = if used { 0.6 } else { 1.0 };
                out.push(shape(
                    Shape::Blob,
                    at + Vec3::Y * 0.4 * s,
                    Vec3::new(1.2, 0.9, 1.1) * s,
                    p.yaw,
                    [0.45, 0.43, 0.42],
                    Material::Stone,
                ));
                if !used {
                    for k in 0..3 {
                        let a = k as f32 * 2.1 + p.yaw;
                        out.push(shape(
                            Shape::Sphere,
                            at + lightrender::facing(a) * 0.4 + Vec3::Y * 0.65,
                            Vec3::splat(0.18),
                            0.0,
                            tint,
                            Material::Glow,
                        ));
                    }
                }
            }
            PropKind::Log => {
                if used {
                    continue;
                }
                let d = lightrender::facing(p.yaw) * 1.1;
                out.push(along(at - d + Vec3::Y * 0.25, at + d + Vec3::Y * 0.25, 0.5, [0.42, 0.3, 0.18], Material::Bark));
            }
            PropKind::Shrine => {
                out.push(shape(
                    Shape::Cylinder,
                    at + Vec3::Y * 0.4,
                    Vec3::new(1.2, 0.8, 1.2),
                    0.0,
                    [0.62, 0.62, 0.66],
                    Material::Stone,
                ));
                let glow = if used { [0.2, 0.25, 0.3] } else { [0.4, 1.0, 0.85] };
                let bob = (now_s * 2.0).sin() * 0.12;
                out.push(shape(
                    Shape::Sphere,
                    at + Vec3::Y * (1.4 + bob),
                    Vec3::splat(0.5),
                    0.0,
                    glow,
                    if used { Material::Stone } else { Material::Glow },
                ));
            }
            _ => {}
        }
    }
}

pub fn ore_color(m: game::item::Material) -> [f32; 3] {
    use game::item::Material as M;
    match m {
        M::PigIron => [0.6, 0.55, 0.5],
        M::CloudIron => [0.85, 0.9, 1.0],
        M::BlackIron => [0.35, 0.3, 0.45],
        M::ColdCopper => [0.4, 0.85, 0.9],
        M::RedCopper => [1.0, 0.45, 0.25],
        M::DarkCrystal => [0.6, 0.3, 1.0],
        M::Hide => [0.6, 0.45, 0.3],
        M::Bone => [0.95, 0.93, 0.85],
        M::Wood => [0.5, 0.35, 0.2],
    }
}

/// The frame at `at` whose +X points along `dir`.
fn aimed(at: Vec3, dir: Vec3) -> Mat4 {
    let dir = dir.normalize_or(Vec3::Z);
    let side = dir.cross(Vec3::Y).normalize_or(Vec3::X);
    Mat4::from_translation(at) * Mat4::from_mat3(Mat3::from_cols(dir, side.cross(dir), side))
}

fn placed(place: Mat4, parts: Vec<Instance>) -> impl Iterator<Item = Instance> {
    parts.into_iter().map(move |i| Instance { model: place * i.model, ..i })
}

const STEEL: [f32; 3] = [0.82, 0.85, 0.9];
const IRON: [f32; 3] = [0.32, 0.33, 0.36];
const GROOVE: [f32; 3] = [0.42, 0.45, 0.52];
const WOOD: [f32; 3] = [0.45, 0.28, 0.14];
const DARK: [f32; 3] = [0.16, 0.17, 0.19];
const GOLD: [f32; 3] = [0.95, 0.7, 0.28];
const BRASS: [f32; 3] = [0.8, 0.6, 0.32];
const COPPER: [f32; 3] = [0.85, 0.45, 0.25];
const LEATHER: [f32; 3] = [0.34, 0.19, 0.1];

/// A `shape` at `at` whose own X and Y axes lie along unit, perpendicular
/// `x` and `y`, scaled to `size` along its own axes.
fn part(shape: Shape, at: Vec3, x: Vec3, y: Vec3, size: Vec3, color: [f32; 3], m: Material) -> Instance {
    let z = x.cross(y);
    Instance {
        model: Mat4::from_cols((x * size.x).extend(0.0), (y * size.y).extend(0.0), (z * size.z).extend(0.0), at.extend(1.0)),
        ..Instance::new(shape, Vec3::ZERO, Vec3::ONE, 0.0, color)
    }
    .with_material(m)
}

fn block(at: Vec3, size: Vec3, color: [f32; 3], m: Material) -> Instance {
    shape(Shape::Box, at, size, 0.0, color, m)
}

/// A double-edged blade along X from `a` to `b`: a diamond in section,
/// `width` across its edges on Z and `thick` through its flats on Y.
fn diamond(a: f32, b: f32, width: f32, thick: f32, color: [f32; 3], m: Material) -> [Instance; 2] {
    let half = |edge: Vec3| {
        let at = Vec3::new((a + b) / 2.0, 0.0, 0.0) + edge * width / 4.0;
        part(Shape::Prism, at, Vec3::Y, edge, Vec3::new(thick, width / 2.0, b - a), color, m)
    };
    [half(Vec3::Z), half(-Vec3::Z)]
}

/// A point along X from its base at `a` to its tip at `b`, `width` across
/// on Z and `thick` on Y.
fn point(a: f32, b: f32, width: f32, thick: f32, color: [f32; 3], m: Material) -> Instance {
    let (x, length) = if b > a { (Vec3::Z, b - a) } else { (-Vec3::Z, a - b) };
    part(
        Shape::Cone,
        Vec3::X * (a + b) / 2.0,
        x,
        Vec3::X * (b - a).signum(),
        Vec3::new(width, length, thick),
        color,
        m,
    )
}

/// A long gun's pistol grip, wrapped by the hand at the origin.
fn pistol_grip(color: [f32; 3], m: Material) -> Instance {
    rod(Vec3::new(0.018, 0.048, 0.0), Vec3::new(-0.018, -0.048, 0.0), [0.027, 0.03], color, m)
}

/// A bow in the left hand's frame: limbs up and down Y, the string toward
/// the archer on -X, pulled back to `nock` if it is drawn.
fn bow(nock: Option<Vec3>) -> Vec<Instance> {
    let limb = [
        Vec3::new(0.018, 0.072, 0.0),
        Vec3::new(-0.03, 0.252, 0.0),
        Vec3::new(-0.084, 0.372, 0.0),
        Vec3::new(-0.054, 0.45, 0.0),
    ];
    let widths = [0.045, 0.034, 0.024];
    let mut parts = vec![
        block(Vec3::ZERO, Vec3::new(0.033, 0.102, 0.03), LEATHER, Material::Fabric),
        block(Vec3::new(0.018, 0.0, 0.0), Vec3::new(0.024, 0.192, 0.0252), [0.28, 0.14, 0.08], Material::Wood),
    ];
    for flip in [1.0, -1.0] {
        let p = limb.map(|v| v * Vec3::new(1.0, flip, 1.0));
        for (i, w) in widths.into_iter().enumerate() {
            // Each piece runs on past its joints so the bends close up.
            let d = (p[i + 1] - p[i]).normalize() * w / 2.0;
            parts.push(along(p[i] - d, p[i + 1] + d, w, [0.5, 0.25, 0.12], Material::Wood));
        }
        parts.push(shape(Shape::Sphere, p[3], Vec3::splat(0.024), 0.0, GOLD, Material::Metal));
    }
    let tips = [limb[3], limb[3] * Vec3::new(1.0, -1.0, 1.0)];
    let string = [0.94, 0.9, 0.8];
    match nock {
        None => parts.push(along(tips[0], tips[1], 0.0048, string, Material::Plain)),
        Some(n) => parts.extend(tips.map(|t| along(t, n, 0.0048, string, Material::Plain))),
    }
    parts
}

/// From this grade up, a blade or head is forged with glowing cracks.
const EMBER_FROM: Grade = Grade::Superior;

/// A weapon of `grade` in shapes, in its own frame: grip at the origin,
/// pointing along +X. A blade's flats face Y and its edge leads on +Z; a
/// gun's top is +Y. Heroes hold the baked models in the same frame; loot
/// and turrets are drawn from these.
pub fn weapon_parts(base: Base, grade: Grade) -> Vec<Instance> {
    let (x, y, z) = (Vec3::X, Vec3::Y, Vec3::Z);
    let edge = if grade >= EMBER_FROM { Material::Ember } else { Material::Metal };
    let bar = |a: f32, b: f32, w: f32, col: [f32; 3], m: Material| along(x * a, x * b, w, col, m);
    let barrel = |a: f32, b: f32, high: f32, w: f32, col: [f32; 3]| along(Vec3::new(a, high, 0.0), Vec3::new(b, high, 0.0), w, col, Material::Metal);
    let band = |at: Vec3, across: f32, col: [f32; 3]| part(Shape::Torus, at, z, x, Vec3::new(across, 0.072, across), col, Material::Metal);
    match base {
        Base::Sword => [
            shape(Shape::Sphere, x * -0.12, Vec3::splat(0.045), 0.0, GOLD, Material::Metal),
            band(x * -0.099, 0.033, GOLD),
            bar(-0.102, 0.018, 0.0252, LEATHER, Material::Fabric),
            part(Shape::Capsule, x * 0.03, x, z, Vec3::new(0.03, 0.078, 0.027), GOLD, Material::Metal),
            block(x * 0.03, Vec3::new(0.039, 0.033, 0.048), GOLD, Material::Metal),
            shape(Shape::Sphere, x * 0.03, Vec3::new(0.024, 0.042, 0.024), 0.0, [0.3, 0.55, 1.0], Material::Glow),
            point(0.516, 0.642, 0.0516, 0.0144, STEEL, edge),
            block(x * 0.24, Vec3::new(0.348, 0.0147, 0.0072), GROOVE, edge),
        ]
        .into_iter()
        .chain(diamond(0.042, 0.516, 0.0516, 0.0144, STEEL, edge))
        .collect(),
        Base::Axe => vec![
            bar(-0.18, 0.5, 0.03, WOOD, Material::Wood),
            bar(-0.156, 0.036, 0.0348, LEATHER, Material::Fabric),
            band(x * 0.33, 0.042, GOLD),
            shape(Shape::Sphere, x * -0.186, Vec3::splat(0.042), 0.0, IRON, Material::Metal),
            block(x * 0.42, Vec3::new(0.08, 0.042, 0.05), IRON, edge),
            part(Shape::Cylinder, Vec3::new(0.42, 0.0, 0.11), x, y, Vec3::new(0.21, 0.014, 0.06), STEEL, edge),
            part(Shape::Prism, Vec3::new(0.42, 0.0, 0.065), x, -z, Vec3::new(0.2, 0.09, 0.022), IRON, edge),
            part(Shape::Cone, Vec3::new(0.42, 0.0, -0.06), x, -z, Vec3::new(0.036, 0.078, 0.03), IRON, edge),
            point(0.49, 0.55, 0.036, 0.036, IRON, edge),
        ],
        Base::Blade => {
            let (spine, wide, thick) = (-0.02, 0.058, 0.016);
            // A clipped point: the full-width blade runs to `clip`, then
            // its edge sweeps straight up to a tip on the spine.
            let (clip, tip) = (0.46, 0.13);
            vec![
                part(Shape::Torus, x * -0.132, x, y, Vec3::new(0.054, 0.042, 0.054), GOLD, Material::Metal),
                part(
                    Shape::Cone,
                    Vec3::new(-0.2, 0.0, -0.012),
                    Vec3::new(0.27, 0.0, 0.96),
                    Vec3::new(0.96, 0.0, -0.27),
                    Vec3::new(0.04, 0.12, 0.03),
                    [0.8, 0.1, 0.08],
                    Material::Fabric,
                ),
                bar(-0.108, 0.024, 0.024, [0.12, 0.1, 0.1], Material::Fabric),
                part(Shape::Cylinder, x * 0.033, z, x, Vec3::new(0.08, 0.0132, 0.054), GOLD, Material::Metal),
                block(x * 0.048, Vec3::new(0.018, 0.0192, 0.036), GOLD, Material::Metal),
                part(
                    Shape::Prism,
                    Vec3::new((0.04 + clip) / 2.0, 0.0, spine + wide / 2.0),
                    y,
                    z,
                    Vec3::new(thick, wide, clip - 0.04),
                    STEEL,
                    edge,
                ),
                part(
                    Shape::Prism,
                    Vec3::new(clip, 0.0, spine + wide / 2.0),
                    x,
                    z,
                    Vec3::new(tip * 2.0, wide, thick * 0.7),
                    STEEL,
                    edge,
                ),
                block(Vec3::new(0.24, 0.0, spine + 0.006), Vec3::new(0.36, thick * 1.05, 0.005), GROOVE, edge),
            ]
        }
        Base::Wrench => vec![
            part(Shape::Torus, x * -0.13, x, y, Vec3::new(0.075, 0.08, 0.075), STEEL, Material::Metal),
            block(x * -0.018, Vec3::new(0.156, 0.027, 0.0432), [0.95, 0.45, 0.1], Material::Fabric),
            block(x * 0.18, Vec3::new(0.42, 0.02, 0.036), STEEL, Material::Metal),
            block(x * 0.2, Vec3::new(0.2, 0.022, 0.009), [0.35, 0.9, 1.0], Material::Glow),
            block(x * 0.41, Vec3::new(0.05, 0.024, 0.12), STEEL, edge),
            block(Vec3::new(0.465, 0.0, 0.043), Vec3::new(0.08, 0.024, 0.034), STEEL, edge),
            block(Vec3::new(0.465, 0.0, -0.043), Vec3::new(0.08, 0.024, 0.034), STEEL, edge),
        ],
        Base::Staff => {
            let crystal = [0.55, 1.0, 0.82];
            let mut parts = vec![
                point(-0.54, -0.6, 0.033, 0.033, BRASS, Material::Metal),
                bar(-0.552, 0.6, 0.0276, [0.5, 0.33, 0.2], Material::Bark),
                bar(-0.072, 0.096, 0.0336, [0.86, 0.82, 0.68], Material::Fabric),
                bar(0.576, 0.63, 0.048, GOLD, Material::Metal),
                point(0.726, 0.648, 0.078, 0.078, crystal, Material::Glow),
                point(0.726, 0.876, 0.078, 0.078, crystal, Material::Glow),
            ];
            for k in 0..3 {
                let around = Quat::from_rotation_x(k as f32 * std::f32::consts::TAU / 3.0);
                let at = |along: f32, out: f32| x * along + around * (y * out);
                parts.push(along(at(0.612, 0.018), at(0.72, 0.06), 0.0132, GOLD, Material::Metal));
                parts.push(along(at(0.72, 0.06), at(0.816, 0.027), 0.0108, GOLD, Material::Metal));
            }
            parts
        }
        Base::Bow => bow(None),
        Base::Gun => vec![
            pistol_grip(WOOD, Material::Wood),
            block(Vec3::new(0.048, 0.06, 0.0), Vec3::new(0.18, 0.048, 0.036), DARK, Material::Metal),
            part(
                Shape::Torus,
                Vec3::new(0.03, 0.024, 0.0),
                x,
                z,
                Vec3::new(0.042, 0.036, 0.03),
                DARK,
                Material::Metal,
            ),
            barrel(0.12, 0.444, 0.069, 0.0192, IRON),
            block(Vec3::new(0.21, 0.048, 0.0), Vec3::new(0.168, 0.03, 0.0396), WOOD, Material::Wood),
            barrel(0.432, 0.468, 0.069, 0.03, BRASS),
            rod(
                Vec3::new(-0.036, 0.054, 0.0),
                Vec3::new(-0.252, 0.012, 0.0),
                [0.03, 0.051],
                WOOD,
                Material::Wood,
            ),
            block(Vec3::new(-0.258, 0.012, 0.0), Vec3::new(0.015, 0.06, 0.033), DARK, Material::Metal),
            block(Vec3::new(0.072, 0.093, 0.0), Vec3::new(0.03, 0.021, 0.015), DARK, Material::Metal),
            barrel(0.006, 0.138, 0.111, 0.0252, DARK),
            part(
                Shape::Cylinder,
                Vec3::new(0.003, 0.111, 0.0),
                z,
                x,
                Vec3::new(0.0204, 0.006, 0.0204),
                [1.0, 0.3, 0.15],
                Material::Glow,
            ),
        ],
        Base::MachineGun => vec![
            pistol_grip(DARK, Material::Metal),
            block(Vec3::new(0.072, 0.06, 0.0), Vec3::new(0.252, 0.066, 0.048), DARK, Material::Metal),
            barrel(0.198, 0.48, 0.066, 0.048, IRON),
            band(Vec3::new(0.288, 0.066, 0.0), 0.057, DARK),
            band(Vec3::new(0.396, 0.066, 0.0), 0.057, DARK),
            barrel(0.48, 0.6, 0.066, 0.0216, DARK),
            barrel(0.588, 0.636, 0.066, 0.0348, IRON),
            part(
                Shape::Cylinder,
                Vec3::new(0.12, -0.024, 0.0),
                x,
                z,
                Vec3::new(0.126, 0.06, 0.126),
                [0.48, 0.44, 0.3],
                Material::Metal,
            ),
            rod(
                Vec3::new(-0.048, 0.06, 0.0),
                Vec3::new(-0.252, 0.03, 0.0),
                [0.033, 0.06],
                [0.24, 0.25, 0.22],
                Material::Fabric,
            ),
            block(Vec3::new(-0.258, 0.03, 0.0), Vec3::new(0.018, 0.078, 0.036), DARK, Material::Metal),
            block(Vec3::new(0.03, 0.108, 0.0), Vec3::new(0.048, 0.03, 0.018), DARK, Material::Metal),
            shape(
                Shape::Sphere,
                Vec3::new(0.006, 0.114, 0.0),
                Vec3::splat(0.0132),
                0.0,
                [1.0, 0.2, 0.15],
                Material::Glow,
            ),
        ],
        Base::FlameThrower => vec![
            pistol_grip(DARK, Material::Metal),
            block(Vec3::new(0.06, 0.054, 0.0), Vec3::new(0.18, 0.048, 0.042), DARK, Material::Metal),
            part(
                Shape::Capsule,
                Vec3::new(0.024, 0.12, 0.0),
                z,
                x,
                Vec3::new(0.078, 0.072, 0.078),
                [0.75, 0.14, 0.08],
                Material::Metal,
            ),
            band(Vec3::new(0.024, 0.12, 0.0), 0.09, IRON),
            along(Vec3::new(-0.048, 0.12, 0.0), Vec3::new(-0.036, 0.03, 0.0), 0.018, DARK, Material::Fabric),
            barrel(0.144, 0.384, 0.054, 0.027, IRON),
            barrel(0.192, 0.336, 0.054, 0.045, BRASS),
            band(Vec3::new(0.228, 0.054, 0.0), 0.054, DARK),
            band(Vec3::new(0.3, 0.054, 0.0), 0.054, DARK),
            part(
                Shape::Cone,
                Vec3::new(0.402, 0.054, 0.0),
                -z,
                -x,
                Vec3::new(0.054, 0.048, 0.054),
                BRASS,
                Material::Metal,
            ),
            part(
                Shape::Cone,
                Vec3::new(0.444, 0.054, 0.0),
                z,
                x,
                Vec3::new(0.03, 0.048, 0.03),
                [1.0, 0.5, 0.12],
                Material::Glow,
            ),
            shape(
                Shape::Sphere,
                Vec3::new(0.423, 0.054, 0.0),
                Vec3::splat(0.024),
                0.0,
                [0.35, 0.55, 1.0],
                Material::Glow,
            ),
        ],
        Base::ArcGun => {
            let arc = [0.45, 0.9, 1.0];
            vec![
                pistol_grip(DARK, Material::Metal),
                block(Vec3::new(0.036, 0.06, 0.0), Vec3::new(0.18, 0.06, 0.048), [0.22, 0.26, 0.36], Material::Metal),
                along(Vec3::new(-0.114, 0.066, 0.0), Vec3::new(-0.048, 0.066, 0.0), 0.045, arc, Material::Glow),
                along(Vec3::new(0.12, 0.066, 0.0), Vec3::new(0.372, 0.066, 0.0), 0.018, arc, Material::Glow),
                band(Vec3::new(0.168, 0.066, 0.0), 0.078, COPPER),
                band(Vec3::new(0.228, 0.066, 0.0), 0.078, COPPER),
                band(Vec3::new(0.288, 0.066, 0.0), 0.078, COPPER),
                rod(Vec3::new(0.3, 0.102, 0.0), Vec3::new(0.42, 0.09, 0.0), [0.018, 0.012], DARK, Material::Metal),
                rod(Vec3::new(0.3, 0.03, 0.0), Vec3::new(0.42, 0.042, 0.0), [0.018, 0.012], DARK, Material::Metal),
                shape(Shape::Sphere, Vec3::new(0.426, 0.09, 0.0), Vec3::splat(0.021), 0.0, arc, Material::Glow),
                shape(Shape::Sphere, Vec3::new(0.426, 0.042, 0.0), Vec3::splat(0.021), 0.0, arc, Material::Glow),
            ]
        }
        Base::Railgun => vec![
            block(Vec3::new(0.1, 0.0, 0.0), Vec3::new(0.4, 0.12, 0.09), DARK, Material::Metal),
            block(Vec3::new(0.62, 0.04, 0.0), Vec3::new(0.7, 0.025, 0.05), STEEL, Material::Metal),
            block(Vec3::new(0.62, -0.04, 0.0), Vec3::new(0.7, 0.025, 0.05), STEEL, Material::Metal),
            bar(0.3, 0.95, 0.018, [0.45, 0.9, 1.0], Material::Glow),
        ],
        Base::RocketLauncher => vec![
            along(
                Vec3::new(-0.2, 0.08, 0.0),
                Vec3::new(0.65, 0.08, 0.0),
                0.16,
                [0.32, 0.36, 0.26],
                Material::Metal,
            ),
            along(Vec3::new(0.6, 0.08, 0.0), Vec3::new(0.7, 0.08, 0.0), 0.2, DARK, Material::Metal),
            block(Vec3::new(0.0, -0.06, 0.0), Vec3::new(0.06, 0.14, 0.05), DARK, Material::Metal),
        ],
        _ => Vec::new(),
    }
}

/// How a melee weapon cuts: the stretch of it, in its own frame, that
/// leaves a trail through a swing, and the trail's colour.
#[derive(Copy, Clone, Debug)]
struct Swipe {
    inner: Vec3,
    outer: Vec3,
    color: [f32; 3],
}

fn swipe(base: Base) -> Option<Swipe> {
    let s = |inner: Vec3, outer: Vec3, color| Some(Swipe { inner, outer, color });
    match base {
        Base::Sword => s(Vec3::X * 0.24, Vec3::X * 0.63, [0.6, 0.8, 1.0]),
        Base::Blade => s(Vec3::new(0.24, 0.0, 0.03), Vec3::new(0.56, 0.0, 0.0), [0.75, 0.9, 1.0]),
        Base::Axe => s(Vec3::new(0.33, 0.0, 0.13), Vec3::new(0.51, 0.0, 0.13), [1.0, 0.65, 0.35]),
        Base::Wrench => s(Vec3::new(0.25, 0.0, 0.0), Vec3::new(0.5, 0.0, 0.04), [0.35, 0.9, 1.0]),
        _ => None,
    }
}

/// The glowing streaks a blow leaves behind its edge: arcs traced by
/// points across `s` as `f`'s stroke carried them, the outermost longest
/// and thickest, each tapering to nothing behind the weapon.
fn trail(f: &Figure, s: Swipe, out: &mut Vec<Instance>) {
    const SEGMENTS: usize = 7;
    const SPAN: f32 = 0.3;
    let Hands::Stroke { kind, t } = f.pose.hands else {
        return;
    };
    let [from, _] = Stroke::CUT;
    if t <= from {
        return;
    }
    let blade = |t: f32| {
        let g = Figure {
            pose: Pose {
                hands: Hands::Stroke { kind, t: t.max(from) },
                ..f.pose
            },
            ..*f
        };
        (joint_at(&g, Joint::RightHand), figure::blade(&g))
    };
    for (across, reach, thick) in [(0.0, 1.0, 0.045), (0.4, 0.7, 0.028), (0.75, 0.45, 0.018)] {
        let p = s.outer.lerp(s.inner, across);
        let points: Vec<Vec3> = (0..=SEGMENTS)
            .map(|k| {
                let (h, m) = blade(t - SPAN * reach * k as f32 / SEGMENTS as f32);
                h + m * p
            })
            .collect();
        for (k, pair) in points.windows(2).enumerate() {
            let d = pair[1] - pair[0];
            if d.length() < 1e-3 {
                break;
            }
            let w = thick * (1.0 - (k as f32 + 0.5) / SEGMENTS as f32);
            let x = d.normalize();
            // Each piece overlaps the next so the arc reads as one stroke.
            let size = Vec3::new(d.length() * 1.6, w, w);
            out.push(part(
                Shape::Sphere,
                (pair[0] + pair[1]) / 2.0,
                x,
                x.any_orthonormal_vector(),
                size,
                s.color,
                Material::Glow,
            ));
        }
    }
}

/// A shield whose back rests at `at`, its face turned to `n`, point down.
fn shield(at: Vec3, n: Vec3, models: &mut Vec<Placed>) {
    let n = n.normalize();
    models.push(holding(Weapon::Shield, framed(at + n * 0.06, n, Vec3::Y), false));
}

/// The baked model of `base`. A bow has none: its string bends to the
/// drawing hand, so it stays in shapes.
fn weapon_model(base: Base) -> Option<Weapon> {
    Some(match base {
        Base::Sword => Weapon::Sword,
        Base::Axe => Weapon::Axe,
        Base::Blade => Weapon::Katana,
        Base::Shield => Weapon::Shield,
        Base::Staff => Weapon::Staff,
        Base::Gun => Weapon::Pistol,
        Base::MachineGun => Weapon::AssaultRifle,
        Base::Wrench => Weapon::Wrench,
        Base::FlameThrower => Weapon::FlameThrower,
        Base::ArcGun => Weapon::LightningGun,
        Base::Railgun => Weapon::Railgun,
        Base::RocketLauncher => Weapon::RocketLauncher,
        _ => return None,
    })
}

/// `weapon` in the frame `place`, whose origin is the hand.
fn holding(weapon: Weapon, place: Mat4, forged: bool) -> Placed {
    let (scale, turn, at) = place.to_scale_rotation_translation();
    Placed {
        scale,
        forged,
        ..Placed::held(weapon, at, turn)
    }
}

/// A round shield centred on `c`, its face toward `n`, painted in `paint`.
/// `across` is any unit direction in its face.
fn round_shield(c: Vec3, across: Vec3, n: Vec3, paint: [f32; 3]) -> Vec<Instance> {
    let up = across.cross(n);
    let mut parts = vec![
        part(
            Shape::Cylinder,
            c,
            across,
            n,
            Vec3::new(0.384, 0.027, 0.384),
            [0.48, 0.32, 0.18],
            Material::Wood,
        ),
        part(
            Shape::Cylinder,
            c + n * 0.012,
            across,
            n,
            Vec3::new(0.276, 0.006, 0.276),
            paint,
            Material::Plain,
        ),
        part(Shape::Ring, c, across, n, Vec3::new(0.396, 0.39, 0.396), IRON, Material::Metal),
        part(Shape::Sphere, c + n * 0.015, across, n, Vec3::new(0.102, 0.066, 0.102), STEEL, Material::Metal),
    ];
    for k in 0..4 {
        let a = (k as f32 + 0.5) * std::f32::consts::FRAC_PI_2;
        let at = c + n * 0.0144 + (across * a.cos() + up * a.sin()) * 0.165;
        parts.push(shape(Shape::Sphere, at, Vec3::splat(0.018), 0.0, BRASS, Material::Metal));
    }
    parts
}

/// An aura near a weapon's tip, `tip` along its frame's X, brighter as
/// `glow` nears `MAX_GLOW`. Divine work burns gold, spirit work violet.
fn weapon_aura(tip: f32, glow: u8) -> Vec<Instance> {
    if glow == 0 {
        return Vec::new();
    }
    let tip = tip.max(0.3);
    let t = f32::from(glow) / f32::from(game::item::MAX_GLOW);
    let color = if glow >= 5 { [1.0, 0.8, 0.3] } else { [0.85, 0.5, 1.0] };
    let mut out = vec![shape(Shape::Sphere, Vec3::X * tip, Vec3::splat(0.08 + 0.14 * t), 0.0, color, Material::Glow)];
    if glow >= 5 {
        out.push(shape(
            Shape::Torus,
            Vec3::X * (tip * 0.6),
            Vec3::splat(0.1 + 0.12 * t),
            0.0,
            color,
            Material::Glow,
        ));
    }
    out
}

/// A wind fire wheel under each of `f`'s feet, spinning and burning, and
/// the glow they throw.
fn fire_wheels(f: &Figure, now_s: f32, out: &mut Vec<Instance>) -> Option<PointLight> {
    if f.pose.fallen > 0.5 || f.pose.swim > 0.5 {
        return None;
    }
    let ahead = lightrender::facing(f.yaw);
    let right = ahead.cross(Vec3::Y);
    let mut mid = Vec3::ZERO;
    for foot in [Joint::LeftFoot, Joint::RightFoot] {
        // Under the sole, a little behind the ankle so the wheel rolls
        // beneath the whole foot.
        let at = joint_at(f, foot) - Vec3::Y * ANKLE + ahead * 0.04;
        mid += at / 2.0;
        let frame = Mat4::from_cols(ahead.extend(0.0), Vec3::Y.extend(0.0), right.extend(0.0), at.extend(1.0));
        out.extend(placed(frame, loot::fire_wheel(-now_s * 14.0, now_s)));
    }
    Some(PointLight {
        pos: mid + Vec3::Y * loot::WHEEL,
        radius: 4.0,
        color: [1.0, 0.5, 0.15],
        intensity: 1.8,
    })
}

/// How high a figure's foot joint stands over its sole.
const ANKLE: f32 = 0.08;

/// Where `j` of `f` is in the world.
fn joint_at(f: &Figure, j: Joint) -> Vec3 {
    figure::joint(f, j).map_or(f.feet, |a| a.translation.into())
}

/// Where `j` of `f` is, and its own frame turned as the body has turned it
/// from standing: +Z ahead, +X its left.
fn torso(f: &Figure, j: Joint) -> (Vec3, Mat3) {
    let rest = Figure { pose: Pose::default(), ..*f };
    let turned = match (figure::joint(f, j), figure::joint(&rest, j)) {
        (Some(now), Some(then)) => Mat3::from(now.matrix3) * Mat3::from(then.matrix3).inverse(),
        _ => Mat3::IDENTITY,
    };
    (joint_at(f, j), turned * Mat3::from_rotation_y(f.yaw))
}

/// The frame at `at` whose +X lies along `x` and whose +Y lies as near
/// `y` as it can.
fn framed(at: Vec3, x: Vec3, y: Vec3) -> Mat4 {
    let x = x.normalize();
    let y = y.reject_from_normalized(x).normalize();
    Mat4::from_translation(at) * Mat4::from_mat3(Mat3::from_cols(x, y, x.cross(y)))
}

/// Where `base` rides when it is not in hand, in the frame of the joint it
/// hangs from: its grip, the way it points from there, and the way its
/// flats or its top face.
fn slung(base: Base) -> (Joint, Vec3, Vec3, Vec3) {
    let out_back = -Vec3::Z;
    match gait::sling(base) {
        // Limbs across the back from over the left shoulder, outside the
        // quiver.
        Sling::LeftShoulder => (Joint::Chest, Vec3::new(0.0, 0.0, -0.15), Vec3::new(-1.0, 0.5, 0.0), Vec3::new(0.5, 1.0, 0.0)),
        Sling::Hip => (Joint::Hips, Vec3::new(-0.12, 0.0, 0.02), Vec3::new(0.0, -1.0, 0.2), Vec3::new(-1.0, 0.0, 0.0)),
        // Hilt up behind the right shoulder, blade down to the left hip.
        Sling::RightShoulder if !base.ranged() => (Joint::Chest, Vec3::new(-0.08, 0.15, -0.13), Vec3::new(0.45, -1.0, 0.0), out_back),
        // Muzzle or head up behind the right shoulder.
        Sling::RightShoulder => (Joint::Chest, Vec3::new(0.02, -0.02, -0.12), Vec3::new(-0.45, 1.0, 0.0), out_back),
    }
}

/// A quiver on the right of the back, fletchings showing over the
/// shoulder.
fn quiver(f: &Figure, out: &mut Vec<Instance>) {
    let (chest, turn) = torso(f, Joint::Chest);
    let p = |v: Vec3| chest + turn * v;
    let (bottom, top) = (p(Vec3::new(0.02, -0.3, -0.07)), p(Vec3::new(-0.06, 0.13, -0.09)));
    out.push(along(bottom, top, 0.06, LEATHER, Material::Fabric));
    out.push(along(top - (top - bottom) * 0.04, top, 0.066, GOLD, Material::Metal));
    let up = (top - bottom).normalize();
    for k in 0..3 {
        let off = turn * Vec3::new(0.014 * (k as f32 - 1.0), 0.0, 0.01 * (k % 2) as f32);
        out.extend(arrow(top + up * (0.06 + 0.012 * k as f32) + off, -up));
    }
}

/// What a hero figure holds and how, as `hold` says, and the light a forged
/// blade's cracks throw. Weapons with a baked model go to `models`, the rest
/// to `out`.
pub fn held(
    f: &Figure,
    weapon: Option<(Base, Grade)>,
    glow: u8,
    shielded: bool,
    hold: Hold,
    out: &mut Vec<Instance>,
    models: &mut Vec<Placed>,
) -> Option<PointLight> {
    if f.pose.fallen > 0.5 {
        return None;
    }
    let (chest, turn) = torso(f, Joint::Chest);
    let ahead = lightrender::facing(f.yaw);
    let right = ahead.cross(Vec3::Y);
    if shielded && hold.drawn {
        shield(joint_at(f, Joint::LeftHand) + Vec3::Y * 0.03, ahead - right * 0.35, models);
    } else if shielded {
        shield(chest + turn * Vec3::new(0.0, -0.02, -0.09), turn * -Vec3::Z, models);
    }
    let (w, grade) = weapon?;
    if w == Base::Bow {
        quiver(f, out);
    }
    let place = match (w, swipe(w)) {
        _ if !hold.drawn => {
            let (j, at, x, y) = slung(w);
            let (from, turn) = torso(f, j);
            framed(from + turn * at, turn * x, turn * y)
        }
        (Base::Bow, _) => {
            bow_in_hand(f, hold.arrow, out);
            return None;
        }
        (_, Some(s)) => {
            trail(f, s, out);
            Mat4::from_translation(joint_at(f, Joint::RightHand)) * Mat4::from_mat3(figure::blade(f))
        }
        (Base::Staff, _) => {
            let lean = if hold.swing.is_some() { 0.6 } else { 0.12 };
            aimed(joint_at(f, Joint::RightHand), Vec3::Y + ahead * lean + right * 0.06)
        }
        // A gun fires from the hip and is carried muzzle up, which from
        // the camera behind shows its length rather than its end.
        _ if hold.swing.is_some() => aimed(joint_at(f, Joint::RightHand), ahead),
        _ => aimed(joint_at(f, Joint::RightHand), ahead * 0.35 + Vec3::Y * 0.9 + right * 0.15),
    };
    let forged = swipe(w).is_some() && grade >= EMBER_FROM;
    let tip = match weapon_model(w) {
        Some(m) => {
            models.push(holding(m, place, forged));
            Model::Weapon(m).bounds().1.x
        }
        None => {
            let parts = weapon_parts(w, grade);
            let tip = parts.iter().map(|p| p.model.w_axis.x).fold(0.0, f32::max);
            out.extend(placed(place, parts));
            tip
        }
    };
    out.extend(placed(place, weapon_aura(tip, glow)));
    let s = swipe(w).filter(|_| forged)?;
    Some(PointLight {
        pos: place.transform_point3((s.inner + s.outer) / 2.0),
        radius: 0.7,
        color: [1.0, 0.42, 0.1],
        intensity: 1.0,
    })
}

/// A bow in the left hand, its string bent to the string hand while an
/// arrow is on it, and the arrow wherever `arrow` has it.
fn bow_in_hand(f: &Figure, arrow_at: Arrow, out: &mut Vec<Instance>) {
    let place = aimed(joint_at(f, Joint::LeftHand), lightrender::facing(f.yaw));
    let string_hand = joint_at(f, Joint::RightHand);
    let pulled = place.inverse().transform_point3(string_hand);
    let nock = (arrow_at == Arrow::Nocked).then_some(pulled);
    out.extend(placed(place, bow(nock)));
    match arrow_at {
        Arrow::None => {}
        Arrow::Nocked => {
            let grip = place.transform_point3(Vec3::new(0.012, 0.018, 0.0));
            out.extend(arrow(string_hand, grip - string_hand));
        }
        Arrow::Fetched(t) => {
            let (_, turn) = torso(f, Joint::Chest);
            let drawn = turn * Vec3::new(0.15, -1.0, 0.1);
            let to_bow = joint_at(f, Joint::LeftHand) - string_hand;
            out.extend(arrow(string_hand, drawn.lerp(to_bow.normalize_or(drawn), t)));
        }
    }
}

/// An arrow from its nock at `nock`, pointing along `dir`.
fn arrow(nock: Vec3, dir: Vec3) -> [Instance; 4] {
    let d = dir.normalize_or(Vec3::Z);
    let head = nock + d * 0.492;
    let up = d.cross(d.any_orthonormal_vector()).normalize();
    let fletch = |side: Vec3| {
        part(
            Shape::Prism,
            nock + d * 0.042,
            side,
            -d,
            Vec3::new(0.003, 0.054, 0.027),
            [0.85, 0.15, 0.1],
            Material::Fabric,
        )
    };
    [
        along(nock, head, 0.0072, [0.7, 0.55, 0.35], Material::Wood),
        part(Shape::Cone, head + d * 0.021, up, d, Vec3::new(0.021, 0.042, 0.0072), STEEL, Material::Metal),
        fletch(up.cross(d)),
        fletch(-up.cross(d)),
    ]
}

/// Whether `a` guards a town's road.
fn guards(a: &ActorState) -> bool {
    matches!(a.look, Look::Beast(s) if s.is_guardian())
}

/// What ice and lava are built of: their colour, and whether it glows.
fn construct(s: Species) -> Option<([f32; 3], bool)> {
    match s {
        Species::IceSoldier | Species::IceKnight => Some(([0.6, 0.85, 1.0], false)),
        Species::LavaGuardian | Species::LavaTitan => Some(([1.0, 0.36, 0.06], true)),
        _ => None,
    }
}

/// A beast no figure fits, in shapes: a spider's body and eight walking
/// legs, or a crocodile low along its length. `phase` is its walk cycle.
fn creature(s: Species, feet: Vec3, yaw: f32, phase: f32, out: &mut Vec<Instance>) {
    let k = s.spec().height;
    let turn = Quat::from_rotation_y(yaw);
    let at = |x: f32, y: f32, z: f32| feet + turn * Vec3::new(x, y, z) * k;
    match s {
        Species::GiantSpider | Species::Spiderling | Species::BroodMother => {
            let shell = [0.13, 0.1, 0.12];
            out.push(shape(
                Shape::Blob,
                at(0.0, 0.62, -0.45),
                Vec3::new(1.0, 0.8, 1.2) * k,
                yaw,
                shell,
                Material::Plain,
            ));
            out.push(shape(
                Shape::Blob,
                at(0.0, 0.55, 0.25),
                Vec3::new(0.6, 0.5, 0.6) * k,
                yaw,
                shell,
                Material::Plain,
            ));
            for x in [-0.12, 0.12] {
                out.push(shape(
                    Shape::Sphere,
                    at(x, 0.65, 0.52),
                    Vec3::splat(0.08 * k),
                    0.0,
                    [1.0, 0.15, 0.1],
                    Material::Glow,
                ));
            }
            for side in [-1.0f32, 1.0] {
                for i in 0..4 {
                    let swing = (phase * std::f32::consts::TAU + i as f32 * 1.6 + side.max(0.0) * 3.1).sin() * 0.25;
                    let z = 0.45 - i as f32 * 0.3;
                    let hip = at(side * 0.2, 0.55, z * 0.5);
                    let knee = at(side * 0.75, 1.0, z + swing * 0.5);
                    let foot = at(side * 1.15, 0.0, z * 1.2 + swing);
                    out.push(along(hip, knee, 0.09 * k, shell, Material::Plain));
                    out.push(along(knee, foot, 0.07 * k, shell, Material::Plain));
                }
            }
        }
        _ => {
            // A crocodile: snout, body, and tail along its length, and four
            // short legs paddling.
            let hide = [0.24, 0.33, 0.17];
            out.push(along(at(0.0, 0.35, -2.6), at(0.0, 0.35, 0.6), 0.85 * k, hide, Material::Plain));
            out.push(along(at(0.0, 0.3, 0.6), at(0.0, 0.25, 1.8), 0.42 * k, hide, Material::Plain));
            out.push(shape(
                Shape::Cone,
                at(0.0, 0.3, -3.4),
                Vec3::new(0.4, 1.6, 0.25) * k,
                yaw,
                hide,
                Material::Plain,
            ));
            for x in [-0.1, 0.1] {
                out.push(shape(
                    Shape::Sphere,
                    at(x, 0.55, 0.75),
                    Vec3::splat(0.09 * k),
                    0.0,
                    [0.95, 0.85, 0.2],
                    Material::Glow,
                ));
            }
            for (x, z) in [(-1.0f32, 0.3), (1.0, 0.3), (-1.0, -1.6), (1.0, -1.6)] {
                let swing = (phase * std::f32::consts::TAU + x * 1.5 + z).sin() * 0.25;
                out.push(along(at(x * 0.35, 0.35, z), at(x * 0.7, 0.0, z + swing), 0.18 * k, hide, Material::Plain));
            }
        }
    }
}

/// How tall an actor stands, for its health bar.
fn height(look: Look) -> f32 {
    match look {
        Look::Hero { .. } => 2.05,
        Look::Beast(Species::Fox) => 0.9,
        Look::Beast(Species::Wolf | Species::DireWolf) => 1.3,
        Look::Beast(Species::Deer) => 1.8,
        Look::Beast(Species::Stag) => 2.3,
        Look::Beast(Species::Guardian) => 2.8,
        Look::Beast(s) => s.spec().height + 0.4,
        Look::Turret => 1.4,
    }
}

/// A health bar over `a`, turned to face the camera at `cam_yaw`.
fn bar(a: &ActorState, ally: bool, cam_yaw: f32, out: &mut Vec<Instance>) {
    let top = feet(a.body) + Vec3::Y * (height(a.look) + 0.25);
    let w = if guards(a) { 2.0 } else { 1.0 };
    let frac = f32::from(a.hp.min(100)) / 100.0;
    let side = Quat::from_rotation_y(cam_yaw) * Vec3::X;
    out.push(shape(
        Shape::Box,
        top,
        Vec3::new(w + 0.06, 0.12, 0.02),
        cam_yaw,
        [0.05, 0.05, 0.05],
        Material::Plain,
    ));
    let fill = if ally {
        [0.2, 0.95, 0.35]
    } else if guards(a) {
        [1.0, 0.65, 0.1]
    } else {
        [0.95, 0.18, 0.12]
    };
    if frac > 0.0 {
        let fw = w * frac;
        out.push(shape(
            Shape::Box,
            top + side * ((w - fw) / 2.0),
            Vec3::new(fw, 0.08, 0.03),
            cam_yaw,
            fill,
            Material::Glow,
        ));
    }
}

fn flight(f: &FlightView, out: &mut Vec<Instance>, now_s: f32) {
    let at = Vec3::new(f.pos.x, f.z, f.pos.y);
    let dir = (lightrender::facing(f.yaw) + Vec3::Y * f.rise).normalize();
    match f.look {
        ShotLook::Arrow => {
            out.push(rod(at - dir * 0.6, at, [0.03, 0.03], [0.8, 0.68, 0.48], Material::Wood));
            out.push(shape(
                Shape::Cone,
                at + dir * 0.05,
                Vec3::new(0.06, 0.12, 0.06),
                0.0,
                [1.0, 0.85, 0.2],
                Material::Glow,
            ));
        }
        ShotLook::Bullet => out.push(rod(at - dir * 0.7, at, [0.04, 0.04], [1.0, 0.9, 0.4], Material::Glow)),
        ShotLook::Bolt => out.push(shape(Shape::Sphere, at, Vec3::splat(0.25), 0.0, [0.4, 1.0, 0.85], Material::Glow)),
        ShotLook::Spark => out.push(shape(Shape::Sphere, at, Vec3::splat(0.3), 0.0, [0.6, 0.85, 1.0], Material::Glow)),
        ShotLook::Flame => {
            let s = 0.4 + (now_s * 20.0 + f.id as f32).sin().abs() * 0.3;
            out.push(shape(Shape::Blob, at, Vec3::splat(s), f.yaw, [1.0, 0.45, 0.08], Material::Glow));
        }
        ShotLook::Bomb => {
            out.push(shape(Shape::Sphere, at, Vec3::splat(0.35), 0.0, [0.15, 0.15, 0.15], Material::Metal));
            out.push(shape(
                Shape::Sphere,
                at + Vec3::Y * 0.22,
                Vec3::splat(0.1),
                0.0,
                [1.0, 0.6, 0.1],
                Material::Glow,
            ));
        }
        ShotLook::Slug => {
            out.push(rod(at - dir * 2.4, at, [0.05, 0.05], [0.45, 0.9, 1.0], Material::Glow));
            out.push(rod(at - dir * 0.5, at, [0.1, 0.1], [0.95, 1.0, 1.0], Material::Glow));
        }
        ShotLook::Rocket => {
            out.push(along(at - dir * 0.45, at, 0.14, [0.32, 0.36, 0.26], Material::Metal));
            let s = 0.22 + (now_s * 30.0 + f.id as f32).sin().abs() * 0.12;
            out.push(shape(Shape::Blob, at - dir * 0.6, Vec3::splat(s), f.yaw, [1.0, 0.55, 0.12], Material::Glow));
        }
        ShotLook::Fireball => {
            let s = 0.9 + (now_s * 18.0 + f.id as f32).sin().abs() * 0.25;
            out.push(shape(Shape::Blob, at, Vec3::splat(s), f.yaw, [1.0, 0.4, 0.06], Material::Glow));
            out.push(shape(Shape::Blob, at - dir * 0.9, Vec3::splat(s * 0.6), f.yaw, [1.0, 0.7, 0.2], Material::Glow));
        }
        ShotLook::Hailstone => {
            out.push(shape(Shape::Blob, at, Vec3::splat(0.9), f.yaw, [0.75, 0.92, 1.0], Material::Glow));
            out.push(rod(at - dir * 1.6, at, [0.12, 0.12], [0.55, 0.8, 1.0], Material::Glow));
        }
    }
}

/// A dark ring on the ground where a falling ball will land, closing in as
/// it falls.
fn landing(map: &Map, f: &FlightView, out: &mut Vec<Instance>) {
    if !matches!(f.look, ShotLook::Fireball | ShotLook::Hailstone) || f.rise >= 0.0 {
        return;
    }
    let Some(floor) = map.height(f.pos) else {
        return;
    };
    let up = (f.z - floor).max(0.0);
    let at = f.pos + game::geom::facing(f.yaw) * (up / -f.rise);
    let Some(floor) = map.height(at) else { return };
    // A ring's size is its diameter: the burst's, 4 m, once it lands.
    let r = 4.0 * (1.0 + up / 16.0);
    let tint = match f.look {
        ShotLook::Fireball => [0.9, 0.25, 0.05],
        _ => [0.4, 0.7, 1.0],
    };
    out.push(shape(
        Shape::Ring,
        Vec3::new(at.x, floor + 0.05, at.y),
        Vec3::new(r, 1.0, r),
        0.0,
        tint,
        Material::Glow,
    ));
}

/// A short-lived visual: a burst, a heal, a level up.
#[derive(Copy, Clone, Debug)]
struct Effect {
    at: Vec3,
    radius: f32,
    color: [f32; 4],
    born_ms: f64,
    rise: bool,
}

/// Builds frames, keeping each chunk's art and passing effects between them.
#[derive(Debug, Default)]
pub struct Painter {
    art: BTreeMap<ChunkKey, ChunkArt>,
    /// Land laid down (`Some`) or taken up (`None`) since `land` last ran.
    land: Vec<(u64, Option<Terrain>)>,
    effects: Vec<Effect>,
    env: Option<Environment>,
    /// How far the cinematic grade has faded in, 0 to 1.
    drama: f32,
    painted_ms: Option<f64>,
    pub instances: Vec<Instance>,
    pub lights: Vec<PointLight>,
    pub models: Vec<Placed>,
    pub figures: Vec<Figure>,
    pub wedges: Vec<Wedge>,
    pub veils: Vec<Veil>,
}

impl Painter {
    /// Notes what this frame's events show.
    pub fn events(&mut self, view: &ViewState<'_>, events: &[Event], now_ms: f64) {
        for e in events {
            let fx = match *e {
                Event::Burst { at, radius } => {
                    let tint = match view.map.route.theme_at(at) {
                        Theme::IceCave => [0.6, 0.85, 1.0, 0.55],
                        _ => [1.0, 0.5, 0.1, 0.55],
                    };
                    Some((ground(view.map, at), radius, tint, false))
                }
                Event::Healed { target, .. } => view.actor(target).map(|a| (feet(a.body), 1.0, [0.3, 1.0, 0.45, 0.5], true)),
                Event::LevelUp { who, .. } => view.actor(who).map(|a| (feet(a.body), 1.6, [1.0, 0.85, 0.2, 0.6], true)),
                Event::Revived { who } | Event::Respawned { who } => view.actor(who).map(|a| (feet(a.body), 1.4, [1.0, 1.0, 0.8, 0.5], true)),
                _ => None,
            };
            if let Some((at, radius, color, rise)) = fx
                && self.effects.len() < 64
            {
                self.effects.push(Effect {
                    at,
                    radius,
                    color,
                    born_ms: now_ms,
                    rise,
                });
            }
        }
    }

    /// Fills this frame's lists for `view`, seen from a camera at `cam_yaw`,
    /// fading the cinematic grade in while `dramatic`.
    pub fn paint(&mut self, view: &ViewState<'_>, gaits: &Gaits, cam_yaw: f32, now_ms: f64, dramatic: bool) {
        let now_s = (now_ms / 1000.0) as f32;
        self.instances.clear();
        self.models.clear();
        self.figures.clear();
        self.wedges.clear();
        self.veils.clear();
        self.lights.clear();
        let here = view.me.map_or(ChunkKey::new(0, 0), |m| ChunkKey::of(m.body.pos));
        let eye = view.me.map(|m| feet(m.body));

        let drawn = |k: ChunkKey| view.map.get(k).is_some() && k.ring(here) <= DRAW_RINGS as u32;
        let changes = &mut self.land;
        self.art.retain(|k, _| {
            let keep = drawn(*k);
            if !keep {
                changes.push((land_id(*k), None));
            }
            keep
        });
        for c in view.map.chunks() {
            if !drawn(c.key) {
                continue;
            }
            if !self.art.contains_key(&c.key) {
                self.land.push((land_id(c.key), Some(chunk_land(view.map, c))));
                // Neighbours already laid down took this chunk's edge from
                // their own: give them its samples now.
                for k in [(1, 0), (-1, 0), (0, 1), (0, -1)].map(|(dx, dz)| ChunkKey::new(c.key.x + dx, c.key.z + dz)) {
                    if let (true, Some(n)) = (self.art.contains_key(&k), view.map.get(k)) {
                        self.land.push((land_id(k), Some(chunk_land(view.map, n))));
                    }
                }
            }
            let art = self.art.entry(c.key).or_insert_with(|| chunk_art(c));
            self.instances.extend_from_slice(&art.instances);
            self.models.extend_from_slice(&art.models);
            if let Some(eye) = eye
                && undergrowth::in_reach(c, eye)
            {
                undergrowth::near(&art.undergrowth, eye, &mut self.models);
            }
            self.lights.extend_from_slice(&art.lights);
            live_props(view.map, c, view.opened, now_s, &mut self.instances);
        }

        let party: Vec<game::ActorId> = view.party.map(|p| p.members.clone()).unwrap_or_default();
        for a in view.me.iter().chain(view.others.iter()) {
            let feet = feet(a.body);
            let ally = !a.is_beast() || a.flags & flag::WARD != 0;
            match character(a.look) {
                Some(ch) => {
                    let (color, outfit) = match a.look {
                        Look::Hero { class, .. } => (class_color(class), class_outfit(class)),
                        Look::Beast(s) => match construct(s) {
                            Some((color, glows)) => {
                                if glows {
                                    self.lights.push(PointLight {
                                        pos: feet + Vec3::Y * 1.2,
                                        radius: 6.0,
                                        color,
                                        intensity: 2.5,
                                    });
                                }
                                (color, if glows { Outfit::Smith } else { Outfit::Guard })
                            }
                            None => ([0.5, 0.5, 0.5], Outfit::Bare),
                        },
                        Look::Turret => ([0.5, 0.5, 0.5], Outfit::Bare),
                    };
                    let pose = gaits.pose(a.id);
                    // The feet hang under the water, but a swimmer lies at
                    // the surface: a swimming clip keeps the chest at the
                    // figure's origin.
                    let f = Figure {
                        character: ch,
                        outfit,
                        feet: feet + Vec3::Y * (game::physics::WADE * pose.swim),
                        yaw: a.body.yaw,
                        paint: Paint::suit(color),
                        pose,
                        scale: gait::scale(a.look),
                    };
                    if let Look::Hero {
                        weapon, shield, weapon_glow, ..
                    } = a.look
                    {
                        self.lights
                            .extend(held(&f, weapon, weapon_glow, shield, gaits.hold(a.id), &mut self.instances, &mut self.models));
                    }
                    if let Look::Hero { wheels: true, .. } = a.look {
                        self.lights.extend(fire_wheels(&f, now_s + a.id.0 as f32, &mut self.instances));
                    }
                    if a.body.gliding {
                        wingsuit(&f, now_s + a.id.0 as f32, &mut self.veils, &mut self.instances);
                    }
                    self.figures.push(f);
                }
                None if a.is_beast() => {
                    let Look::Beast(s) = a.look else { continue };
                    // In water a crocodile lies with only its back and eyes
                    // over the surface.
                    let feet = match view.map.pool_at(a.body.pos) {
                        Some((game::world::Pool::Water, level)) => Vec3::new(feet.x, level - 0.45 * s.spec().height, feet.z),
                        _ => feet,
                    };
                    creature(s, feet, a.body.yaw, gaits.pose(a.id).phase, &mut self.instances);
                }
                None => {
                    // A turret: a post with a gun that turns.
                    self.instances.push(shape(
                        Shape::Cylinder,
                        feet + Vec3::Y * 0.5,
                        Vec3::new(0.5, 1.0, 0.5),
                        0.0,
                        DARK,
                        Material::Metal,
                    ));
                    self.instances.extend(placed(
                        aimed(feet + Vec3::Y * 1.1, lightrender::facing(a.body.yaw)),
                        weapon_parts(Base::Gun, Grade::Mundane),
                    ));
                    self.instances.push(shape(
                        Shape::Sphere,
                        feet + Vec3::Y * 1.05,
                        Vec3::splat(0.25),
                        0.0,
                        [0.4, 0.8, 1.0],
                        Material::Glow,
                    ));
                }
            }
            if guards(a) {
                self.wedges.push(Wedge {
                    center: feet + Vec3::Y * 0.05,
                    yaw: 0.0,
                    half_angle: std::f32::consts::PI,
                    radius: 2.2,
                    color: [0.95, 0.15, 0.1, 0.35],
                });
            }
            if matches!(a.look, Look::Beast(Species::DireWolf)) {
                self.wedges.push(Wedge {
                    center: feet + Vec3::Y * 0.05,
                    yaw: 0.0,
                    half_angle: std::f32::consts::PI,
                    radius: 1.2,
                    color: [0.5, 0.1, 0.4, 0.35],
                });
            }
            if a.flags & flag::GUARD != 0 {
                self.instances.push(shape(
                    Shape::Ring,
                    feet + Vec3::Y * 1.0,
                    Vec3::new(1.6, 1.0, 1.6),
                    0.0,
                    [0.4, 0.7, 1.0],
                    Material::Glow,
                ));
            }
            if a.flags & flag::COMPANION != 0 || party.contains(&a.id) && view.me.is_some_and(|m| m.id != a.id) {
                self.wedges.push(Wedge {
                    center: feet + Vec3::Y * 0.04,
                    yaw: 0.0,
                    half_angle: std::f32::consts::PI,
                    radius: 0.7,
                    color: [0.3, 0.9, 0.5, 0.3],
                });
            }
            // Your party and companions show their health in the corner;
            // an errand's ward or deer, always overhead.
            let helper = a.flags & flag::COMPANION != 0 || party.contains(&a.id);
            let show_bar = a.flags & flag::WARD != 0 || (a.hp < 100 || guards(a)) && !helper;
            if show_bar && !a.downed() && view.me.is_none_or(|m| m.id != a.id) {
                bar(a, ally, cam_yaw, &mut self.instances);
            }
        }
        for f in &view.flights {
            flight(f, &mut self.instances, now_s);
            landing(view.map, f, &mut self.instances);
        }
        for l in view.loot {
            loot::loot(view.map, l, now_s, &mut self.instances, &mut self.wedges);
        }
        self.effects.retain(|e| now_ms - e.born_ms < EFFECT_MS * 2.0);
        for e in &self.effects {
            let t = ((now_ms - e.born_ms) / (EFFECT_MS * 2.0)) as f32;
            let lift = if e.rise { t * 2.0 } else { 0.05 };
            let mut color = e.color;
            color[3] *= 1.0 - t;
            self.wedges.push(Wedge {
                center: e.at + Vec3::Y * lift,
                yaw: 0.0,
                half_angle: std::f32::consts::PI,
                radius: e.radius * (0.4 + t),
                color,
            });
        }

        let target = view
            .map
            .get(here)
            .map_or(environment(Theme::Grassland, Biome::Meadow), |c| environment(c.theme, c.biome));
        let env = match self.env {
            Some(prev) => ease_env(prev, target, 0.03),
            None => target,
        };
        self.env = Some(env);
        let dt = self.painted_ms.map_or(0.0, |t| (now_ms - t).max(0.0));
        self.drama = toward(self.drama, dramatic, dt);
        self.painted_ms = Some(now_ms);
    }

    /// The land laid down or taken up since last asked, for the GPU to
    /// follow before it draws.
    pub fn land(&mut self) -> impl Iterator<Item = (u64, Option<Terrain>)> + '_ {
        self.land.drain(..)
    }

    pub fn draw(&self, seconds: f32) -> SceneDraw<'_> {
        let env = self.env.unwrap_or_default();
        let t = self.drama * self.drama * (3.0 - 2.0 * self.drama);
        SceneDraw {
            instances: &self.instances,
            models: &self.models,
            figures: &self.figures,
            wedges: &self.wedges,
            veils: &self.veils,
            lights: &self.lights,
            env: Environment {
                grade: lightrender::Grade::lerp(&env.grade, &lightrender::Grade::CINEMATIC, t),
                ..env
            },
            seconds,
        }
    }
}

/// Third person, behind and above your hero, looking along `yaw`, at
/// `eye_z`: its feet's height, eased so a jump does not jolt the view.
pub fn follow(body: Body, eye_z: f32, yaw: f32, look: f32) -> FollowCamera {
    FollowCamera {
        pitch: 0.42,
        distance: 6.5,
        look,
        ..FollowCamera::new(Vec3::new(body.pos.x, eye_z, body.pos.y), yaw)
    }
}

/// `cam` sunk toward a swimmer's view by `under`, 0 to 1: at 1 the eye
/// hangs about a metre under the surface, behind and below the hero,
/// looking a little up at it.
pub fn submerge(cam: FollowCamera, under: f32) -> FollowCamera {
    let under = under.clamp(0.0, 1.0);
    FollowCamera {
        pitch: cam.pitch + (SWIM_PITCH - cam.pitch) * under,
        distance: cam.distance + (SWIM_DISTANCE - cam.distance) * under,
        ..cam
    }
}

/// A swimmer's camera: below the pivot, so under the surface.
const SWIM_PITCH: f32 = -0.2;
const SWIM_DISTANCE: f32 = 4.0;

/// `under` eased `dt_ms` on toward 1 while swimming, else toward 0.
pub fn ease_under(under: f32, swimming: bool, dt_ms: f64) -> f32 {
    let goal = f32::from(u8::from(swimming));
    under + (goal - under) * (1.0 - (-dt_ms / 250.0).exp()) as f32
}

/// Whether `eye` is under water: the view then closes in, murky and green.
pub fn under_water(map: &Map, eye: Vec3) -> bool {
    matches!(map.pool_at(Vec2::new(eye.x, eye.z)), Some((game::world::Pool::Water, level)) if eye.y < level)
}

/// `env` as seen from under water.
pub fn underwater(env: Environment) -> Environment {
    const MURK: [f32; 3] = [0.07, 0.24, 0.28];
    Environment {
        sky: MURK,
        haze: [MURK[0], MURK[1], MURK[2], 1.0],
        sun_color: env.sun_color.map(|c| c * 0.55),
        fog: [0.5, 16.0],
        grade: lightrender::Grade {
            gain: [0.75, 0.95, 1.0],
            ..env.grade
        },
        ..env
    }
}

/// The camera's height `dt_ms` on from `eye`, chasing `z`.
pub fn ease_eye(eye: Option<f32>, z: f32, dt_ms: f64) -> f32 {
    match eye {
        // Far off is a respawn or a long fall's end: no long glide there.
        Some(e) if (z - e).abs() < 8.0 => e + (z - e) * (1.0 - (-dt_ms / 180.0).exp()) as f32,
        _ => z,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn built(seed: u64, rings: i32) -> Map {
        let mut map = Map::new(seed);
        for k in ChunkKey::new(0, 0).around(rings) {
            map.ensure(k);
        }
        map
    }

    #[test]
    fn every_kind_of_chunk_builds_art_standing_on_its_land() {
        let map = built(4, 3);
        let mut roads = 0;
        for k in ChunkKey::new(0, 0).around(3) {
            let c = map.get(k).expect("built");
            let art = chunk_art(c);
            let trees = c
                .props
                .iter()
                .filter(|p| {
                    matches!(
                        p.kind,
                        PropKind::Tree(_) | PropKind::Pine(_) | PropKind::Rock(_) | PropKind::Bush | PropKind::FlowerBush
                    )
                })
                .count();
            assert_eq!(art.models.len(), trees);
            for m in &art.models {
                let land = map.height(Vec2::new(m.at.x, m.at.z)).expect("built");
                assert_eq!(m.at.y, land, "{:?} stands on the land", m.model);
            }
            let land = chunk_land(&map, c);
            assert_eq!(land.roads.len(), c.roads.len(), "the land paints every road the chunk has");
            assert_eq!(land.road_width, ROAD_WIDTH);
            roads += land.roads.len();
        }
        assert!(roads > 10, "{roads} pieces of road painted into the land");
    }

    #[test]
    fn land_is_ringed_by_its_neighbours_samples_or_its_own_edge() {
        let map = built(6, 1);
        let ring = HEIGHT_SIDE + 2;
        let c = map.get(ChunkKey::new(0, 0)).expect("built");
        let east = map.get(ChunkKey::new(1, 0)).expect("built");
        let land = chunk_land(&map, c);
        for z in 0..HEIGHT_SIDE {
            assert_eq!(land.heights[(z + 1) * ring + HEIGHT_SIDE + 1], east.sample(1, z));
            assert_eq!(land.heights[(z + 1) * ring + 1], c.sample(0, z));
        }
        let edge = map.get(ChunkKey::new(1, 1)).expect("built");
        let alone = chunk_land(&map, edge);
        for z in 0..HEIGHT_SIDE {
            let last = HEIGHT_SIDE - 1;
            assert_eq!(alone.heights[(z + 1) * ring + HEIGHT_SIDE + 1], edge.sample(last, z), "nothing east yet");
        }
    }

    #[test]
    fn drama_fades_in_over_its_span_and_back_out() {
        let half = toward(0.0, true, DRAMA_MS / 2.0);
        assert!((half - 0.5).abs() < 1e-6, "{half}");
        assert_eq!(toward(half, true, DRAMA_MS), 1.0);
        assert_eq!(toward(1.0, false, DRAMA_MS * 2.0), 0.0);
        assert_eq!(toward(0.0, false, 16.0), 0.0);
    }

    #[test]
    fn every_weapon_but_a_shield_has_parts() {
        for b in Base::WEAPONS {
            assert_eq!(weapon_parts(b, Grade::Mundane).is_empty(), b == Base::Shield, "{b:?}");
        }
    }

    #[test]
    fn a_superior_blade_is_forged_with_embers_and_lights_the_hand_holding_it() {
        art::installed();
        let embers = |b: Base, g: Grade| weapon_parts(b, g).iter().any(|i| i.material == Material::Ember);
        assert!(!embers(Base::Sword, Grade::Fine));
        assert!(embers(Base::Sword, Grade::Superior));
        assert!(embers(Base::Axe, Grade::Spirit));
        assert!(!embers(Base::Gun, Grade::Spirit));
        let hero = Figure {
            character: figure::Character::Man,
            outfit: Outfit::Peasant,
            feet: Vec3::ZERO,
            yaw: 0.0,
            paint: Paint::suit([1.0; 3]),
            pose: figure::Pose::default(),
            scale: 1.0,
        };
        let light = |w: Option<(Base, Grade)>| held(&hero, w, 0, false, Hold::READY, &mut Vec::new(), &mut Vec::new());
        let forged = |b: Base, g: Grade| {
            let mut models = Vec::new();
            held(&hero, Some((b, g)), 0, false, Hold::READY, &mut Vec::new(), &mut models);
            models.iter().any(|m| m.forged)
        };
        assert!(!forged(Base::Sword, Grade::Fine));
        assert!(forged(Base::Sword, Grade::Superior));
        assert!(!forged(Base::Gun, Grade::Spirit));
        assert!(light(Some((Base::Sword, Grade::Fine))).is_none());
        assert!(light(Some((Base::Gun, Grade::Spirit))).is_none());
        assert!(light(None).is_none());
        let lit = light(Some((Base::Sword, Grade::Spirit))).expect("a forged sword glows");
        let hand = figure::joint(&hero, Joint::RightHand).expect("a hand").translation;
        assert!(lit.pos.distance(hand.into()) < 0.6, "{:?} from {hand:?}", lit.pos);
    }

    #[test]
    fn a_slung_weapon_rides_on_the_back_and_a_drawn_one_in_the_hand() {
        art::installed();
        for yaw in [0.0, 2.0] {
            let hero = Figure {
                character: figure::Character::Woman,
                outfit: Outfit::Peasant,
                feet: Vec3::new(3.0, 1.0, -2.0),
                yaw,
                paint: Paint::suit([1.0; 3]),
                pose: figure::Pose::default(),
                scale: 1.0,
            };
            let chest = Vec3::from(figure::joint(&hero, Joint::Chest).expect("a chest").translation);
            let right = Vec3::from(figure::joint(&hero, Joint::RightHand).expect("a hand").translation);
            for b in [Base::Sword, Base::Axe, Base::Gun, Base::Staff] {
                let parts = |hold: Hold| {
                    let (mut parts, mut models) = (Vec::new(), Vec::new());
                    held(&hero, Some((b, Grade::Mundane)), 0, false, hold, &mut parts, &mut models);
                    let middles = models.iter().map(|m: &Placed| {
                        let (lo, hi) = m.model.bounds();
                        m.at + m.turn * (m.scale * (lo + hi) / 2.0)
                    });
                    let grips = models.iter().map(|m| m.at);
                    parts
                        .iter()
                        .map(|p| p.model.w_axis.truncate())
                        .chain(middles)
                        .chain(grips)
                        .collect::<Vec<Vec3>>()
                };
                let to_hand = |at: &[Vec3]| at.iter().map(|p| p.distance(right)).fold(f32::INFINITY, f32::min);
                let (slung, drawn) = (parts(Hold { drawn: false, ..Hold::READY }), parts(Hold::READY));
                let middle = slung.iter().sum::<Vec3>() / slung.len() as f32;
                let behind = (middle - chest).dot(lightrender::facing(yaw));
                assert!(behind < -0.05, "{b:?} slung {behind} ahead of the chest");
                assert!(to_hand(&drawn) < 0.06, "{b:?} drawn, {} off the hand", to_hand(&drawn));
                assert!(to_hand(&slung) > 0.15, "{b:?} slung, {} off the hand", to_hand(&slung));
            }
        }
    }

    #[test]
    fn every_melee_weapon_and_only_those_swings_with_a_trail() {
        for b in Base::WEAPONS {
            let melee = !b.ranged() && b != Base::Shield;
            assert_eq!(swipe(b).is_some(), melee, "{b:?}");
        }
    }
}
