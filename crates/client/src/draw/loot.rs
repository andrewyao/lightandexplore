//! Loot lying on the ground: each kind built in its own frame, standing on
//! the ground at the origin, and laid where it fell.

use std::f32::consts::FRAC_PI_2;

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
        LootKind::Item(base, grade) => item(base, grade),
    }
}

/// Draws `kind` placed by `place`, whose origin is the ground under it.
/// An item gets a soft disc on the ground in its grade's colour and, if it
/// is good, a beam to spot it by from afar.
pub fn lying(kind: LootKind, place: Mat4, out: &mut Vec<Instance>, marks: &mut Vec<Wedge>) {
    out.extend(placed(place * Mat4::from_scale(Vec3::splat(LARGER)), loot_parts(kind)));
    let LootKind::Item(_, grade) = kind else {
        return;
    };
    let [r, g, b] = grade_color(grade);
    let floor = place.transform_point3(Vec3::ZERO);
    marks.push(Wedge {
        center: floor + Vec3::Y * 0.02,
        yaw: 0.0,
        half_angle: std::f32::consts::PI,
        radius: 0.5,
        color: [r, g, b, 0.25],
    });
    if grade >= Grade::Fine {
        out.push(along(Shape::Cylinder, floor, floor + Vec3::Y * 3.0, 0.05, [r, g, b], Material::Glow));
    }
}

pub(super) fn loot(map: &Map, l: &LootView, now_s: f32, out: &mut Vec<Instance>, marks: &mut Vec<Wedge>) {
    let floor = ground(map, l.pos);
    // Tilted to the slope so a long thing does not sink into a hillside.
    let h = |dx: f32, dz: f32| map.height(l.pos + Vec2::new(dx, dz)).unwrap_or(floor.y);
    let normal = Vec3::new(h(-0.3, 0.0) - h(0.3, 0.0), 0.6, h(0.0, -0.3) - h(0.0, 0.3)).normalize();
    let turn = now_s * 0.4 + l.id as f32;
    let place = Mat4::from_translation(floor) * Mat4::from_quat(Quat::from_rotation_arc(Vec3::Y, normal)) * Mat4::from_rotation_y(turn);
    lying(l.kind, place, out, marks);
}

/// An item of `base` and `grade`: a weapon laid down, armour by where it
/// is worn.
fn item(base: Base, grade: Grade) -> Vec<Instance> {
    let gem = grade_color(grade);
    match base {
        Base::Sword | Base::Axe | Base::Blade | Base::Staff | Base::Wrench => rest(weapon_parts(base, grade)),
        // A gun's top and a bow's limbs are up its frame's Y: turn it onto its side.
        Base::Gun | Base::MachineGun | Base::FlameThrower | Base::ArcGun | Base::Railgun | Base::RocketLauncher => {
            rest(placed(Mat4::from_rotation_x(FRAC_PI_2), weapon_parts(base, grade)).collect())
        }
        Base::Bow => rest(placed(Mat4::from_rotation_x(FRAC_PI_2), bow(None)).collect()),
        Base::Shield => round_shield(Vec3::Y * 0.025, Vec3::X, Vec3::Y, gem),
        Base::Cap => cap(),
        Base::Helm => helm(),
        Base::Robe => tunic([0.24, 0.26, 0.5], GOLD, false),
        Base::FlyingRobe => tunic([0.80, 0.86, 0.93], [0.36, 0.62, 0.86], false),
        Base::Leather => tunic([0.46, 0.29, 0.16], [0.22, 0.13, 0.07], true),
        Base::Plate => cuirass(),
        Base::Gloves => pair(|hand| glove(hand, LEATHER, Material::Fabric, false), 0.15),
        Base::Gauntlets => pair(|hand| glove(hand, STEEL, Material::Metal, true), 0.16),
        Base::ClimbingPicks => pair(|_| pick(), 0.14),
        Base::Boots => pair(|_| boot([0.36, 0.22, 0.12], Material::Fabric, false), 0.15),
        Base::Greaves => pair(|_| boot(STEEL, Material::Metal, true), 0.16),
        Base::WindFireWheels => pair(|_| fire_wheel(0.3, 0.0), 0.16),
        Base::Ring => ring(gem),
        Base::Amulet => amulet(gem),
    }
}

/// How many frames an item's turning icon has, side by side in its strip.
pub const ICON_FRAMES: u32 = 48;
/// Each icon frame's width and height in pixels.
pub const ICON_PX: u32 = 128;

/// The lowest grade drawn as `grade` is: most bases look alike at every
/// grade, so an icon is baked per look, not per grade.
pub fn look(base: Base, grade: Grade) -> Grade {
    let parts = item(base, grade);
    Grade::ALL.into_iter().find(|&g| item(base, g) == parts).unwrap_or(grade)
}

/// The strip of `base` at `grade` turning round, under the client's
/// `icons/`, baked by `examples/icons.rs`.
pub fn icon_file(base: Base, grade: Grade) -> String {
    format!("{base:?}-{:?}.webp", look(base, grade)).to_lowercase()
}

/// The middle of the box `parts` fill, and how far from the upright
/// through it they reach: turned about that line, they stay within it.
pub fn reach(parts: &[Instance]) -> (Vec3, f32) {
    let (lo, hi) = corners(parts).fold((Vec3::MAX, Vec3::MIN), |(lo, hi), c| (lo.min(c), hi.max(c)));
    let mid = (lo + hi) / 2.0;
    let r = corners(parts).map(|c| (c - mid).length()).fold(0.0, f32::max);
    (mid, r)
}

/// The corners of the box each part fills, in the parts' frame.
pub fn corners(parts: &[Instance]) -> impl Iterator<Item = Vec3> + '_ {
    parts.iter().flat_map(|p| {
        let half = match p.shape {
            Shape::Capsule => Vec3::new(0.5, 1.0, 0.5),
            Shape::Torus => Vec3::new(0.5, 0.15, 0.5),
            Shape::Ring => Vec3::new(0.5, 0.04, 0.5),
            _ => Vec3::splat(0.5),
        };
        (0..8).map(move |k| {
            let s = Vec3::new([-1.0, 1.0][k & 1], [-1.0, 1.0][(k >> 1) & 1], [-1.0, 1.0][k >> 2]);
            p.model.transform_point3(s * half)
        })
    })
}

/// `parts` moved to rest on the ground at the origin, centred over it.
fn rest(parts: Vec<Instance>) -> Vec<Instance> {
    let (lo, hi) = corners(&parts).fold((Vec3::MAX, Vec3::MIN), |(lo, hi), c| (lo.min(c), hi.max(c)));
    let shift = Vec3::new(-(lo.x + hi.x) / 2.0, -lo.y, -(lo.z + hi.z) / 2.0);
    placed(Mat4::from_translation(shift), parts).collect()
}

/// A left and a right `one(hand)`, hand -1 then 1, side by side `apart`,
/// the right turned a little as if dropped.
fn pair(one: impl Fn(f32) -> Vec<Instance>, apart: f32) -> Vec<Instance> {
    let left = Mat4::from_translation(Vec3::Z * -apart / 2.0);
    let right = Mat4::from_translation(Vec3::new(0.03, 0.0, apart / 2.0)) * Mat4::from_rotation_y(-0.25);
    placed(left, one(-1.0)).chain(placed(right, one(1.0))).collect()
}

/// A soft cap with a short peak to the front, +X.
fn cap() -> Vec<Instance> {
    let cloth = [0.5, 0.36, 0.22];
    vec![
        shape(Shape::Sphere, Vec3::Y * 0.02, Vec3::new(0.24, 0.22, 0.24), 0.0, cloth, Material::Fabric),
        shape(
            Shape::Torus,
            Vec3::Y * 0.03,
            Vec3::new(0.25, 0.25, 0.25),
            0.0,
            [0.36, 0.24, 0.14],
            Material::Fabric,
        ),
        part(
            Shape::Cylinder,
            Vec3::new(0.1, 0.02, 0.0),
            Vec3::X,
            Vec3::Y,
            Vec3::new(0.14, 0.014, 0.2),
            [0.36, 0.24, 0.14],
            Material::Fabric,
        ),
        shape(Shape::Sphere, Vec3::Y * 0.135, Vec3::splat(0.03), 0.0, [0.36, 0.24, 0.14], Material::Fabric),
    ]
}

/// A steel helm, crested, its nasal guard to the front, +X.
fn helm() -> Vec<Instance> {
    vec![
        shape(Shape::Sphere, Vec3::Y * 0.04, Vec3::new(0.28, 0.3, 0.28), 0.0, STEEL, Material::Metal),
        along(Shape::Cylinder, Vec3::ZERO, Vec3::Y * 0.05, 0.285, IRON, Material::Metal),
        shape(Shape::Torus, Vec3::Y * 0.05, Vec3::new(0.3, 0.2, 0.3), 0.0, BRASS, Material::Metal),
        part(
            Shape::Torus,
            Vec3::Y * 0.06,
            Vec3::X,
            Vec3::Z,
            Vec3::new(0.29, 0.12, 0.29),
            BRASS,
            Material::Metal,
        ),
        block(Vec3::new(0.14, 0.03, 0.0), Vec3::new(0.02, 0.07, 0.035), IRON, Material::Metal),
        part(
            Shape::Cone,
            Vec3::Y * 0.22,
            Vec3::X,
            Vec3::Y,
            Vec3::new(0.035, 0.05, 0.035),
            BRASS,
            Material::Metal,
        ),
    ]
}

/// A tunic folded in three, collar to -X: each layer's fold rolls round
/// at +X. A sash or, for leather, buckled straps across.
fn tunic(cloth: [f32; 3], trim: [f32; 3], buckled: bool) -> Vec<Instance> {
    let (long, wide, thick) = (0.36, 0.34, 0.03);
    let mut parts = vec![shape(
        Shape::Cylinder,
        Vec3::new(-0.13, 3.0 * thick + 0.002, 0.0),
        Vec3::new(0.07, 0.004, 0.13),
        0.0,
        [0.08, 0.06, 0.05],
        Material::Plain,
    )];
    for layer in 0..3 {
        let y = thick * (layer as f32 + 0.5);
        let shrink = layer as f32 * 0.015;
        let end = long / 2.0 - shrink;
        parts.push(block(
            Vec3::new(-shrink, y, 0.0),
            Vec3::new(long - shrink * 2.0, thick, wide - shrink),
            cloth,
            Material::Fabric,
        ));
        parts.push(part(
            Shape::Capsule,
            Vec3::new(end - shrink, y, 0.0),
            Vec3::Y,
            Vec3::Z,
            Vec3::new(thick, (wide - shrink) / 2.0 - thick / 2.0, thick),
            cloth,
            Material::Fabric,
        ));
    }
    parts.push(part(
        Shape::Torus,
        Vec3::new(-0.13, 3.0 * thick, 0.0),
        Vec3::X,
        Vec3::Y,
        Vec3::new(0.09, 0.15, 0.15),
        trim,
        Material::Fabric,
    ));
    let top = 3.0 * thick;
    if buckled {
        for x in [-0.02, 0.1] {
            parts.push(block(Vec3::new(x, top, 0.0), Vec3::new(0.035, 0.012, wide + 0.01), trim, Material::Fabric));
            parts.push(block(Vec3::new(x, top + 0.008, 0.08), Vec3::new(0.045, 0.01, 0.04), BRASS, Material::Metal));
        }
    } else {
        parts.push(block(Vec3::new(0.05, top, 0.0), Vec3::new(0.05, 0.014, wide + 0.01), trim, Material::Fabric));
        parts.push(block(Vec3::new(0.05, top + 0.006, 0.0), Vec3::new(0.06, 0.016, 0.05), trim, Material::Fabric));
    }
    parts
}

/// A breastplate on its back, neck to -X: a curved shell with a ridge down
/// it, pauldrons at the shoulders, and overlapping lames below.
fn cuirass() -> Vec<Instance> {
    let steel = [0.66, 0.68, 0.72];
    let mut parts = vec![
        shape(Shape::Sphere, Vec3::Y * 0.01, Vec3::new(0.36, 0.2, 0.34), 0.0, steel, Material::Metal),
        block(Vec3::new(0.0, 0.105, 0.0), Vec3::new(0.26, 0.02, 0.018), GROOVE, Material::Metal),
        part(
            Shape::Torus,
            Vec3::new(-0.16, 0.06, 0.0),
            Vec3::X,
            Vec3::Y,
            Vec3::new(0.09, 0.2, 0.15),
            BRASS,
            Material::Metal,
        ),
    ];
    for side in [-1.0, 1.0] {
        let at = Vec3::new(-0.12, 0.02, side * 0.2);
        parts.push(shape(Shape::Sphere, at, Vec3::new(0.15, 0.08, 0.12), 0.0, steel, Material::Metal));
        parts.push(part(
            Shape::Ring,
            at + Vec3::Y * 0.01,
            Vec3::X,
            Vec3::Y,
            Vec3::new(0.15, 0.4, 0.12),
            BRASS,
            Material::Metal,
        ));
    }
    for (k, x) in [0.18, 0.22, 0.26].into_iter().enumerate() {
        let wide = 0.3 - k as f32 * 0.03;
        parts.push(part(
            Shape::Box,
            Vec3::new(x, 0.03 - k as f32 * 0.008, 0.0),
            Vec3::new(0.97, -0.24, 0.0),
            Vec3::new(0.24, 0.97, 0.0),
            Vec3::new(0.05, 0.014, wide),
            steel,
            Material::Metal,
        ));
    }
    parts
}

/// A glove lying palm down, fingers along +X, thumb to +Z; plated over
/// the knuckles if `armoured`.
fn glove(hand: f32, color: [f32; 3], m: Material, armoured: bool) -> Vec<Instance> {
    let finger = |z: f32, long: f32| {
        part(
            Shape::Capsule,
            Vec3::new(0.075 + long / 2.0, 0.018, z),
            Vec3::Y,
            Vec3::X,
            Vec3::new(0.026, long / 2.0, 0.026),
            color,
            m,
        )
    };
    let mut parts = vec![
        block(Vec3::Y * 0.02, Vec3::new(0.11, 0.04, 0.1), color, m),
        part(
            Shape::Cylinder,
            Vec3::new(-0.09, 0.03, 0.0),
            Vec3::Y,
            Vec3::X,
            Vec3::new(0.06, 0.08, 0.12),
            color,
            m,
        ),
        finger(-0.036, 0.07),
        finger(-0.012, 0.085),
        finger(0.012, 0.08),
        finger(0.036, 0.065),
        part(
            Shape::Capsule,
            Vec3::new(0.03, 0.018, hand * 0.07),
            Vec3::Y,
            Vec3::new(0.6, 0.0, hand * 0.8),
            Vec3::new(0.028, 0.03, 0.028),
            color,
            m,
        ),
    ];
    if armoured {
        parts.push(block(Vec3::new(0.055, 0.045, 0.0), Vec3::new(0.03, 0.015, 0.1), IRON, Material::Metal));
        parts.push(part(
            Shape::Cone,
            Vec3::new(-0.11, 0.035, 0.0),
            Vec3::Y,
            -Vec3::X,
            Vec3::new(0.08, 0.06, 0.14),
            color,
            m,
        ));
    }
    parts
}

/// An ice pick lying flat: a leather-wrapped shaft along +X, its curved
/// pick hooking to -Z and a small adze to +Z.
fn pick() -> Vec<Instance> {
    let tip = Vec3::new(0.3, 0.015, 0.0);
    vec![
        along(Shape::Cylinder, Vec3::new(-0.02, 0.015, 0.0), tip, 0.026, DARK, Material::Metal),
        along(Shape::Cylinder, Vec3::new(-0.02, 0.015, 0.0), Vec3::new(0.11, 0.015, 0.0), 0.034, LEATHER, Material::Fabric),
        block(tip, Vec3::new(0.04, 0.03, 0.05), IRON, Material::Metal),
        rod(tip, tip + Vec3::new(-0.03, 0.0, -0.09), [0.016, 0.022], STEEL, Material::Metal),
        part(
            Shape::Cone,
            tip + Vec3::new(-0.06, 0.0, -0.13),
            Vec3::Y,
            Vec3::new(-0.6, 0.0, -0.8),
            Vec3::new(0.016, 0.07, 0.022),
            STEEL,
            Material::Metal,
        ),
        block(tip + Vec3::Z * 0.045, Vec3::new(0.05, 0.016, 0.04), STEEL, Material::Metal),
    ]
}

/// A boot standing, toe to +X; a shin plate and knee cop if `armoured`.
fn boot(color: [f32; 3], m: Material, armoured: bool) -> Vec<Instance> {
    let mut parts = vec![
        along(Shape::Cylinder, Vec3::new(-0.03, 0.03, 0.0), Vec3::new(-0.03, 0.24, 0.0), 0.1, color, m),
        shape(Shape::Torus, Vec3::new(-0.03, 0.24, 0.0), Vec3::new(0.11, 0.15, 0.11), 0.0, color, m),
        part(
            Shape::Capsule,
            Vec3::new(0.03, 0.045, 0.0),
            Vec3::Y,
            Vec3::X,
            Vec3::new(0.085, 0.06, 0.09),
            color,
            m,
        ),
        block(Vec3::new(0.02, 0.008, 0.0), Vec3::new(0.21, 0.016, 0.09), [0.15, 0.1, 0.07], Material::Fabric),
    ];
    if armoured {
        parts.push(part(
            Shape::Cylinder,
            Vec3::new(0.0, 0.15, 0.0),
            Vec3::Y,
            Vec3::Z,
            Vec3::new(0.06, 0.2, 0.15),
            IRON,
            Material::Metal,
        ));
        parts.push(shape(
            Shape::Sphere,
            Vec3::new(0.0, 0.25, 0.0),
            Vec3::new(0.06, 0.07, 0.08),
            0.0,
            STEEL,
            Material::Metal,
        ));
    }
    parts
}

/// How far across a wind fire wheel is, rim to rim.
pub(super) const WHEEL: f32 = 0.3;
const WHEEL_RED: [f32; 3] = [0.78, 0.16, 0.08];
const FLAME: [f32; 3] = [1.0, 0.42, 0.08];
const FLAME_CORE: [f32; 3] = [1.0, 0.82, 0.3];

/// A wind fire wheel standing on the ground, rolling toward +X with its
/// axle along Z: a gold rim round a red disc and spokes turned `spin`
/// radians, flames licking up and back off the rim, swaying by `flicker`.
pub(super) fn fire_wheel(spin: f32, flicker: f32) -> Vec<Instance> {
    let r = WHEEL / 2.0;
    let hub = Vec3::Y * r;
    let round = |k: f32| Vec3::new(WHEEL * k, 0.06, WHEEL * k);
    let rim = |a: f32, k: f32| hub + Vec3::new(a.cos(), a.sin(), 0.0) * (r * k);
    let mut parts = vec![
        part(Shape::Ring, hub, Vec3::X, Vec3::Z, round(1.0) + Vec3::Y * 0.3, GOLD, Material::Metal),
        part(Shape::Ring, hub, Vec3::X, Vec3::Z, round(0.84) + Vec3::Y * 0.2, GOLD, Material::Metal),
        part(
            Shape::Cylinder,
            hub,
            Vec3::X,
            Vec3::Z,
            round(0.84) * Vec3::new(1.0, 0.15, 1.0),
            WHEEL_RED,
            Material::Metal,
        ),
        part(Shape::Cylinder, hub, Vec3::X, Vec3::Z, Vec3::new(0.06, 0.05, 0.06), GOLD, Material::Metal),
    ];
    for k in 0..4 {
        let a = spin + k as f32 * FRAC_PI_2;
        parts.push(rod(rim(a, 0.15), rim(a, 0.85), [0.014, 0.02], GOLD, Material::Metal));
    }
    // Flames stream off the rim's upper part, leaning back from the way
    // it rolls.
    for k in 0..5 {
        let a = 0.5 + k as f32 * 0.55;
        let sway = (flicker * 9.0 + k as f32 * 1.7).sin();
        let tall = 0.08 + 0.025 * sway + 0.03 * a.sin();
        let base = rim(a, 1.0);
        let up = (Vec3::new(a.cos(), a.sin(), 0.0) + Vec3::new(-0.9, 0.8 + 0.15 * sway, 0.0)).normalize();
        let lean = up.cross(Vec3::Z);
        let tongue = |grow: f32, width: f32, color| {
            part(
                Shape::Cone,
                base + up * (tall * grow / 2.0),
                lean,
                up,
                Vec3::new(width, tall * grow, width * 0.6),
                color,
                Material::Glow,
            )
        };
        parts.push(tongue(1.0, 0.05, FLAME));
        parts.push(tongue(0.55, 0.026, FLAME_CORE));
    }
    parts
}

/// A gold band lying flat, its stone in the grade's colour.
fn ring(stone: [f32; 3]) -> Vec<Instance> {
    vec![
        shape(Shape::Torus, Vec3::Y * 0.04, Vec3::new(0.2, 0.27, 0.2), 0.0, GOLD, Material::Metal),
        along(Shape::Cylinder, Vec3::new(0.08, 0.03, 0.0), Vec3::new(0.08, 0.085, 0.0), 0.06, GOLD, Material::Metal),
        shape(
            Shape::Sphere,
            Vec3::new(0.08, 0.09, 0.0),
            Vec3::new(0.06, 0.045, 0.06),
            0.0,
            stone,
            Material::Glow,
        ),
    ]
}

/// A pendant on a loop of chain, its stone in the grade's colour.
fn amulet(stone: [f32; 3]) -> Vec<Instance> {
    let mut parts = vec![
        part(
            Shape::Cylinder,
            Vec3::new(0.15, 0.008, 0.0),
            Vec3::X,
            Vec3::Y,
            Vec3::new(0.11, 0.016, 0.09),
            GOLD,
            Material::Metal,
        ),
        part(
            Shape::Ring,
            Vec3::new(0.15, 0.012, 0.0),
            Vec3::X,
            Vec3::Y,
            Vec3::new(0.115, 0.5, 0.095),
            BRASS,
            Material::Metal,
        ),
        shape(
            Shape::Sphere,
            Vec3::new(0.15, 0.02, 0.0),
            Vec3::new(0.05, 0.03, 0.045),
            0.0,
            stone,
            Material::Glow,
        ),
    ];
    let links = 22;
    for k in 0..links {
        let a = k as f32 / links as f32 * std::f32::consts::TAU;
        let at = Vec3::new(-0.02 + a.cos() * 0.12, 0.006, a.sin() * 0.1);
        let run = Vec3::new(-a.sin() * 0.12, 0.0, a.cos() * 0.1).normalize();
        // Each link turned a quarter from the last, as chain lies.
        let hole = if k % 2 == 0 { Vec3::Y } else { Vec3::Y.cross(run) };
        parts.push(part(Shape::Torus, at, run, hole, Vec3::new(0.03, 0.12, 0.018), GOLD, Material::Metal));
    }
    parts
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
        part(
            Shape::Ring,
            at,
            side,
            up,
            Vec3::new(COIN * 1.02, COIN_THICK / 0.07, COIN * 1.02),
            BRASS,
            Material::Metal,
        ),
        part(
            Shape::Cylinder,
            at + up * COIN_THICK / 2.0,
            side,
            up,
            Vec3::new(COIN * 0.55, 0.006, COIN * 0.55),
            [0.85, 0.58, 0.2],
            Material::Metal,
        ),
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
        along(Shape::Cylinder, Vec3::Y * 0.23, Vec3::Y * 0.33, 0.062, GLASS, Material::Plain),
        shape(Shape::Torus, Vec3::Y * 0.33, Vec3::new(0.08, 0.12, 0.08), 0.0, GLASS, Material::Plain),
        along(Shape::Cylinder, Vec3::Y * 0.31, Vec3::Y * 0.37, 0.05, [0.62, 0.45, 0.28], Material::Wood),
        along(Shape::Cylinder, Vec3::Y * 0.36, Vec3::Y * 0.39, 0.058, [0.62, 0.45, 0.28], Material::Wood),
        shape(
            Shape::Sphere,
            Vec3::new(0.045, 0.2, 0.05),
            Vec3::new(0.02, 0.045, 0.02),
            0.6,
            [1.0, 1.0, 1.0],
            Material::Glow,
        ),
    ]
}

/// A long bone: a shaft swelling to two knobs at each end.
fn bone() -> Vec<Instance> {
    let c = ore_color(Stuff::Bone);
    let r = 0.04;
    let mut parts = vec![part(
        Shape::Capsule,
        Vec3::Y * r,
        Vec3::Y,
        Vec3::X,
        Vec3::new(0.06, 0.19, 0.06),
        c,
        Material::Plain,
    )];
    for end in [-1.0, 1.0] {
        parts.push(part(
            Shape::Cone,
            Vec3::new(end * 0.17, r, 0.0),
            Vec3::Y,
            -Vec3::X * end,
            Vec3::new(0.09, 0.1, 0.075),
            c,
            Material::Plain,
        ));
        for side in [-1.0, 1.0] {
            parts.push(shape(
                Shape::Sphere,
                Vec3::new(end * 0.225, r, side * 0.03),
                Vec3::new(0.075, 2.0 * r, 0.07),
                0.0,
                c,
                Material::Plain,
            ));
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
    let flat = |at: Vec3, run: Vec3, long: f32, wide: f32, color| {
        part(
            Shape::Capsule,
            at,
            Vec3::Y,
            run.normalize(),
            Vec3::new(0.025, long / 2.0, wide),
            color,
            Material::Fabric,
        )
    };
    let mut parts = vec![
        shape(Shape::Blob, Vec3::Y * 0.025, Vec3::new(0.5, 0.05, 0.36), 0.0, fur, Material::Fabric),
        shape(
            Shape::Blob,
            Vec3::new(-0.08, 0.05, 0.0),
            Vec3::new(0.26, 0.03, 0.34),
            0.0,
            skin,
            Material::Fabric,
        ),
        shape(
            Shape::Blob,
            Vec3::new(-0.05, 0.07, 0.0),
            Vec3::new(0.26, 0.05, 0.34),
            0.08,
            fur,
            Material::Fabric,
        ),
        shape(Shape::Blob, Vec3::new(0.3, 0.025, 0.0), Vec3::new(0.14, 0.05, 0.12), 0.0, fur, Material::Fabric),
        part(
            Shape::Cone,
            Vec3::new(0.32, 0.05, -0.05),
            Vec3::X,
            Vec3::Y,
            Vec3::new(0.04, 0.05, 0.02),
            dark,
            Material::Fabric,
        ),
        part(
            Shape::Cone,
            Vec3::new(0.32, 0.05, 0.05),
            Vec3::X,
            Vec3::Y,
            Vec3::new(0.04, 0.05, 0.02),
            dark,
            Material::Fabric,
        ),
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
        parts.push(along(Shape::Cylinder, at(-half), at(half), w, bark, Material::Bark));
        for end in [-1.0, 1.0] {
            parts.push(along(Shape::Cylinder, at(end * (half - 0.01)), at(end * (half + 0.008)), w * 0.88, grain, Material::Plain));
        }
    }
    for x in [-0.12, 0.12] {
        parts.push(part(
            Shape::Ring,
            Vec3::new(x, w * 0.85, 0.0),
            Vec3::Y,
            Vec3::X,
            Vec3::new(0.25, 0.3, 0.24),
            twine,
            Material::Fabric,
        ));
    }
    parts
}

/// A rough lump of rock shot through with veins and nuggets of `metal`.
fn ore(metal: [f32; 3]) -> Vec<Instance> {
    let rock = [0.52, 0.5, 0.48];
    let (c, half) = (Vec3::Y * 0.1, Vec3::new(0.19, 0.13, 0.16));
    let mut parts = vec![
        shape(Shape::Blob, c, half * 2.0, 0.3, rock, Material::Stone),
        shape(
            Shape::Blob,
            Vec3::new(0.12, 0.13, -0.06),
            Vec3::new(0.2, 0.18, 0.18),
            2.0,
            rock,
            Material::Stone,
        ),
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
    let mut parts = vec![shape(
        Shape::Blob,
        Vec3::Y * 0.03,
        Vec3::new(0.26, 0.08, 0.22),
        0.0,
        [0.2, 0.18, 0.22],
        Material::Stone,
    )];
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
        parts.push(part(
            Shape::Cylinder,
            foot + up * body / 2.0,
            side,
            up,
            Vec3::new(wide, body, wide),
            c,
            Material::Metal,
        ));
        parts.push(part(
            Shape::Cone,
            foot + up * (body + (long - body) / 2.0),
            side,
            up,
            Vec3::new(wide, long - body, wide),
            c,
            Material::Metal,
        ));
    }
    parts.push(shape(
        Shape::Sphere,
        Vec3::Y * 0.1,
        Vec3::new(0.05, 0.14, 0.05),
        0.0,
        [0.8, 0.55, 1.0],
        Material::Glow,
    ));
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

    #[test]
    fn an_icon_is_baked_per_look_and_each_look_draws_its_grades() {
        let mut files = std::collections::BTreeSet::new();
        for base in Base::ALL {
            for grade in Grade::ALL {
                assert!(look(base, grade) <= grade);
                assert_eq!(item(base, look(base, grade)), item(base, grade), "{base:?} {grade:?}");
                files.insert(icon_file(base, grade));
            }
        }
        assert_eq!(icon_file(Base::Cap, Grade::Divine), "cap-crude.webp");
        assert_ne!(icon_file(Base::Ring, Grade::Fine), icon_file(Base::Ring, Grade::Spirit));
        assert!(files.len() < Base::ALL.len() * 3, "{} icons", files.len());
    }

    #[test]
    fn a_dropped_weapon_lies_on_the_ground_over_where_it_fell() {
        for base in Base::WEAPONS.into_iter().filter(|b| *b != Base::Shield).chain([Base::Bow]) {
            let parts = loot_parts(LootKind::Item(base, Grade::Mundane));
            let (lo, hi) = corners(&parts).fold((Vec3::MAX, Vec3::MIN), |(lo, hi), c| (lo.min(c), hi.max(c)));
            assert!(lo.y.abs() < 1e-4, "{base:?} lowest at {}", lo.y);
            assert!(hi.y < 0.3, "{base:?} lies flat, not {} tall", hi.y);
            assert!((lo.x + hi.x).abs() < 1e-4 && (lo.z + hi.z).abs() < 1e-4, "{base:?} spans {lo} to {hi}");
        }
    }
}
