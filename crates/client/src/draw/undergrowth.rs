//! What grows and lies underfoot: grass, ferns, mushrooms, stumps, fallen
//! logs, and stones the server knows nothing of, scattered here from the
//! chunk alone, so every client grows the same ones without a byte on the
//! wire.

use lightrender::Placed;
use art::Model;
use game::Vec2;
use game::world::{Biome, CHUNK, Chunk, PropKind, ROAD_WIDTH};
use glam::Vec3;

/// How far from the hero undergrowth is drawn. Past it a clump is a
/// speck, and there would be tens of thousands of them.
pub const REACH: f32 = 50.0;
/// Over this last stretch toward `REACH` clumps shrink away, so none pops.
const FADE: f32 = 12.0;

/// One kind of undergrowth and where it grows.
struct Growth {
    /// Each as likely as the next.
    models: &'static [Model],
    /// How many per square metre where its patches are thickest, by biome.
    thickest: fn(Biome) -> f32,
    /// Patches and the gaps between them, in metres across.
    patch: f32,
    /// Its scale, least to most.
    scale: [f32; 2],
    /// Its height against its breadth.
    height: f32,
    /// It grows only this near a tree, in metres, if it keeps to them.
    by_trees: Option<f32>,
    /// It takes the colour of the land it grows from, as grass does,
    /// rather than keeping its own.
    tinted: bool,
    /// How far it reaches along its X each way when it lies on the ground,
    /// as a log does: it settles to the lowest ground along it.
    lies: f32,
}

const GROWTH: [Growth; 8] = [
    Growth {
        models: &[Model::Grass],
        thickest: |b| match b {
            Biome::Meadow => 3.0,
            Biome::Forest => 2.0,
            Biome::Hills => 1.6,
            Biome::Marsh => 2.6,
            Biome::Snow => 0.0,
        },
        patch: 7.0,
        scale: [0.7, 1.3],
        // Ankle high, not knee high.
        height: 0.5,
        by_trees: None,
        tinted: true,
        lies: 0.0,
    },
    Growth {
        models: &[Model::Fern],
        thickest: |b| match b {
            Biome::Forest => 0.35,
            Biome::Marsh => 0.25,
            Biome::Meadow | Biome::Hills => 0.08,
            Biome::Snow => 0.0,
        },
        patch: 6.0,
        // The kit's fern is 9 m across.
        scale: [0.14, 0.24],
        height: 1.0,
        by_trees: Some(7.0),
        tinted: false,
        lies: 0.0,
    },
    Growth {
        models: &[Model::Clover],
        thickest: |b| match b {
            Biome::Meadow => 0.3,
            Biome::Forest | Biome::Hills | Biome::Marsh => 0.15,
            Biome::Snow => 0.0,
        },
        patch: 5.0,
        scale: [0.25, 0.45],
        height: 1.0,
        by_trees: None,
        tinted: false,
        lies: 0.0,
    },
    Growth {
        models: &[Model::Plant],
        thickest: |b| match b {
            Biome::Marsh => 0.15,
            Biome::Forest => 0.1,
            Biome::Meadow | Biome::Hills => 0.06,
            Biome::Snow => 0.0,
        },
        patch: 9.0,
        scale: [0.35, 0.6],
        height: 1.0,
        by_trees: None,
        tinted: false,
        lies: 0.0,
    },
    Growth {
        models: &[Model::Mushroom],
        thickest: |b| match b {
            Biome::Forest => 0.25,
            Biome::Marsh => 0.12,
            Biome::Meadow | Biome::Hills => 0.03,
            Biome::Snow => 0.0,
        },
        patch: 3.0,
        scale: [0.4, 0.8],
        height: 1.0,
        by_trees: Some(5.0),
        tinted: false,
        lies: 0.0,
    },
    Growth {
        models: &[Model::Stump],
        thickest: |b| match b {
            Biome::Forest => 0.012,
            Biome::Hills | Biome::Marsh => 0.005,
            Biome::Meadow | Biome::Snow => 0.002,
        },
        patch: 20.0,
        scale: [0.7, 1.3],
        height: 1.0,
        by_trees: Some(10.0),
        tinted: false,
        lies: 0.0,
    },
    Growth {
        models: &[Model::Log],
        thickest: |b| match b {
            Biome::Forest => 0.008,
            Biome::Marsh => 0.005,
            Biome::Meadow | Biome::Hills | Biome::Snow => 0.001,
        },
        patch: 20.0,
        scale: [0.7, 1.2],
        height: 1.0,
        by_trees: Some(12.0),
        tinted: false,
        lies: 1.5,
    },
    // Stones, from the rocks shrunk to pebbles.
    Growth {
        models: &[Model::RockA, Model::RockB, Model::RockC],
        thickest: |b| match b {
            Biome::Hills => 0.12,
            Biome::Snow => 0.04,
            Biome::Meadow | Biome::Forest | Biome::Marsh => 0.06,
        },
        patch: 8.0,
        scale: [0.08, 0.22],
        height: 1.0,
        by_trees: None,
        tinted: false,
        lies: 0.0,
    },
];

/// No clump grows on ground steeper than this, rise over run.
const STEEPEST: f32 = 0.7;
/// Nothing grows closer than this to a tree's trunk.
const TRUNK_CLEAR: f32 = 0.8;

/// `c`'s undergrowth, the same every time for the same chunk. `tint` is
/// its land's colour, which grass's roots take.
pub fn grow(c: &Chunk, tint: [f32; 3]) -> Vec<Placed> {
    let mut out = Vec::new();
    if c.theme.cave() {
        return out;
    }
    let trees: Vec<Vec2> = c
        .props
        .iter()
        .filter(|p| matches!(p.kind, PropKind::Tree(_) | PropKind::Pine(_)))
        .map(|p| p.pos)
        .collect();
    let nearest_tree = |p: Vec2| trees.iter().map(|t| t.distance(p)).fold(f32::INFINITY, f32::min);
    for (kind, g) in GROWTH.iter().enumerate() {
        let thickest = (g.thickest)(c.biome);
        if thickest <= 0.0 {
            continue;
        }
        // One chance per cell, at most one in it.
        let cells = (CHUNK * thickest.sqrt()).floor().max(1.0) as i32;
        let cell = CHUNK / cells as f32;
        for gz in 0..cells {
            for gx in 0..cells {
                let mut roll = Roll(hash([c.key.x, c.key.z, gx, gz, kind as i32]));
                let p = c.key.origin() + Vec2::new((gx as f32 + roll.unit()) * cell, (gz as f32 + roll.unit()) * cell);
                let tree = nearest_tree(p);
                if roll.unit() > patches(p, g.patch) || !bare(c, p) || tree < TRUNK_CLEAR || g.by_trees.is_some_and(|r| tree > r) {
                    continue;
                }
                let model = g.models[(roll.unit() * g.models.len() as f32) as usize % g.models.len()];
                let s = g.scale[0] + (g.scale[1] - g.scale[0]) * roll.unit();
                let yaw = roll.unit() * std::f32::consts::TAU;
                let tall = g.height * (0.8 + 0.4 * roll.unit());
                let along = lightrender::facing(yaw + std::f32::consts::FRAC_PI_2) * g.lies * s;
                let ground = [-1.0, 0.0, 1.0]
                    .map(|k| c.height(p + Vec2::new(along.x, along.z) * k))
                    .into_iter()
                    .fold(f32::INFINITY, f32::min);
                let mut placed = Placed::new(model, Vec3::new(p.x, ground, p.y), yaw, Vec3::new(s, s * tall, s));
                if g.tinted {
                    placed.tint = tint;
                }
                out.push(placed);
            }
        }
    }
    out
}

/// Whether anything can grow at `p`: not on the road, in water, or on a
/// slope too steep to hold soil.
fn bare(c: &Chunk, p: Vec2) -> bool {
    let on_road = c.roads.iter().any(|r| r.distance(p) < ROAD_WIDTH / 2.0 * 1.05);
    let wet = c.pool.is_some_and(|(_, level)| c.height(p) < level + 0.15);
    let e = 0.5;
    let rise = Vec2::new(
        c.height(p + Vec2::new(e, 0.0)) - c.height(p - Vec2::new(e, 0.0)),
        c.height(p + Vec2::new(0.0, e)) - c.height(p - Vec2::new(0.0, e)),
    );
    !on_road && !wet && rise.length() / (2.0 * e) < STEEPEST
}

/// How thickly a kind grows at `p`, 0 to 1: patches about `size` metres
/// across with bare gaps between. Laid in world space, so a patch runs on
/// across a chunk's edge.
fn patches(p: Vec2, size: f32) -> f32 {
    let n = noise(p * (1.0 / size)) * 0.7 + noise(p * (1.0 / (size * 0.37)) + Vec2::new(31.0, 17.0)) * 0.3;
    let t = ((n - 0.3) / 0.4).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The undergrowth among `grown` within `REACH` of `eye`, onto `out`,
/// shrinking away toward the edge.
pub fn near(grown: &[Placed], eye: Vec3, out: &mut Vec<Placed>) {
    out.extend(grown.iter().filter_map(|g| {
        let d = (g.at - eye).with_y(0.0).length();
        let left = (REACH - d) / FADE;
        (left > 0.0).then(|| Placed {
            scale: g.scale * left.min(1.0),
            ..*g
        })
    }));
}

/// Whether any of a chunk's undergrowth can lie within `REACH` of `eye`.
pub fn in_reach(c: &Chunk, eye: Vec3) -> bool {
    let o = c.key.center();
    let half = CHUNK / 2.0;
    let dx = ((eye.x - o.x).abs() - half).max(0.0);
    let dz = ((eye.z - o.y).abs() - half).max(0.0);
    dx * dx + dz * dz < REACH * REACH
}

const GOLDEN: u64 = 0x9e37_79b9_7f4a_7c15;

/// SplitMix64's finish.
fn mix(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

fn hash(parts: [i32; 5]) -> u64 {
    parts.iter().fold(0x5eed_9a55, |h, &p| mix((h ^ u64::from(p as u32)).wrapping_add(GOLDEN)))
}

/// Three numbers in [0, 1) belonging to the point `p`, for choices that
/// must come out the same on every client.
pub fn roll(p: Vec2) -> [f32; 3] {
    let mut r = Roll(hash([p.x.to_bits() as i32, p.y.to_bits() as i32, 0x7e, 0, 0]));
    [r.unit(), r.unit(), r.unit()]
}

fn unit(h: u64) -> f32 {
    (h >> 40) as f32 / (1u64 << 24) as f32
}

/// Uniform numbers in [0, 1) drawn in turn from one seed.
struct Roll(u64);

impl Roll {
    fn unit(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(GOLDEN);
        unit(mix(self.0))
    }
}

/// Smooth value noise in [0, 1] on a grid one unit across.
fn noise(p: Vec2) -> f32 {
    let (x0, z0) = (p.x.floor(), p.y.floor());
    let at = |x: f32, z: f32| unit(hash([x as i32, z as i32, 7, 0, 0]));
    let s = |t: f32| t * t * (3.0 - 2.0 * t);
    let (sx, sz) = (s(p.x - x0), s(p.y - z0));
    let top = at(x0, z0) + (at(x0 + 1.0, z0) - at(x0, z0)) * sx;
    let bot = at(x0, z0 + 1.0) + (at(x0 + 1.0, z0 + 1.0) - at(x0, z0 + 1.0)) * sx;
    top + (bot - top) * sz
}

#[cfg(test)]
mod tests {
    use super::*;
    use game::world::{ChunkKey, Map, Theme};

    fn map(seed: u64) -> Map {
        let mut map = Map::new(seed);
        for k in ChunkKey::new(0, 0).around(3) {
            map.ensure(k);
        }
        map
    }

    #[test]
    fn grass_grows_the_same_every_time_off_roads_and_out_of_water() {
        let map = map(4);
        let (mut grown, mut roadside) = (0, 0);
        for c in map.chunks() {
            let once = grow(c, [0.3, 0.5, 0.2]);
            assert_eq!(once, grow(c, [0.3, 0.5, 0.2]), "{:?} grows the same again", c.key);
            for g in &once {
                let p = Vec2::new(g.at.x, g.at.z);
                assert!(c.roads.iter().all(|r| r.distance(p) >= ROAD_WIDTH / 2.0), "{p:?} is on the road");
                assert!(c.pool_at(p).is_none(), "{p:?} is under water");
                if g.model != Model::Log.into() {
                    assert_eq!(g.at.y, c.height(p));
                }
                roadside += usize::from(c.roads.iter().any(|r| r.distance(p) < ROAD_WIDTH));
            }
            if c.theme == Theme::Grassland && c.biome != Biome::Snow {
                assert!(once.len() > 100, "{:?} grows {} clumps", c.key, once.len());
            }
            grown += once.len();
        }
        assert!(grown > 5_000, "{grown} clumps in all");
        assert!(roadside > 50, "{roadside} clumps line the verges");
    }

    #[test]
    fn the_forest_floor_keeps_to_its_trees_and_logs_lie_on_the_ground() {
        let map = map(4);
        let mut kept = std::collections::BTreeMap::<String, usize>::new();
        for c in map.chunks() {
            let trees: Vec<Vec2> = c
                .props
                .iter()
                .filter(|p| matches!(p.kind, PropKind::Tree(_) | PropKind::Pine(_)))
                .map(|p| p.pos)
                .collect();
            for g in grow(c, [1.0; 3]) {
                let p = Vec2::new(g.at.x, g.at.z);
                let tree = trees.iter().map(|t| t.distance(p)).fold(f32::INFINITY, f32::min);
                let model = Model::of(g.model).expect("undergrowth places only `Model`s");
                *kept.entry(format!("{model:?}")).or_default() += 1;
                assert!(tree >= TRUNK_CLEAR, "{model:?} at {p:?} grows in a trunk");
                match model {
                    Model::Fern => assert!(tree <= 7.0, "a fern {tree} m from a tree"),
                    Model::Mushroom => assert!(tree <= 5.0, "a mushroom {tree} m from a tree"),
                    Model::Log => assert!(g.at.y <= c.height(p), "a log floats"),
                    _ => {}
                }
            }
        }
        for m in ["Grass", "Fern", "Clover", "Plant", "Mushroom", "Stump", "Log", "RockA"] {
            assert!(kept.get(m).is_some_and(|&n| n > 0), "no {m} in {kept:?}");
        }
    }

    #[test]
    fn only_undergrowth_within_reach_is_drawn_and_it_shrinks_away_at_the_edge() {
        let at = |x: f32| Placed::new(Model::Grass, Vec3::new(x, 3.0, 0.0), 0.0, Vec3::ONE);
        let grown: Vec<Placed> = (0..120).map(|x| at(x as f32)).collect();
        let mut out = Vec::new();
        near(&grown, Vec3::new(0.0, 40.0, 0.0), &mut out);
        assert_eq!(out.len(), REACH as usize, "every clump short of {REACH} m, however high the eye");
        assert_eq!(out[0].scale, Vec3::ONE);
        assert_eq!(out[30].scale, Vec3::ONE);
        let edge = out.last().unwrap().scale.x;
        assert!(edge > 0.0 && edge < 0.1, "{edge}");
    }
}
