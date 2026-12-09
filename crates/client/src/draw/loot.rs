//! Loot lying on the ground: each kind built in its own frame, standing on
//! the ground at the origin, and laid where it fell.

use super::*;

/// How much larger than life loot is drawn, so it reads from the follow
/// camera.
const LARGER: f32 = 1.3;

/// What a `kind` of loot looks like, resting on the ground at the origin.
pub fn loot_parts(kind: LootKind) -> Vec<Instance> {
    match kind {
        LootKind::Gold => coins(),
        LootKind::Potion(p) => bottle(potion_color(p)),
        LootKind::Material(_) => vec![
            shape(Shape::Blob, Vec3::Y * 0.15, Vec3::splat(0.35), 0.0, [0.6, 0.48, 0.32], Material::Stone),
            shape(Shape::Blob, Vec3::new(0.1, 0.1, 0.1), Vec3::splat(0.15), 0.0, [0.6, 0.48, 0.32], Material::Stone),
        ],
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
