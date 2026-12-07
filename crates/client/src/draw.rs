//! A frame of the game as the engine draws it: the chunks around you, every
//! actor as a figure with what it holds, health bars, shots, loot, and
//! passing effects.
//!
//! `game::Vec2(x, y)` is world `(x, 0, y)`; both crates put yaw 0 on +Z.

use std::collections::BTreeMap;

use engine::figure::{self, Figure, Joint};
use engine::model::Model;
use engine::{Environment, FollowCamera, Instance, Material, Placed, SceneDraw, Shape, Wedge};
use game::beast::Species;
use game::item::{Base, Grade, Potion, ShotLook};
use game::stats::Class;
use game::world::{Biome, Chunk, ChunkKey, Map, PropKind, ROAD_WIDTH};
use game::{ActorState, Body, Event, FlightView, Look, LootKind, LootView, Vec2, ViewState, flag};
use glam::{Mat3, Mat4, Quat, Vec3};

use crate::gait::{Gaits, character};

/// Chunks drawn around you, in rings.
pub const DRAW_RINGS: i32 = 3;
const EFFECT_MS: f64 = 450.0;

pub fn ground(p: Vec2) -> Vec3 {
    Vec3::new(p.x, 0.0, p.y)
}

pub fn class_color(class: Class) -> [f32; 3] {
    match class {
        Class::Fighter => [0.72, 0.2, 0.14],
        Class::Healer => [0.92, 0.86, 0.6],
        Class::Archer => [0.24, 0.55, 0.26],
        Class::Mechanic => [0.3, 0.42, 0.66],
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

pub fn environment(biome: Biome) -> Environment {
    let base = Environment::default();
    let (sky, ground, fog) = match biome {
        Biome::Meadow => ([0.6, 0.78, 0.95], [0.36, 0.52, 0.24], [40.0, 115.0]),
        Biome::Forest => ([0.55, 0.7, 0.8], [0.22, 0.36, 0.17], [30.0, 100.0]),
        Biome::Hills => ([0.66, 0.76, 0.86], [0.46, 0.47, 0.32], [45.0, 120.0]),
        Biome::Marsh => ([0.55, 0.62, 0.6], [0.27, 0.35, 0.24], [22.0, 85.0]),
        Biome::Snow => ([0.8, 0.85, 0.93], [0.86, 0.88, 0.92], [28.0, 95.0]),
    };
    Environment {
        sky,
        ground,
        fog,
        ground_material: if biome == Biome::Snow {
            Material::Plain
        } else {
            Material::Grass
        },
        ..base
    }
}

fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn ease_env(from: Environment, to: Environment, t: f32) -> Environment {
    Environment {
        sky: mix3(from.sky, to.sky, t),
        ground: mix3(from.ground, to.ground, t),
        fog: [
            from.fog[0] + (to.fog[0] - from.fog[0]) * t,
            from.fog[1] + (to.fog[1] - from.fog[1]) * t,
        ],
        ..to
    }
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

fn biome_tile(b: Biome) -> [f32; 3] {
    environment(b).ground
}

/// What never changes in a chunk, built once when it arrives.
#[derive(Clone, Debug, Default)]
struct ChunkArt {
    instances: Vec<Instance>,
    models: Vec<Placed>,
}

fn chunk_art(c: &Chunk) -> ChunkArt {
    let mut art = ChunkArt::default();
    let o = c.key.origin();
    let half = game::world::CHUNK / 2.0;
    art.instances.push(shape(
        Shape::Box,
        Vec3::new(o.x + half, 0.005, o.y + half),
        Vec3::new(game::world::CHUNK, 0.01, game::world::CHUNK),
        0.0,
        biome_tile(c.biome),
        if c.biome == Biome::Snow {
            Material::Plain
        } else {
            Material::Grass
        },
    ));
    for r in &c.roads {
        let (a, b) = (ground(r.a), ground(r.b));
        let lift = Vec3::Y * 0.03;
        art.instances.push(rod(
            a + lift,
            b + lift,
            [ROAD_WIDTH, 0.02],
            [0.52, 0.42, 0.3],
            Material::Concrete,
        ));
        art.instances.push(shape(
            Shape::Cylinder,
            a + lift,
            Vec3::new(ROAD_WIDTH, 0.02, ROAD_WIDTH),
            0.0,
            [0.52, 0.42, 0.3],
            Material::Concrete,
        ));
    }
    for p in &c.props {
        let at = ground(p.pos);
        let s = Vec3::new(p.size.x, p.size.y, p.size.z);
        match p.kind {
            PropKind::Tree(v) => {
                let m = [Model::TreeA, Model::TreeB, Model::TreeC][usize::from(v % 3)];
                art.models.push(Placed::new(m, at, p.yaw, Vec3::splat(s.x)));
            }
            PropKind::Pine(v) => {
                let m = [Model::PineA, Model::PineB][usize::from(v % 2)];
                let mut placed = Placed::new(m, at, p.yaw, Vec3::splat(s.x));
                if c.biome == Biome::Snow {
                    placed.tint = [0.85, 0.92, 0.95];
                }
                art.models.push(placed);
            }
            PropKind::Bush => art.models.push(Placed::new(Model::Bush, at, p.yaw, Vec3::splat(s.x))),
            PropKind::FlowerBush => {
                art.models
                    .push(Placed::new(Model::FlowerBush, at, p.yaw, Vec3::splat(s.x)))
            }
            PropKind::Rock(v) => {
                let m = [Model::RockA, Model::RockB, Model::RockC][usize::from(v % 3)];
                art.models.push(Placed::new(m, at, p.yaw, Vec3::splat(s.x)));
            }
            PropKind::House => {
                let wall = [0.86, 0.8, 0.68];
                art.instances.push(shape(
                    Shape::Box,
                    at + Vec3::Y * (s.y / 2.0),
                    s,
                    0.0,
                    wall,
                    Material::Plaster,
                ));
                let ridge_along_z = s.z >= s.x;
                let roof = if ridge_along_z {
                    Vec3::new(s.x + 0.8, 1.8, s.z + 0.8)
                } else {
                    Vec3::new(s.z + 0.8, 1.8, s.x + 0.8)
                };
                let yaw = if ridge_along_z {
                    0.0
                } else {
                    std::f32::consts::FRAC_PI_2
                };
                art.instances.push(shape(
                    Shape::Prism,
                    at + Vec3::Y * (s.y + 0.9),
                    roof,
                    yaw,
                    [0.55, 0.22, 0.16],
                    Material::Tile,
                ));
                art.instances.push(shape(
                    Shape::Box,
                    at + Vec3::new(0.0, 1.0, s.z / 2.0 + 0.02),
                    Vec3::new(1.0, 2.0, 0.08),
                    0.0,
                    [0.35, 0.22, 0.12],
                    Material::Wood,
                ));
            }
            PropKind::Post => {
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
                        at + engine::facing(a) * 0.55 + Vec3::Y * 0.1,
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
                    art.instances.push(along(
                        at + side,
                        at + side + Vec3::Y * 2.1,
                        0.1,
                        [0.4, 0.27, 0.15],
                        Material::Wood,
                    ));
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
                        at + engine::facing(a) * 0.3 + Vec3::Y * 0.06,
                        Vec3::new(0.08, 0.25, 0.08),
                        a,
                        [0.9, 0.88, 0.8],
                        Material::Plain,
                    ));
                }
            }
            // Drawn each frame: they change.
            PropKind::Gate { .. }
            | PropKind::Chest
            | PropKind::Ore(_)
            | PropKind::Log
            | PropKind::Shrine => {}
        }
    }
    art
}

/// Props whose look changes: gates open, chests empty, ore runs out.
fn live_props(map: &Map, c: &Chunk, opened: &std::collections::BTreeSet<(ChunkKey, u16)>, now_s: f32, out: &mut Vec<Instance>) {
    for (i, p) in c.props.iter().enumerate() {
        let at = ground(p.pos);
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
                out.push(shape(
                    Shape::Box,
                    at + Vec3::Y * 0.3,
                    Vec3::new(0.9, 0.6, 0.6),
                    p.yaw,
                    wood,
                    Material::Wood,
                ));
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
                            at + engine::facing(a) * 0.4 + Vec3::Y * 0.65,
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
                let d = engine::facing(p.yaw) * 1.1;
                out.push(along(
                    at - d + Vec3::Y * 0.25,
                    at + d + Vec3::Y * 0.25,
                    0.5,
                    [0.42, 0.3, 0.18],
                    Material::Bark,
                ));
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
    parts.into_iter().map(move |i| Instance {
        model: place * i.model,
        ..i
    })
}

const STEEL: [f32; 3] = [0.78, 0.8, 0.84];
const WOOD: [f32; 3] = [0.45, 0.3, 0.16];
const DARK: [f32; 3] = [0.18, 0.18, 0.2];

/// A weapon in its own frame: grip at the origin, pointing along +X.
pub fn weapon_parts(base: Base) -> Vec<Instance> {
    let bx = |c: Vec3, s: Vec3, col: [f32; 3], m: Material| shape(Shape::Box, c, s, 0.0, col, m);
    let x = |a: f32, b: f32, w: f32, col: [f32; 3], m: Material| {
        rod(Vec3::X * a, Vec3::X * b, [w, w], col, m)
    };
    match base {
        Base::Sword => vec![
            x(-0.12, 0.05, 0.04, WOOD, Material::Wood),
            bx(Vec3::X * 0.06, Vec3::new(0.04, 0.05, 0.22), STEEL, Material::Metal),
            bx(Vec3::X * 0.5, Vec3::new(0.85, 0.02, 0.07), STEEL, Material::Metal),
        ],
        Base::Blade => vec![
            x(-0.12, 0.05, 0.04, DARK, Material::Fabric),
            bx(Vec3::X * 0.06, Vec3::new(0.03, 0.08, 0.1), [0.8, 0.65, 0.2], Material::Metal),
            bx(Vec3::new(0.5, 0.0, 0.02), Vec3::new(0.85, 0.02, 0.09), STEEL, Material::Metal),
        ],
        Base::Axe => vec![
            x(-0.15, 0.6, 0.05, WOOD, Material::Wood),
            bx(Vec3::new(0.55, 0.0, 0.12), Vec3::new(0.2, 0.03, 0.26), STEEL, Material::Metal),
        ],
        Base::Wrench => vec![
            x(-0.1, 0.45, 0.05, [0.55, 0.55, 0.6], Material::Metal),
            bx(Vec3::new(0.5, 0.0, 0.0), Vec3::new(0.1, 0.05, 0.2), [0.55, 0.55, 0.6], Material::Metal),
        ],
        Base::Staff => vec![
            x(-0.6, 0.8, 0.05, WOOD, Material::Wood),
            shape(Shape::Sphere, Vec3::X * 0.85, Vec3::splat(0.14), 0.0, [0.5, 1.0, 0.8], Material::Glow),
        ],
        Base::Bow => vec![
            rod(Vec3::new(0.0, 0.0, -0.6), Vec3::new(0.12, 0.0, -0.25), [0.04, 0.04], WOOD, Material::Wood),
            rod(Vec3::new(0.12, 0.0, -0.25), Vec3::new(0.12, 0.0, 0.25), [0.05, 0.05], WOOD, Material::Wood),
            rod(Vec3::new(0.12, 0.0, 0.25), Vec3::new(0.0, 0.0, 0.6), [0.04, 0.04], WOOD, Material::Wood),
            rod(Vec3::new(0.0, 0.0, -0.6), Vec3::new(0.0, 0.0, 0.6), [0.01, 0.01], [0.95, 0.92, 0.85], Material::Plain),
        ],
        Base::Gun => vec![
            bx(Vec3::new(0.15, 0.0, 0.0), Vec3::new(0.35, 0.09, 0.06), DARK, Material::Metal),
            x(0.3, 0.55, 0.035, DARK, Material::Metal),
            bx(Vec3::new(-0.02, -0.08, 0.0), Vec3::new(0.06, 0.14, 0.05), WOOD, Material::Wood),
        ],
        Base::MachineGun => vec![
            bx(Vec3::new(0.2, 0.0, 0.0), Vec3::new(0.55, 0.11, 0.08), DARK, Material::Metal),
            x(0.45, 0.85, 0.045, DARK, Material::Metal),
            shape(Shape::Cylinder, Vec3::new(0.15, -0.1, 0.0), Vec3::new(0.18, 0.08, 0.18), 0.0, [0.4, 0.38, 0.3], Material::Metal),
        ],
        Base::FlameThrower => vec![
            bx(Vec3::new(0.15, 0.0, 0.0), Vec3::new(0.4, 0.1, 0.08), [0.55, 0.2, 0.12], Material::Metal),
            x(0.35, 0.65, 0.05, DARK, Material::Metal),
            shape(Shape::Sphere, Vec3::X * 0.68, Vec3::splat(0.07), 0.0, [1.0, 0.5, 0.1], Material::Glow),
        ],
        Base::ArcGun => vec![
            bx(Vec3::new(0.15, 0.0, 0.0), Vec3::new(0.4, 0.1, 0.08), [0.25, 0.3, 0.4], Material::Metal),
            shape(Shape::Torus, Vec3::X * 0.3, Vec3::new(0.15, 0.15, 0.15), 0.0, [0.5, 0.85, 1.0], Material::Glow),
            shape(Shape::Torus, Vec3::X * 0.45, Vec3::new(0.12, 0.12, 0.12), 0.0, [0.5, 0.85, 1.0], Material::Glow),
        ],
        // Interim shapes until the weapon models land.
        Base::Railgun => vec![
            bx(Vec3::new(0.1, 0.0, 0.0), Vec3::new(0.4, 0.12, 0.09), DARK, Material::Metal),
            bx(Vec3::new(0.62, 0.04, 0.0), Vec3::new(0.7, 0.025, 0.05), STEEL, Material::Metal),
            bx(Vec3::new(0.62, -0.04, 0.0), Vec3::new(0.7, 0.025, 0.05), STEEL, Material::Metal),
            x(0.3, 0.95, 0.018, [0.45, 0.9, 1.0], Material::Glow),
        ],
        Base::RocketLauncher => vec![
            along(Vec3::new(-0.2, 0.08, 0.0), Vec3::new(0.65, 0.08, 0.0), 0.16, [0.32, 0.36, 0.26], Material::Metal),
            along(Vec3::new(0.6, 0.08, 0.0), Vec3::new(0.7, 0.08, 0.0), 0.2, DARK, Material::Metal),
            bx(Vec3::new(0.0, -0.06, 0.0), Vec3::new(0.06, 0.14, 0.05), DARK, Material::Metal),
        ],
        _ => Vec::new(),
    }
}

/// An aura near a weapon's tip, in the weapon's frame, brighter as `glow`
/// nears `MAX_GLOW`. Divine work burns gold, spirit work violet.
fn weapon_aura(parts: &[Instance], glow: u8) -> Vec<Instance> {
    if glow == 0 {
        return Vec::new();
    }
    let tip = parts.iter().map(|p| p.model.w_axis.x).fold(0.3, f32::max);
    let t = f32::from(glow) / f32::from(game::item::MAX_GLOW);
    let color = if glow >= 5 { [1.0, 0.8, 0.3] } else { [0.85, 0.5, 1.0] };
    let mut out = vec![shape(Shape::Sphere, Vec3::X * tip, Vec3::splat(0.08 + 0.14 * t), 0.0, color, Material::Glow)];
    if glow >= 5 {
        out.push(shape(Shape::Torus, Vec3::X * (tip * 0.6), Vec3::splat(0.1 + 0.12 * t), 0.0, color, Material::Glow));
    }
    out
}

/// What a hero figure holds, swinging if `swing` is some.
fn held(f: &Figure, weapon: Option<Base>, glow: u8, shielded: bool, swing: Option<f32>, out: &mut Vec<Instance>) {
    if f.pose.fallen > 0.5 {
        return;
    }
    let at = |j: Joint| figure::joint(f, j).map_or(f.feet, |a| a.translation.into());
    let ahead = engine::facing(f.yaw);
    if let Some(w) = weapon {
        let hand = if w == Base::Bow { at(Joint::LeftHand) } else { at(Joint::RightHand) };
        let ranged = w.ranged();
        let dir = match swing {
            Some(t) if !ranged => {
                // Sweep from the right shoulder across to the left.
                let a = 1.1 - 2.2 * t;
                Quat::from_rotation_y(a) * (ahead + Vec3::Y * 0.3)
            }
            _ if ranged => ahead,
            _ => ahead * 0.4 + Vec3::Y * 0.9,
        };
        let mut parts = weapon_parts(w);
        parts.extend(weapon_aura(&parts, glow));
        out.extend(placed(aimed(hand, dir), parts));
    }
    if shielded {
        let hand = at(Joint::LeftHand);
        out.push(shape(
            Shape::Cylinder,
            hand + ahead * 0.12,
            Vec3::new(0.55, 0.06, 0.55),
            0.0,
            [0.5, 0.35, 0.2],
            Material::Wood,
        ));
        let disc = out.last_mut().expect("just pushed");
        disc.model = Mat4::from_translation(hand + ahead * 0.12)
            * Mat4::from_quat(Quat::from_rotation_arc(Vec3::Y, ahead))
            * Mat4::from_scale(Vec3::new(0.55, 0.06, 0.55));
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
        Look::Turret => 1.4,
    }
}

/// A health bar over `a`, turned to face the camera at `cam_yaw`.
fn bar(a: &ActorState, ally: bool, cam_yaw: f32, out: &mut Vec<Instance>) {
    let top = ground(a.body.pos) + Vec3::Y * (height(a.look) + 0.25);
    let w = if matches!(a.look, Look::Beast(Species::Guardian)) { 2.0 } else { 1.0 };
    let frac = f32::from(a.hp.min(100)) / 100.0;
    let side = Quat::from_rotation_y(cam_yaw) * Vec3::X;
    out.push(shape(Shape::Box, top, Vec3::new(w + 0.06, 0.12, 0.02), cam_yaw, [0.05, 0.05, 0.05], Material::Plain));
    let fill = if ally {
        [0.2, 0.95, 0.35]
    } else if matches!(a.look, Look::Beast(Species::Guardian)) {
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
    let at = ground(f.pos) + Vec3::Y * 1.25;
    let dir = engine::facing(f.yaw);
    match f.look {
        ShotLook::Arrow => {
            out.push(rod(at - dir * 0.6, at, [0.03, 0.03], [0.8, 0.68, 0.48], Material::Wood));
            out.push(shape(Shape::Cone, at + dir * 0.05, Vec3::new(0.06, 0.12, 0.06), 0.0, [1.0, 0.85, 0.2], Material::Glow));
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
            out.push(shape(Shape::Sphere, at + Vec3::Y * 0.22, Vec3::splat(0.1), 0.0, [1.0, 0.6, 0.1], Material::Glow));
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
    }
}

fn loot(l: &LootView, now_s: f32, out: &mut Vec<Instance>) {
    let bob = (now_s * 3.0 + l.id as f32).sin() * 0.08;
    let at = ground(l.pos) + Vec3::Y * (0.35 + bob);
    let spin = now_s * 1.5 + l.id as f32;
    match l.kind {
        LootKind::Gold => out.push(shape(Shape::Cylinder, at, Vec3::new(0.3, 0.06, 0.3), spin, [1.0, 0.82, 0.25], Material::Glow)),
        LootKind::Potion(p) => {
            let c = match p {
                Potion::Health => [1.0, 0.2, 0.2],
                Potion::Blood => [0.3, 0.45, 1.0],
                Potion::Revive => [1.0, 0.75, 0.2],
            };
            out.push(shape(Shape::Sphere, at, Vec3::splat(0.28), 0.0, c, Material::Glow));
            out.push(shape(Shape::Cylinder, at + Vec3::Y * 0.18, Vec3::new(0.1, 0.12, 0.1), 0.0, [0.8, 0.8, 0.8], Material::Plain));
        }
        LootKind::Material => out.push(shape(Shape::Blob, at, Vec3::splat(0.35), spin, [0.6, 0.48, 0.32], Material::Stone)),
        LootKind::Item(g) => {
            let c = grade_color(g);
            out.push(shape(Shape::Box, at, Vec3::new(0.45, 0.2, 0.3), spin, c, Material::Glow));
            if g >= Grade::Fine {
                out.push(along(ground(l.pos), ground(l.pos) + Vec3::Y * 3.0, 0.05, c, Material::Glow));
            }
        }
    }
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
    effects: Vec<Effect>,
    env: Option<Environment>,
    pub instances: Vec<Instance>,
    pub models: Vec<Placed>,
    pub figures: Vec<Figure>,
    pub wedges: Vec<Wedge>,
}

impl Painter {
    /// Notes what this frame's events show.
    pub fn events(&mut self, view: &ViewState<'_>, events: &[Event], now_ms: f64) {
        for e in events {
            let fx = match *e {
                Event::Burst { at, radius } => Some((ground(at), radius, [1.0, 0.5, 0.1, 0.55], false)),
                Event::Healed { target, .. } => view
                    .actor(target)
                    .map(|a| (ground(a.body.pos), 1.0, [0.3, 1.0, 0.45, 0.5], true)),
                Event::LevelUp { who, .. } => view
                    .actor(who)
                    .map(|a| (ground(a.body.pos), 1.6, [1.0, 0.85, 0.2, 0.6], true)),
                Event::Revived { who } | Event::Respawned { who } => view
                    .actor(who)
                    .map(|a| (ground(a.body.pos), 1.4, [1.0, 1.0, 0.8, 0.5], true)),
                _ => None,
            };
            if let Some((at, radius, color, rise)) = fx
                && self.effects.len() < 64
            {
                self.effects.push(Effect { at, radius, color, born_ms: now_ms, rise });
            }
        }
    }

    /// Fills this frame's lists for `view`, seen from a camera at `cam_yaw`.
    pub fn paint(&mut self, view: &ViewState<'_>, gaits: &Gaits, cam_yaw: f32, now_ms: f64) {
        let now_s = (now_ms / 1000.0) as f32;
        self.instances.clear();
        self.models.clear();
        self.figures.clear();
        self.wedges.clear();
        let here = view.me.map_or(ChunkKey::new(0, 0), |m| ChunkKey::of(m.body.pos));

        self.art.retain(|k, _| view.map.get(*k).is_some());
        for c in view.map.chunks() {
            if c.key.ring(here) > DRAW_RINGS as u32 {
                continue;
            }
            let art = self.art.entry(c.key).or_insert_with(|| chunk_art(c));
            self.instances.extend_from_slice(&art.instances);
            self.models.extend_from_slice(&art.models);
            live_props(view.map, c, view.opened, now_s, &mut self.instances);
        }

        let party: Vec<game::ActorId> = view.party.map(|p| p.members.clone()).unwrap_or_default();
        for a in view.me.iter().chain(view.others.iter()) {
            let feet = ground(a.body.pos);
            let ally = !a.is_beast();
            match character(a.look) {
                Some(ch) => {
                    let color = match a.look {
                        Look::Hero { class, .. } => class_color(class),
                        _ => [0.5, 0.5, 0.5],
                    };
                    let f = Figure {
                        character: ch,
                        feet,
                        yaw: a.body.yaw,
                        color,
                        pose: gaits.pose(a.id),
                    };
                    if let Look::Hero { weapon, shield, weapon_glow, .. } = a.look {
                        held(&f, weapon, weapon_glow, shield, gaits.swing(a.id), &mut self.instances);
                    }
                    self.figures.push(f);
                }
                None => {
                    // A turret: a post with a gun that turns.
                    self.instances.push(shape(Shape::Cylinder, feet + Vec3::Y * 0.5, Vec3::new(0.5, 1.0, 0.5), 0.0, DARK, Material::Metal));
                    self.instances.extend(placed(
                        aimed(feet + Vec3::Y * 1.1, engine::facing(a.body.yaw)),
                        weapon_parts(Base::Gun),
                    ));
                    self.instances.push(shape(Shape::Sphere, feet + Vec3::Y * 1.05, Vec3::splat(0.25), 0.0, [0.4, 0.8, 1.0], Material::Glow));
                }
            }
            if matches!(a.look, Look::Beast(Species::Guardian)) {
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
                self.instances.push(shape(Shape::Ring, feet + Vec3::Y * 1.0, Vec3::new(1.6, 1.0, 1.6), 0.0, [0.4, 0.7, 1.0], Material::Glow));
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
            let show_bar = a.hp < 100 || matches!(a.look, Look::Beast(Species::Guardian)) || party.contains(&a.id);
            if show_bar && !a.downed() && view.me.is_none_or(|m| m.id != a.id) {
                bar(a, ally, cam_yaw, &mut self.instances);
            }
        }
        for f in &view.flights {
            flight(f, &mut self.instances, now_s);
        }
        for l in view.loot {
            loot(l, now_s, &mut self.instances);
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

        let biome = view
            .map
            .get(here)
            .map_or(Biome::Meadow, |c| c.biome);
        let target = environment(biome);
        let env = match self.env {
            Some(prev) => ease_env(prev, target, 0.03),
            None => target,
        };
        self.env = Some(env);
    }

    pub fn draw(&self, seconds: f32) -> SceneDraw<'_> {
        SceneDraw {
            instances: &self.instances,
            models: &self.models,
            figures: &self.figures,
            wedges: &self.wedges,
            env: self.env.unwrap_or_default(),
            seconds,
        }
    }
}

/// Third person, behind and above your hero, looking along `yaw`.
pub fn follow(body: Body, yaw: f32, look: f32) -> FollowCamera {
    FollowCamera {
        pitch: 0.42,
        distance: 6.5,
        look,
        ..FollowCamera::new(ground(body.pos), yaw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use game::world::generate;

    #[test]
    fn every_kind_of_chunk_builds_art_with_a_ground_tile() {
        let map = Map::new(4);
        for k in ChunkKey::new(0, 0).around(3) {
            let c = generate(4, k, &map.route);
            let art = chunk_art(&c);
            assert!(!art.instances.is_empty());
            let trees = c
                .props
                .iter()
                .filter(|p| matches!(p.kind, PropKind::Tree(_) | PropKind::Pine(_) | PropKind::Rock(_) | PropKind::Bush | PropKind::FlowerBush))
                .count();
            assert_eq!(art.models.len(), trees);
        }
    }

    #[test]
    fn every_weapon_but_a_shield_has_parts() {
        for b in Base::WEAPONS {
            assert_eq!(weapon_parts(b).is_empty(), b == Base::Shield, "{b:?}");
        }
    }
}
