//! Trees grown the way the forest's best trees are built: real wood for
//! the trunk and boughs, and the leaves as cards, each cluster of leaves
//! three cards crossed through one another over a painted sprite. Their
//! normals point out from the crown, so the cards shade as one rounded
//! mass rather than as flat planes.

use lightrender::Material;
use glam::{Quat, Vec3};

use super::grow::{Rng, tube};
use super::{Layers, Model, Result, Vertex, paint, snorm};

/// The kinds of tree, each grown from a seed into several variants.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Species {
    /// Slender and white, small clusters up a trunk that reaches the top.
    Birch,
    /// A beech or a maple: a stout trunk forking into a broad round crown.
    Broadleaf,
    /// A spruce or a fir: whorls of drooping boughs, tier on tier, up a
    /// trunk that tapers to a point.
    Spruce,
}

impl Species {
    pub(crate) fn named(name: &str) -> Option<Species> {
        [Species::Birch, Species::Broadleaf, Species::Spruce].into_iter().find(|s| s.name() == name)
    }

    fn name(self) -> &'static str {
        match self {
            Species::Birch => "birch",
            Species::Broadleaf => "broadleaf",
            Species::Spruce => "spruce",
        }
    }

    fn shape(self) -> &'static Shape {
        match self {
            Species::Birch => &BIRCH,
            Species::Broadleaf => &BROADLEAF,
            Species::Spruce => &SPRUCE,
        }
    }
}

/// How one order of boughs grows off the wood it springs from.
struct Order {
    /// How many spring from each parent, least and most.
    count: [u32; 2],
    /// The stretch of the parent they spring from, 0 at its base, 1 at its
    /// tip.
    along: [f32; 2],
    /// Off the parent, in radians.
    angle: f32,
    /// As a fraction of the parent's length, at the base of that stretch
    /// and at its end.
    length: [f32; 2],
    /// How far each metre turns toward the ground: negative turns up.
    droop: f32,
    sides: usize,
    rings: usize,
}

/// Where a tree's leaves grow.
enum Leaves {
    /// Clusters of three crossed cards along the last boughs, `size` metres
    /// across, `per_bough` to each.
    Clusters { size: f32, per_bough: usize },
    /// Sprays of needles laid along each bough, a flat card and one
    /// crossed under it, `width` of the bough's length across.
    Sprays { width: f32 },
}

/// A species' habit: how tall, how its boughs branch, how its leaves grow.
struct Shape {
    height: [f32; 2],
    /// The trunk's radius at the ground.
    radius: f32,
    /// How far up the trunk runs, as a fraction of the height; past it the
    /// crown is boughs alone.
    trunk: f32,
    /// How much the trunk wanders from straight, in radians per metre.
    wander: f32,
    trunk_sides: usize,
    orders: &'static [Order],
    leaves: Leaves,
}

const BIRCH: Shape = Shape {
    height: [9.0, 11.5],
    radius: 0.17,
    trunk: 0.97,
    wander: 0.04,
    trunk_sides: 7,
    orders: &[
        Order {
            count: [12, 15],
            along: [0.3, 0.95],
            angle: 0.75,
            length: [0.3, 0.12],
            droop: 0.12,
            sides: 4,
            rings: 4,
        },
        Order {
            count: [2, 3],
            along: [0.35, 0.9],
            angle: 0.7,
            length: [0.5, 0.35],
            droop: 0.35,
            sides: 3,
            rings: 3,
        },
    ],
    leaves: Leaves::Clusters { size: 1.25, per_bough: 3 },
};

const BROADLEAF: Shape = Shape {
    height: [8.5, 10.5],
    radius: 0.3,
    trunk: 0.7,
    wander: 0.05,
    trunk_sides: 8,
    orders: &[
        Order {
            count: [7, 9],
            along: [0.4, 1.0],
            angle: 0.8,
            length: [0.75, 0.45],
            droop: -0.02,
            sides: 6,
            rings: 5,
        },
        Order {
            count: [4, 5],
            along: [0.3, 0.95],
            angle: 0.75,
            length: [0.55, 0.35],
            droop: 0.08,
            sides: 4,
            rings: 3,
        },
    ],
    leaves: Leaves::Clusters { size: 1.9, per_bough: 3 },
};

const SPRUCE: Shape = Shape {
    height: [9.0, 12.0],
    radius: 0.26,
    trunk: 1.0,
    wander: 0.015,
    trunk_sides: 7,
    orders: &[Order {
        count: [44, 50],
        along: [0.18, 0.97],
        angle: 1.3,
        length: [0.34, 0.05],
        droop: 0.1,
        sides: 4,
        rings: 3,
    }],
    leaves: Leaves::Sprays { width: 1.3 },
};

/// The layers a tree is drawn with.
struct TreeLayers {
    bark: u8,
    leaves: u8,
}

impl TreeLayers {
    fn of(species: Species, layers: &mut Layers) -> Result<TreeLayers> {
        let bark = match species {
            Species::Birch => layers.painted("birch bark", paint::birch_bark)?,
            Species::Broadleaf | Species::Spruce => layers.painted("furrowed bark", paint::furrowed_bark)?,
        };
        let leaves = match species.shape().leaves {
            Leaves::Clusters { .. } => layers.painted("leaf cluster", paint::leaf_cluster)?,
            Leaves::Sprays { .. } => layers.painted("needle spray", paint::needle_spray)?,
        };
        Ok(TreeLayers { bark, leaves })
    }
}

/// A bough as it has grown: its rings, base to tip, and its length.
struct Bough {
    rings: Vec<(Vec3, f32)>,
    length: f32,
    order: usize,
}

impl Bough {
    /// Where along it `t` of the way lies, and its radius there.
    fn at(&self, t: f32) -> (Vec3, f32, Vec3) {
        let f = t.clamp(0.0, 1.0) * (self.rings.len() - 1) as f32;
        let i = (f.floor() as usize).min(self.rings.len() - 2);
        let k = f - i as f32;
        let (a, b) = (self.rings[i], self.rings[i + 1]);
        (a.0.lerp(b.0, k), a.1 + (b.1 - a.1) * k, (b.0 - a.0).normalize_or(Vec3::Y))
    }
}

/// Where a length of wood starts, which way, how long, and how thick.
struct Sprout {
    base: Vec3,
    dir: Vec3,
    length: f32,
    radius: f32,
}

/// Grows wood from `from`: `rings` rings, tapering to a fifth of its
/// radius, turning toward the ground by `droop` a metre and wandering by
/// `wander`.
fn grow(rng: &mut Rng, from: Sprout, rings: usize, droop: f32, wander: f32) -> Vec<(Vec3, f32)> {
    let Sprout { base, dir, length, radius } = from;
    let step = length / (rings - 1) as f32;
    let mut dir = dir.normalize();
    let mut at = base;
    (0..rings)
        .map(|i| {
            let t = i as f32 / (rings - 1) as f32;
            let ring = (at, radius * (1.0 - 0.8 * t));
            let jitter = Vec3::new(rng.range(-1.0, 1.0), rng.range(-1.0, 1.0), rng.range(-1.0, 1.0));
            dir = (dir + (jitter * wander - Vec3::Y * droop) * step).normalize_or(dir);
            at += dir * step;
            ring
        })
        .collect()
}

/// Tree `variant` of `species`, or, `far`, its twin for the distance: the
/// same wood grown from the same seed, but only the trunk and the first
/// boughs drawn, every other ring, and one bigger cluster of leaves where
/// three would be.
pub(crate) fn tree(species: Species, variant: u64, far: bool, layers: &mut Layers) -> Result<Model> {
    let shape = species.shape();
    let tl = TreeLayers::of(species, layers)?;
    let mut rng = Rng(0x7e3e ^ (variant << 16) ^ ((species as u64) << 32));
    let height = rng.range(shape.height[0], shape.height[1]);

    let trunk_rings = 8;
    let trunk_long = height * shape.trunk;
    let lean = Vec3::new(rng.range(-0.05, 0.05), 1.0, rng.range(-0.05, 0.05));
    let mut boughs = vec![Bough {
        rings: grow(
            &mut rng,
            Sprout {
                base: Vec3::new(0.0, -0.2, 0.0),
                dir: lean,
                length: trunk_long + 0.2,
                radius: shape.radius,
            },
            trunk_rings,
            0.0,
            shape.wander,
        ),
        length: trunk_long,
        order: 0,
    }];
    // Each order springs from the last, turning round its parent by the
    // golden angle so no two boughs overlap.
    let mut parents = vec![0];
    for (o, order) in shape.orders.iter().enumerate() {
        let mut next = Vec::new();
        for &p in &parents {
            let n = order.count[0] + (rng.unit() * (order.count[1] - order.count[0] + 1) as f32) as u32;
            let mut turn = rng.range(0.0, std::f32::consts::TAU);
            for k in 0..n {
                let s = (k as f32 + rng.range(0.2, 0.8)) / n as f32;
                let t = order.along[0] + (order.along[1] - order.along[0]) * s;
                let parent = &boughs[p];
                let (at, radius, ahead) = parent.at(t);
                turn += 2.39996 + rng.range(-0.3, 0.3);
                let side = Quat::from_axis_angle(ahead, turn) * ahead.any_orthonormal_vector();
                let angle = order.angle + rng.range(-0.15, 0.15);
                let dir = ahead * angle.cos() + side * angle.sin();
                let length = parent.length * (order.length[0] + (order.length[1] - order.length[0]) * s) * rng.range(0.85, 1.15);
                let sprout = Sprout {
                    base: at,
                    dir,
                    length,
                    radius: radius * 0.7,
                };
                let rings = grow(&mut rng, sprout, order.rings, order.droop, 0.15);
                next.push(boughs.len());
                boughs.push(Bough { rings, length, order: o + 1 });
            }
        }
        parents = next;
    }

    let mut out = Model {
        vertices: Vec::new(),
        indices: Vec::new(),
    };
    for b in &boughs {
        let sides = if b.order == 0 { shape.trunk_sides } else { shape.orders[b.order - 1].sides };
        if !far {
            tube(&mut out, &b.rings, sides, tl.bark)?;
        } else if b.order == 0 || b.order < shape.orders.len() {
            let last = b.rings.len() - 1;
            let rings: Vec<(Vec3, f32)> = b.rings.iter().enumerate().filter(|&(i, _)| i % 2 == 0 || i == last).map(|(_, r)| *r).collect();
            tube(&mut out, &rings, sides.saturating_sub(2).max(3), tl.bark)?;
        }
    }
    let crown = Crown::of(species, &boughs, &parents);
    match shape.leaves {
        Leaves::Clusters { size, per_bough } => {
            // Far off, one bigger cluster where `per_bough` would be,
            // kept inside the crown they fill.
            let (per_bough, size, step) = if far { (1, size * 1.5, 0.0) } else { (per_bough, size, 0.2) };
            for &p in &parents {
                for k in 0..per_bough {
                    let t = 1.0 - step * k as f32 - if far { 0.15 } else { 0.0 };
                    let (at, _, _) = boughs[p].at(t);
                    let s = size * rng.range(0.8, 1.15);
                    cluster(&mut out, &mut rng, at, s, &crown, tl.leaves)?;
                }
            }
        }
        Leaves::Sprays { width } => {
            for &p in &parents {
                spray(&mut out, &boughs[p], width, &crown, tl.leaves)?;
            }
            // The leader: a spray standing up at the top.
            let top = boughs[0].at(1.0).0;
            let leader = Bough {
                rings: vec![(top - Vec3::Y * 1.2, 0.05), (top + Vec3::Y * 0.5, 0.01)],
                length: 1.7,
                order: 1,
            };
            spray(&mut out, &leader, width * 0.6, &crown, tl.leaves)?;
        }
    }
    Ok(out)
}

/// What the leaves' normals point away from: the crown's middle, or for a
/// tall narrow crown, its axis.
pub(crate) enum Crown {
    Ball(Vec3),
    Axis,
}

impl Crown {
    fn of(species: Species, boughs: &[Bough], tips: &[usize]) -> Crown {
        match species {
            Species::Spruce => Crown::Axis,
            Species::Birch | Species::Broadleaf => {
                let sum: Vec3 = tips.iter().map(|&t| boughs[t].at(1.0).0).sum();
                Crown::Ball(sum / tips.len().max(1) as f32)
            }
        }
    }

    /// Outward from the crown at `p`.
    pub(crate) fn out(&self, p: Vec3) -> Vec3 {
        match *self {
            Crown::Ball(c) => (p - c).normalize_or(Vec3::Y),
            // Out from the trunk and a little up, as a cone's side faces.
            Crown::Axis => (Vec3::new(p.x, 0.0, p.z).normalize_or(Vec3::X) + Vec3::Y * 0.45).normalize(),
        }
    }
}

/// How much of a leaf card's own normal its vertices keep: a little, so
/// the crown isn't wholly smooth.
const CARD_NORMAL: f32 = 0.25;

/// One card of leaves: corners in order round it, their texture
/// coordinates, and the crown they belong to.
fn card(out: &mut Model, corners: [Vec3; 4], uvs: [[f32; 2]; 4], crown: &Crown, layer: u8) -> Result<()> {
    let face = (corners[1] - corners[0]).cross(corners[3] - corners[0]).normalize_or(Vec3::Y);
    let base = u16::try_from(out.vertices.len())?;
    for (p, uv) in corners.into_iter().zip(uvs) {
        let round = crown.out(p);
        // Both faces draw with these normals: take the face's side that
        // agrees with the crown.
        let face = if face.dot(round) < 0.0 { -face } else { face };
        out.vertices.push(Vertex {
            position: p.to_array(),
            normal: snorm(round.lerp(face, CARD_NORMAL).normalize()),
            uv,
            layer,
            shade: 255,
            material: Material::Foliage,
        });
    }
    out.indices.extend([0, 1, 2, 0, 2, 3].map(|i| base + i));
    u16::try_from(out.vertices.len()).map_err(|_| "over 65535 vertices")?;
    Ok(())
}

const WHOLE: [[f32; 2]; 4] = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];

/// A cluster of leaves at `at`, `size` across: three cards through one
/// another at right angles, turned at random.
fn cluster(out: &mut Model, rng: &mut Rng, at: Vec3, size: f32, crown: &Crown, layer: u8) -> Result<()> {
    let turn = Quat::from_euler(
        glam::EulerRot::YXZ,
        rng.range(0.0, std::f32::consts::TAU),
        rng.range(-0.5, 0.5),
        rng.range(-0.5, 0.5),
    );
    let h = size / 2.0;
    for (u, v) in [(Vec3::X, Vec3::Y), (Vec3::Z, Vec3::Y), (Vec3::X, Vec3::Z)] {
        let (u, v) = (turn * u * h, turn * v * h);
        card(out, [at - u - v, at + u - v, at + u + v, at - u + v], WHOLE, crown, layer)?;
    }
    Ok(())
}

/// A bough's needles: a card laid flat along it, its sides drooping, and
/// one standing through it, the spray's twig running from the bough's
/// base to its tip.
fn spray(out: &mut Model, bough: &Bough, width: f32, crown: &Crown, layer: u8) -> Result<()> {
    let (base, _, ahead) = bough.at(0.0);
    let (tip, _, _) = bough.at(1.0);
    let across = ahead.cross(Vec3::Y).normalize_or(Vec3::X) * (bough.length * width / 2.0);
    let up = across.cross(tip - base).normalize_or(Vec3::Y) * (bough.length * width / 2.0);
    let up = if up.y < 0.0 { -up } else { up };
    let droop = -up * 0.35;
    let flat = [base - across + droop, base + across + droop, tip + across + droop, tip - across + droop];
    card(out, flat, WHOLE, crown, layer)?;
    let standing = [base - up * 0.3, base + up, tip + up, tip - up * 0.3];
    card(out, standing, WHOLE, crown, layer)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Species; 3] = [Species::Birch, Species::Broadleaf, Species::Spruce];

    #[test]
    fn every_tree_is_under_its_triangle_budget_and_grows_the_same_from_its_seed() {
        let mut layers = Layers::default();
        for species in ALL {
            for variant in 0..3 {
                let t = tree(species, variant, false, &mut layers).unwrap();
                let triangles = t.indices.len() / 3;
                assert!((600..3500).contains(&triangles), "{species:?} {variant}: {triangles} triangles");
                let again = tree(species, variant, false, &mut layers).unwrap();
                assert_eq!(t.indices, again.indices);
                assert!(
                    t.vertices
                        .iter()
                        .zip(&again.vertices)
                        .all(|(a, b)| a.position == b.position && a.normal == b.normal)
                );
                let other = tree(species, variant + 1, false, &mut layers).unwrap();
                assert!(other.vertices.len() != t.vertices.len() || other.vertices[0].position != t.vertices[0].position);
                let top = t.vertices.iter().map(|v| v.position[1]).fold(0.0, f32::max);
                assert!((7.0..14.0).contains(&top), "{species:?} {variant} stands {top} m");
            }
        }
    }

    #[test]
    fn leaves_face_out_from_the_crown_and_wood_does_not_count_as_leaves() {
        let mut layers = Layers::default();
        for species in ALL {
            for far in [false, true] {
                let t = tree(species, 0, far, &mut layers).unwrap();
                let leaves: Vec<&Vertex> = t.vertices.iter().filter(|v| v.material == Material::Foliage).collect();
                assert!(leaves.len() > 60, "{species:?} has {} leaf corners", leaves.len());
                let crown = match species {
                    Species::Spruce => Crown::Axis,
                    _ => Crown::Ball(leaves.iter().map(|v| Vec3::from(v.position)).sum::<Vec3>() / leaves.len() as f32),
                };
                let outward = leaves
                    .iter()
                    .filter(|v| {
                        let n = Vec3::new(v.normal[0].into(), v.normal[1].into(), v.normal[2].into()) / 127.0;
                        n.dot(crown.out(Vec3::from(v.position))) > 0.5
                    })
                    .count();
                // A cluster's corners may poke past the middle the normals were
                // taken from, but nearly all face out.
                assert!(outward * 100 >= leaves.len() * 95, "{species:?}: {outward} of {} face out", leaves.len());
                let bark = t.vertices.iter().filter(|v| v.material == Material::Plain).count();
                let least = if far { 20 } else { 100 };
                assert!(bark > least, "{species:?} has {bark} corners of wood");
            }
        }
    }
}
