//! The models the baker makes itself rather than reads from a GLB, and the
//! textures it paints for them.

use lightrender::Material;
use glam::Vec3;

use super::{Layers, Model, Result, Vertex, paint, snorm, tree};

type Make = fn(&mut Layers) -> Result<Model>;

/// Every generated model but the trees, by the name `@NAME` gives it on
/// the command line.
const GENERATED: [(&str, Make); 3] = [("grass", grass), ("stump", stump), ("log", log)];

/// Makes the model `@NAME` names: one of `GENERATED`, or a tree as
/// `SPECIES-VARIANT`, such as `birch-0`, with `-far` for its far twin.
pub(crate) fn make(name: &str, layers: &mut Layers) -> Option<Result<Model>> {
    if let Some(&(_, make)) = GENERATED.iter().find(|(n, _)| *n == name) {
        return Some(make(layers));
    }
    let (name, far) = match name.strip_suffix("-far") {
        Some(name) => (name, true),
        None => (name, false),
    };
    let (species, variant) = name.split_once('-')?;
    Some(tree::tree(tree::Species::named(species)?, variant.parse().ok()?, far, layers))
}

/// SplitMix64: the same seed paints and grows the same bytes on every
/// machine.
pub(crate) struct Rng(pub u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    pub fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }

    pub fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.unit()
    }
}

/// A clump of grass: three cards crossed at 60 degrees, each folded down
/// its middle so the clump has depth from every side, 12 triangles. Every
/// normal points up, so the clump takes the light just as the land under
/// it does and its roots melt into the ground.
fn grass(layers: &mut Layers) -> Result<Model> {
    let layer = layers.painted("grass blades", paint::blades)?;
    const WIDE: f32 = 1.0;
    const TALL: f32 = 0.6;
    // How far each half of a card folds back from flat.
    const FOLD: f32 = 0.35;
    let mut out = Model {
        vertices: Vec::new(),
        indices: Vec::new(),
    };
    for card in 0..3 {
        let turn = glam::Quat::from_rotation_y(card as f32 * std::f32::consts::FRAC_PI_3);
        for half in [-1.0f32, 1.0] {
            let edge = Vec3::new(half * WIDE / 2.0 * FOLD.cos(), 0.0, WIDE / 2.0 * FOLD.sin());
            let corners = [
                (Vec3::ZERO, 0.5, 1.0),
                (edge, 0.5 + half / 2.0, 1.0),
                (edge * 1.2 + Vec3::Y * TALL, 0.5 + half / 2.0, 0.0),
                (Vec3::Y * TALL, 0.5, 0.0),
            ];
            let base = u16::try_from(out.vertices.len())?;
            for (p, u, v) in corners {
                out.vertices.push(Vertex {
                    position: (turn * p).to_array(),
                    normal: snorm(Vec3::Y),
                    uv: [u, v],
                    layer,
                    shade: 255,
                    material: Material::Grass,
                });
            }
            out.indices.extend([0, 1, 2, 0, 2, 3].map(|i| base + i));
        }
    }
    Ok(out)
}

/// How far along or around the wood its bark's texture repeats, in metres.
const BARK_TILE: f32 = 0.6;

/// The layers wood is drawn with: its bark, and its cut ends.
#[derive(Copy, Clone)]
struct WoodLayers {
    bark: u8,
    end: u8,
}

impl WoodLayers {
    fn brown(layers: &mut Layers) -> Result<WoodLayers> {
        Ok(WoodLayers {
            bark: layers.painted("furrowed bark", paint::furrowed_bark)?,
            end: layers.painted("end grain", paint::end_grain)?,
        })
    }
}

/// A length of wood: rings along its path, each a centre and a radius,
/// skinned with `sides` faces around. Each ring's frame is carried along
/// from the last, so the wood never twists.
pub(crate) fn tube(out: &mut Model, rings: &[(Vec3, f32)], sides: usize, layer: u8) -> Result<()> {
    let tangent = |i: usize| {
        let (a, b) = (rings[i.saturating_sub(1)].0, rings[(i + 1).min(rings.len() - 1)].0);
        (b - a).normalize_or(Vec3::Y)
    };
    let around = (std::f32::consts::TAU * rings[0].1 / BARK_TILE).round().max(1.0);
    let mut normal = tangent(0).any_orthonormal_vector();
    let mut along = 0.0;
    let base = u16::try_from(out.vertices.len())?;
    for (i, &(centre, radius)) in rings.iter().enumerate() {
        let t = tangent(i);
        normal = (normal - t * normal.dot(t)).normalize_or(t.any_orthonormal_vector());
        let binormal = t.cross(normal);
        if i > 0 {
            along += centre.distance(rings[i - 1].0);
        }
        for j in 0..=sides {
            let a = j as f32 / sides as f32 * std::f32::consts::TAU;
            let out_dir = normal * a.cos() + binormal * a.sin();
            out.vertices.push(Vertex {
                position: (centre + out_dir * radius).to_array(),
                normal: snorm(out_dir),
                uv: [j as f32 / sides as f32 * around, along / BARK_TILE],
                layer,
                shade: 255,
                material: Material::Plain,
            });
        }
    }
    let row = sides as u16 + 1;
    for i in 0..rings.len() as u16 - 1 {
        for j in 0..sides as u16 {
            let (a, b) = (base + i * row + j, base + (i + 1) * row + j);
            out.indices.extend([a, b, b + 1, a, b + 1, a + 1]);
        }
    }
    u16::try_from(out.vertices.len()).map_err(|_| "over 65535 vertices")?;
    Ok(())
}

/// The cut end of wood at `centre`, facing `facing`, as a fan.
fn cap(out: &mut Model, centre: Vec3, radius: f32, facing: Vec3, sides: usize, layer: u8) -> Result<()> {
    let (u, v) = facing.any_orthonormal_pair();
    let base = u16::try_from(out.vertices.len())?;
    let vertex = |p: Vec3, uv: [f32; 2]| Vertex {
        position: p.to_array(),
        normal: snorm(facing),
        uv,
        layer,
        shade: 255,
        material: Material::Plain,
    };
    out.vertices.push(vertex(centre, [0.5, 0.5]));
    for j in 0..sides {
        let a = j as f32 / sides as f32 * std::f32::consts::TAU;
        let (s, c) = a.sin_cos();
        out.vertices.push(vertex(centre + (u * c + v * s) * radius, [0.5 + 0.48 * c, 0.5 + 0.48 * s]));
        let next = (j + 1) % sides;
        out.indices.extend([base, base + 1 + j as u16, base + 1 + next as u16]);
    }
    Ok(())
}

/// A tree's stump, about half a metre tall, flaring into its roots.
fn stump(layers: &mut Layers) -> Result<Model> {
    let wood = WoodLayers::brown(layers)?;
    const SIDES: usize = 9;
    let mut out = Model {
        vertices: Vec::new(),
        indices: Vec::new(),
    };
    let rings = [
        (Vec3::new(0.0, -0.1, 0.0), 0.46),
        (Vec3::new(0.0, 0.08, 0.0), 0.34),
        (Vec3::new(0.02, 0.48, 0.0), 0.3),
    ];
    tube(&mut out, &rings, SIDES, wood.bark)?;
    cap(&mut out, rings[2].0, rings[2].1, Vec3::Y, SIDES, wood.end)?;
    Ok(out)
}

/// A fallen trunk about 3 m long, lying along X, half sunk in the ground
/// with a slight bow.
fn log(layers: &mut Layers) -> Result<Model> {
    let wood = WoodLayers::brown(layers)?;
    const SIDES: usize = 8;
    const LONG: f32 = 3.0;
    let mut out = Model {
        vertices: Vec::new(),
        indices: Vec::new(),
    };
    let rings: Vec<(Vec3, f32)> = (0..5)
        .map(|i| {
            let t = i as f32 / 4.0;
            let bow = (t * std::f32::consts::PI).sin() * 0.12;
            let radius = 0.24 - 0.06 * t;
            (Vec3::new((t - 0.5) * LONG, radius * 0.7, bow), radius)
        })
        .collect();
    tube(&mut out, &rings, SIDES, wood.bark)?;
    let (first, last) = (rings[0], rings[rings.len() - 1]);
    cap(&mut out, first.0, first.1, -Vec3::X, SIDES, wood.end)?;
    cap(&mut out, last.0, last.1, Vec3::X, SIDES, wood.end)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::super::LAYER;
    use super::*;

    #[test]
    fn a_grass_clump_is_twelve_triangles_of_blades_dense_at_the_root() {
        let mut layers = Layers::default();
        let clump = grass(&mut layers).unwrap();
        assert_eq!(clump.indices.len() / 3, 12);
        assert!(clump.vertices.iter().all(|v| v.normal == snorm(Vec3::Y)));

        let image = &layers.images[usize::from(clump.vertices[0].layer)];
        let row = |y: u32| {
            let at = (y * LAYER * 4) as usize;
            let row = &image.pixels[at..at + (LAYER * 4) as usize];
            row.as_chunks::<4>().0.iter().filter(|t| t[3] >= 128).count() as f32 / LAYER as f32
        };
        // Blades crowd at the root and thin out to a few tips; most of
        // the card is clear.
        let (root, mid, top) = (row(LAYER - 4), row(LAYER / 2), row(LAYER / 16));
        assert!(root > 0.3 && root > mid && mid > top, "{root} {mid} {top}");
        let opaque = (0..LAYER).map(row).sum::<f32>() / LAYER as f32;
        assert!((0.05..0.5).contains(&opaque), "{opaque} of the card is blade");
    }

    #[test]
    fn wood_faces_out_from_its_axis_and_its_cut_ends_face_along_it() {
        let mut layers = Layers::default();
        let log = log(&mut layers).unwrap();
        let bark = log.vertices[0].layer;
        for v in &log.vertices {
            let p = Vec3::from(v.position);
            let n = Vec3::new(v.normal[0].into(), v.normal[1].into(), v.normal[2].into()) / 127.0;
            if v.layer == bark {
                let off_axis = Vec3::new(0.0, p.y, p.z) - Vec3::new(0.0, 0.17, 0.0);
                assert!(n.dot(off_axis) > 0.0, "bark at {p} faces {n}");
                assert!(n.x.abs() < 0.2, "bark at {p} faces {n}, along the log");
            } else {
                assert!(n.x.abs() > 0.99 && n.x.signum() == p.x.signum(), "an end at {p} faces {n}");
            }
        }
        assert!(log.indices.len() / 3 < 120, "{} triangles", log.indices.len() / 3);
    }
}
