//! Loot lying on the ground: each kind built in its own frame, standing on
//! the ground at the origin, and laid where it fell.

use game::item::Material as Stuff;

use super::*;

/// How much larger than life loot is drawn, so it reads from the follow
/// camera.
const LARGER: f32 = 1.3;

/// What a `kind` of loot looks like, resting on the ground at the origin.
pub fn loot_parts(kind: LootKind) -> Vec<Instance> {
    match kind {
        LootKind::Gold => coins(),
        LootKind::Potion(p) => bottle(potion_color(p)),
        LootKind::Material(m) => match m {
            Stuff::Bone => bone(),
            Stuff::Hide => pelt(),
            Stuff::Wood => logs(),
            Stuff::DarkCrystal => crystals(),
            Stuff::PigIron | Stuff::CloudIron | Stuff::BlackIron | Stuff::ColdCopper | Stuff::RedCopper => ore(ore_color(m)),
        },
        LootKind::Item(_, g) => vec![
            shape(Shape::Box, Vec3::Y * 0.1, Vec3::new(0.45, 0.2, 0.3), 0.0, grade_color(g), Material::Glow),
            shape(Shape::Box, Vec3::Y * 0.2, Vec3::new(0.4, 0.05, 0.25), 0.0, grade_color(g), Material::Glow),
        ],
    }
}

/// Draws `kind` placed by `place`, whose origin is the ground under it,
/// with a mark on the ground in an item's grade colour and, for good ones,
/// a beam to spot it by from afar.
pub fn lying(kind: LootKind, place: Mat4, out: &mut Vec<Instance>) {
    out.extend(placed(place * Mat4::from_scale(Vec3::splat(LARGER)), loot_parts(kind)));
    if let LootKind::Item(_, g) = kind {
        let c = grade_color(g);
        let floor = place.transform_point3(Vec3::ZERO);
        out.push(shape(Shape::Ring, floor + Vec3::Y * 0.01, Vec3::new(0.95, 0.2, 0.95), 0.0, c, Material::Glow));
        if g >= Grade::Fine {
            out.push(along(floor, floor + Vec3::Y * 3.0, 0.05, c, Material::Glow));
        }
    }
}

pub(super) fn loot(map: &Map, l: &LootView, now_s: f32, out: &mut Vec<Instance>) {
    let floor = ground(map, l.pos);
    // Tilted to the slope so a long thing does not sink into a hillside.
    let h = |dx: f32, dz: f32| map.height(l.pos + Vec2::new(dx, dz)).unwrap_or(floor.y);
    let normal = Vec3::new(h(-0.3, 0.0) - h(0.3, 0.0), 0.6, h(0.0, -0.3) - h(0.0, 0.3)).normalize();
    let turn = now_s * 0.4 + l.id as f32;
    let place = Mat4::from_translation(floor) * Mat4::from_quat(Quat::from_rotation_arc(Vec3::Y, normal)) * Mat4::from_rotation_y(turn);
    lying(l.kind, place, out);
}

fn potion_color(p: Potion) -> [f32; 3] {
    match p {
        Potion::Health => [1.0, 0.2, 0.2],
        Potion::Blood => [0.3, 0.45, 1.0],
        Potion::Revive => [1.0, 0.75, 0.2],
        Potion::Leap => [0.4, 1.0, 0.85],
    }
}

const COIN: f32 = 0.15;
const COIN_THICK: f32 = 0.022;

/// A coin centred on `at`, its face toward unit `up`.
fn coin(at: Vec3, up: Vec3) -> [Instance; 3] {
    let side = up.any_orthonormal_vector();
    [
        part(Shape::Cylinder, at, side, up, Vec3::new(COIN, COIN_THICK, COIN), GOLD, Material::Metal),
        part(Shape::Ring, at, side, up, Vec3::new(COIN * 1.02, COIN_THICK / 0.07, COIN * 1.02), BRASS, Material::Metal),
        part(Shape::Cylinder, at + up * COIN_THICK / 2.0, side, up, Vec3::new(COIN * 0.55, 0.006, COIN * 0.55), [0.85, 0.58, 0.2], Material::Metal),
    ]
}

/// A coin standing tipped toward `up`, its lowest edge on the ground at
/// `foot`.
fn tipped(foot: Vec3, up: Vec3) -> [Instance; 3] {
    let up = up.normalize();
    let lift = COIN / 2.0 * (1.0 - up.y * up.y).sqrt() + COIN_THICK / 2.0 * up.y;
    coin(foot + Vec3::Y * lift, up)
}

/// A spilled pile: a few short stacks, a couple loose, two on edge.
fn coins() -> Vec<Instance> {
    let stacks: [(f32, f32, usize); 5] = [(0.0, 0.0, 4), (0.13, 0.06, 2), (-0.07, 0.13, 3), (0.06, -0.15, 1), (-0.16, -0.04, 1)];
    let mut parts = Vec::new();
    for (k, &(x, z, high)) in stacks.iter().enumerate() {
        for level in 0..high {
            let wobble = ((k * 7 + level * 3) as f32).sin() * 0.012;
            let at = Vec3::new(x + wobble, COIN_THICK * (level as f32 + 0.5), z - wobble * 0.7);
            parts.extend(coin(at, Vec3::Y));
        }
    }
    parts.extend(tipped(Vec3::new(0.19, 0.0, -0.06), Vec3::new(0.95, 0.3, 0.1)));
    parts.extend(tipped(Vec3::new(-0.12, 0.0, -0.17), Vec3::new(-0.3, 0.55, -0.8)));
    parts
}

const GLASS: [f32; 3] = [0.78, 0.88, 0.9];

/// A round flask of `liquid`, corked. The glass above the liquid is drawn
/// as a second, higher ball, so the liquid shows below its line.
fn bottle(liquid: [f32; 3]) -> Vec<Instance> {
    vec![
        shape(Shape::Sphere, Vec3::Y * 0.105, Vec3::splat(0.22), 0.0, liquid, Material::Glow),
        shape(Shape::Sphere, Vec3::Y * 0.17, Vec3::splat(0.18), 0.0, GLASS, Material::Plain),
        along(Vec3::Y * 0.23, Vec3::Y * 0.33, 0.062, GLASS, Material::Plain),
        shape(Shape::Torus, Vec3::Y * 0.33, Vec3::new(0.08, 0.12, 0.08), 0.0, GLASS, Material::Plain),
        along(Vec3::Y * 0.31, Vec3::Y * 0.37, 0.05, [0.62, 0.45, 0.28], Material::Wood),
        along(Vec3::Y * 0.36, Vec3::Y * 0.39, 0.058, [0.62, 0.45, 0.28], Material::Wood),
        shape(Shape::Sphere, Vec3::new(0.045, 0.2, 0.05), Vec3::new(0.02, 0.045, 0.02), 0.6, [1.0, 1.0, 1.0], Material::Glow),
    ]
}

/// A long bone: a shaft swelling to two knobs at each end.
fn bone() -> Vec<Instance> {
    let c = ore_color(Stuff::Bone);
    let r = 0.04;
    let mut parts = vec![part(Shape::Capsule, Vec3::Y * r, Vec3::Y, Vec3::X, Vec3::new(0.06, 0.19, 0.06), c, Material::Plain)];
    for end in [-1.0, 1.0] {
        parts.push(part(Shape::Cone, Vec3::new(end * 0.17, r, 0.0), Vec3::Y, -Vec3::X * end, Vec3::new(0.09, 0.1, 0.075), c, Material::Plain));
        for side in [-1.0, 1.0] {
            parts.push(shape(Shape::Sphere, Vec3::new(end * 0.225, r, side * 0.03), Vec3::new(0.075, 2.0 * r, 0.07), 0.0, c, Material::Plain));
        }
    }
    parts
}

/// A pelt spread flat, its hind half folded over fur out with the pale skin
/// showing at the fold, its legs, head, and tail lying loose.
fn pelt() -> Vec<Instance> {
    let fur = [0.46, 0.37, 0.29];
    let dark = [0.3, 0.22, 0.15];
    let skin = [0.88, 0.78, 0.62];
    let flat = |at: Vec3, run: Vec3, long: f32, wide: f32, color| part(Shape::Capsule, at, Vec3::Y, run.normalize(), Vec3::new(0.025, long / 2.0, wide), color, Material::Fabric);
    let mut parts = vec![
        shape(Shape::Blob, Vec3::Y * 0.025, Vec3::new(0.5, 0.05, 0.36), 0.0, fur, Material::Fabric),
        shape(Shape::Blob, Vec3::new(-0.08, 0.05, 0.0), Vec3::new(0.26, 0.03, 0.34), 0.0, skin, Material::Fabric),
        shape(Shape::Blob, Vec3::new(-0.05, 0.07, 0.0), Vec3::new(0.26, 0.05, 0.34), 0.08, fur, Material::Fabric),
        shape(Shape::Blob, Vec3::new(0.3, 0.025, 0.0), Vec3::new(0.14, 0.05, 0.12), 0.0, fur, Material::Fabric),
        part(Shape::Cone, Vec3::new(0.32, 0.05, -0.05), Vec3::X, Vec3::Y, Vec3::new(0.04, 0.05, 0.02), dark, Material::Fabric),
        part(Shape::Cone, Vec3::new(0.32, 0.05, 0.05), Vec3::X, Vec3::Y, Vec3::new(0.04, 0.05, 0.02), dark, Material::Fabric),
        flat(Vec3::new(-0.3, 0.012, 0.0), Vec3::X, 0.14, 0.04, dark),
    ];
    for (x, z) in [(-0.17, -0.2), (-0.17, 0.2), (0.17, -0.2), (0.17, 0.2)] {
        let out = Vec3::new(x * 0.6, 0.0, z);
        parts.push(flat(Vec3::new(x, 0.012, z), out, 0.16, 0.07, fur));
        parts.push(flat(Vec3::new(x, 0.014, z) + out.normalize() * 0.08, out, 0.05, 0.06, dark));
    }
    parts
}

/// Three short logs bundled with twine, their sawn ends pale.
fn logs() -> Vec<Instance> {
    let (bark, grain, twine) = ([0.44, 0.33, 0.22], [0.86, 0.72, 0.5], [0.76, 0.66, 0.42]);
    let (half, w) = (0.23, 0.11);
    let mut parts = Vec::new();
    for (y, z) in [(w / 2.0, -w * 0.52), (w / 2.0, w * 0.52), (w * 1.38, 0.0)] {
        let at = |x: f32| Vec3::new(x, y, z);
        parts.push(along(at(-half), at(half), w, bark, Material::Bark));
        for end in [-1.0, 1.0] {
            parts.push(along(at(end * (half - 0.01)), at(end * (half + 0.008)), w * 0.88, grain, Material::Plain));
        }
    }
    for x in [-0.12, 0.12] {
        parts.push(part(Shape::Ring, Vec3::new(x, w * 0.85, 0.0), Vec3::Y, Vec3::X, Vec3::new(0.25, 0.3, 0.24), twine, Material::Fabric));
    }
    parts
}

/// A rough lump of rock shot through with veins and nuggets of `metal`.
fn ore(metal: [f32; 3]) -> Vec<Instance> {
    let rock = [0.52, 0.5, 0.48];
    let (c, half) = (Vec3::Y * 0.1, Vec3::new(0.19, 0.13, 0.16));
    let mut parts = vec![
        shape(Shape::Blob, c, half * 2.0, 0.3, rock, Material::Stone),
        shape(Shape::Blob, Vec3::new(0.12, 0.13, -0.06), Vec3::new(0.2, 0.18, 0.18), 2.0, rock, Material::Stone),
        shape(Shape::Blob, Vec3::new(0.19, 0.045, 0.1), Vec3::new(0.15, 0.1, 0.13), 1.1, rock, Material::Stone),
    ];
    // Out from the rock's centre to where the metal shows: two veins, then
    // nuggets.
    let out = [
        Vec3::new(0.3, 0.9, 0.2),
        Vec3::new(-0.6, 0.6, 0.5),
        Vec3::new(0.6, 0.7, -0.5),
        Vec3::new(-0.4, 0.8, -0.6),
        Vec3::new(0.1, 0.8, 0.7),
        Vec3::new(-0.8, 0.6, -0.1),
        Vec3::new(0.1, 1.0, -0.1),
    ];
    for (k, dir) in out.into_iter().enumerate() {
        let d = dir.normalize();
        let at = c + d * half * 0.85;
        let normal = (d / (half * half)).normalize();
        if k < 2 {
            let run = normal.cross(Vec3::Z).normalize();
            parts.push(part(Shape::Capsule, at, normal, run, Vec3::new(0.025, 0.09, 0.03), metal, Material::Metal));
        } else {
            parts.push(shape(Shape::Blob, at, Vec3::splat(0.08), k as f32, metal, Material::Metal));
        }
    }
    parts
}

/// A cluster of crystal points growing from a shard of dark rock.
fn crystals() -> Vec<Instance> {
    let c = ore_color(Stuff::DarkCrystal);
    let mut parts = vec![shape(Shape::Blob, Vec3::Y * 0.03, Vec3::new(0.26, 0.08, 0.22), 0.0, [0.2, 0.18, 0.22], Material::Stone)];
    for (lean, long, wide, at) in [
        (Vec3::new(0.0, 1.0, 0.0), 0.36, 0.085, Vec3::ZERO),
        (Vec3::new(0.5, 1.0, 0.2), 0.24, 0.07, Vec3::new(0.05, 0.0, 0.02)),
        (Vec3::new(-0.55, 1.0, 0.3), 0.26, 0.07, Vec3::new(-0.05, 0.0, 0.03)),
        (Vec3::new(0.1, 1.0, -0.6), 0.2, 0.06, Vec3::new(0.0, 0.0, -0.05)),
        (Vec3::new(-0.3, 0.6, -0.8), 0.16, 0.05, Vec3::new(-0.04, 0.0, -0.04)),
    ] {
        let up = lean.normalize();
        let side = up.any_orthonormal_vector();
        let body = long * 0.7;
        let foot = at + Vec3::Y * 0.02;
        parts.push(part(Shape::Cylinder, foot + up * body / 2.0, side, up, Vec3::new(wide, body, wide), c, Material::Metal));
        parts.push(part(Shape::Cone, foot + up * (body + (long - body) / 2.0), side, up, Vec3::new(wide, long - body, wide), c, Material::Metal));
    }
    parts.push(shape(Shape::Sphere, Vec3::Y * 0.1, Vec3::new(0.05, 0.14, 0.05), 0.0, [0.8, 0.55, 1.0], Material::Glow));
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn every_kind() -> Vec<LootKind> {
        [LootKind::Gold]
            .into_iter()
            .chain(Potion::ALL.map(LootKind::Potion))
            .chain(game::item::Material::ALL.map(LootKind::Material))
            .chain(Base::ALL.map(|b| LootKind::Item(b, Grade::Mundane)))
            .collect()
    }

    #[test]
    fn every_kind_of_loot_is_built_of_several_parts() {
        for kind in every_kind() {
            let parts = loot_parts(kind);
            assert!(parts.len() >= 2, "{kind:?} is {} parts", parts.len());
        }
    }
}
