//! The open world: an endless plane cut into square chunks, each generated
//! from the world seed and its key alone, so any chunk can be built
//! anywhere, any time, in any order.
//!
//! A main road runs from town to town (`Route`). Each town past the first
//! is walled, and a guardian waits on the road just outside its gate: the
//! gate opens, and the town takes saves, once the guardian falls. Away from
//! the road lie side goals (ruins, camps, shrines, ore veins, wanderers)
//! that lead nowhere.
//!
//! Only the room generates chunks and sends them whole, so floating-point
//! differences between native and wasm never split server and client.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::beast::Species;
use crate::geom::{Aabb2, Footprint, Vec2, Vec3, facing, finite};
use crate::item::Material;
use crate::rng::Rng;
use crate::stats::Class;

/// Metres along each side of a chunk.
pub const CHUNK: f32 = 32.0;
/// Towns along the road. The wild goes on past the last.
pub const MAX_TOWNS: usize = 64;
/// A town's palisade.
pub const TOWN_RADIUS: f32 = 22.0;
/// Within this of a town's centre counts as in town.
pub const TOWN_SAFE: f32 = 20.0;
pub const ROAD_WIDTH: f32 = 4.0;
/// The guardian's lair lies this far out from its town's centre, on the road in.
/// Metres between a gate's planks: narrower than a body.
const GATE_STEP: f32 = 0.6;
pub const LAIR_OUT: f32 = 40.0;
/// Upper bound on props in one chunk, enforced on decode.
pub const MAX_PROPS: usize = 1024;

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ChunkKey {
    pub x: i32,
    pub z: i32,
}

impl ChunkKey {
    pub const fn new(x: i32, z: i32) -> ChunkKey {
        ChunkKey { x, z }
    }

    pub fn of(p: Vec2) -> ChunkKey {
        ChunkKey {
            x: (p.x / CHUNK).floor() as i32,
            z: (p.y / CHUNK).floor() as i32,
        }
    }

    pub fn origin(self) -> Vec2 {
        Vec2::new(self.x as f32 * CHUNK, self.z as f32 * CHUNK)
    }

    pub fn center(self) -> Vec2 {
        self.origin() + Vec2::new(CHUNK / 2.0, CHUNK / 2.0)
    }

    pub fn bounds(self) -> Aabb2 {
        let o = self.origin();
        Aabb2 {
            min: o,
            max: o + Vec2::new(CHUNK, CHUNK),
        }
    }

    /// Chunks apart along the farther axis.
    pub fn ring(self, o: ChunkKey) -> u32 {
        self.x.abs_diff(o.x).max(self.z.abs_diff(o.z))
    }

    /// Every key within `r` chunks, nearest rings first.
    pub fn around(self, r: i32) -> Vec<ChunkKey> {
        let mut out = Vec::with_capacity(((2 * r + 1) * (2 * r + 1)) as usize);
        for ring in 0..=r {
            for dz in -ring..=ring {
                for dx in -ring..=ring {
                    if dx.abs() == ring || dz.abs() == ring {
                        out.push(ChunkKey::new(self.x + dx, self.z + dz));
                    }
                }
            }
        }
        out
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Biome {
    Meadow,
    Forest,
    Hills,
    Marsh,
    Snow,
}

impl Biome {
    pub fn name(self) -> &'static str {
        match self {
            Biome::Meadow => "Meadow",
            Biome::Forest => "Forest",
            Biome::Hills => "Hills",
            Biome::Marsh => "Marsh",
            Biome::Snow => "Snowfield",
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum PropKind {
    /// A broadleaf tree, variant 0 to 2.
    Tree(u8),
    /// A pine, variant 0 or 1.
    Pine(u8),
    Bush,
    FlowerBush,
    /// A boulder, variant 0 to 2.
    Rock(u8),
    /// A house; `size` is its box, and a roof sits on top.
    House,
    /// One log of a town's palisade.
    Post,
    /// Across a town's opening until its guardian falls.
    Gate { town: u16 },
    Chest,
    /// Mined by mechanics.
    Ore(Material),
    /// Wood, chopped by mechanics.
    Log,
    /// Blesses whoever touches it.
    Shrine,
    /// A fallen ruin's column.
    Pillar,
    Campfire,
    /// The merchant's stall.
    Stall,
    /// The smith's anvil, where mechanics forge.
    Anvil,
    /// A town's save stone.
    Waystone,
    Bones,
}

impl PropKind {
    /// Whether a hero can press Use on it.
    pub fn usable(self) -> bool {
        matches!(
            self,
            PropKind::Chest
                | PropKind::Ore(_)
                | PropKind::Log
                | PropKind::Shrine
                | PropKind::Stall
                | PropKind::Anvil
        )
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Prop {
    pub kind: PropKind,
    pub pos: Vec2,
    #[serde(deserialize_with = "finite")]
    pub yaw: f32,
    /// Scale for models; the box for houses, posts, and gates.
    pub size: Vec3,
}

impl Prop {
    fn new(kind: PropKind, pos: Vec2, yaw: f32, size: Vec3) -> Prop {
        Prop {
            kind,
            pos,
            yaw,
            size,
        }
    }

    /// What it blocks. A gate blocks while `open` is false.
    /// A capsule `size.z` long along `along`, `size.x` thick.
    fn wall(&self, along: Vec2) -> Option<Footprint> {
        let half = along * (self.size.z / 2.0);
        Some(Footprint::Segment {
            a: self.pos - half,
            b: self.pos + half,
            radius: self.size.x / 2.0,
        })
    }

    pub fn solid(&self, open: bool) -> Option<Footprint> {
        let circle = |radius: f32| {
            Some(Footprint::Circle {
                center: self.pos,
                radius,
            })
        };
        match self.kind {
            PropKind::Tree(_) | PropKind::Pine(_) => circle(0.45 * self.size.x),
            PropKind::Rock(_) => circle(0.9 * self.size.x),
            PropKind::House => Some(Footprint::Aabb(Aabb2::centered(
                self.pos,
                Vec2::new(self.size.x / 2.0, self.size.z / 2.0),
            ))),
            // A post faces out of town, so its wall runs across its yaw.
            PropKind::Post => {
                let along = facing(self.yaw + std::f32::consts::FRAC_PI_2);
                self.wall(along)
            }
            // A plank's yaw runs along the gate.
            PropKind::Gate { .. } if !open => self.wall(facing(self.yaw)),
            PropKind::Pillar | PropKind::Shrine | PropKind::Waystone => circle(0.6),
            PropKind::Chest | PropKind::Anvil | PropKind::Ore(_) => circle(0.5),
            PropKind::Stall => circle(1.2),
            _ => None,
        }
    }
}

/// A straight piece of road.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Road {
    pub a: Vec2,
    pub b: Vec2,
}

impl Road {
    pub fn distance(&self, p: Vec2) -> f32 {
        segment_distance(p, self.a, self.b)
    }
}

/// A side goal, for the map.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SiteKind {
    Ruin,
    Camp,
    Shrine,
    Vein,
    Wanderer,
    Lair,
}

impl SiteKind {
    pub fn name(self) -> &'static str {
        match self {
            SiteKind::Ruin => "Ruins",
            SiteKind::Camp => "Beast camp",
            SiteKind::Shrine => "Shrine",
            SiteKind::Vein => "Ore vein",
            SiteKind::Wanderer => "Wanderer",
            SiteKind::Lair => "Guardian lair",
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Site {
    pub kind: SiteKind,
    pub pos: Vec2,
}

/// Who lives in a chunk. The room spawns them when the chunk wakes. Not
/// sent to clients.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum Spawn {
    Pack {
        species: Species,
        count: u8,
        level: u8,
        at: Vec2,
    },
    Guardian {
        town: u16,
        level: u8,
        at: Vec2,
    },
    Hero {
        class: Class,
        level: u8,
        at: Vec2,
        name: u16,
        female: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Chunk {
    pub key: ChunkKey,
    pub biome: Biome,
    pub props: Vec<Prop>,
    pub roads: Vec<Road>,
    pub sites: Vec<Site>,
    #[serde(skip)]
    pub spawns: Vec<Spawn>,
}

impl Chunk {
    pub fn within_limits(&self) -> bool {
        self.props.len() <= MAX_PROPS && self.roads.len() <= 64 && self.sites.len() <= 16
    }
}

/// The road from town to town.
#[derive(Clone, Debug, PartialEq)]
pub struct Route {
    /// Town centres, town 0 at the origin.
    pub towns: Vec<Vec2>,
    /// The road as a polyline through every town, with bends between.
    pub path: Vec<Vec2>,
}

impl Route {
    pub fn new(seed: u64) -> Route {
        let mut rng = Rng::new(mix(seed, 0x0005_eed0_f0ad, 0));
        let base = rng.range(0.0, std::f32::consts::TAU);
        let mut drift = 0.0f32;
        let mut towns = vec![Vec2::ZERO];
        let mut path = vec![Vec2::ZERO];
        for _ in 1..MAX_TOWNS {
            drift = (drift + rng.range(-0.7, 0.7)).clamp(-1.0, 1.0);
            let heading = base + drift;
            let from = *towns.last().expect("starts with town 0");
            let to = from + facing(heading) * rng.range(230.0, 320.0);
            let side = facing(heading + std::f32::consts::FRAC_PI_2);
            for t in [0.25, 0.5, 0.75] {
                let bend = rng.range(-22.0, 22.0);
                path.push(from.lerp(to, t) + side * bend);
            }
            path.push(to);
            towns.push(to);
        }
        Route { towns, path }
    }

    /// The pieces of road that pass within `pad` of `b`.
    pub fn roads_near(&self, b: Aabb2, pad: f32) -> Vec<Road> {
        let b = b.grow(pad);
        self.path
            .windows(2)
            .filter_map(|w| {
                let (a, c) = (w[0], w[1]);
                let seg = Aabb2 {
                    min: Vec2::new(a.x.min(c.x), a.y.min(c.y)),
                    max: Vec2::new(a.x.max(c.x), a.y.max(c.y)),
                };
                seg.overlaps(&b).then_some(Road { a, b: c })
            })
            .collect()
    }

    /// The nearest town and how far it is.
    pub fn nearest_town(&self, p: Vec2) -> (usize, f32) {
        self.towns
            .iter()
            .enumerate()
            .map(|(i, t)| (i, t.distance(p)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap_or((0, p.length()))
    }

    /// The town whose safe circle holds `p`.
    pub fn town_at(&self, p: Vec2) -> Option<u16> {
        let (n, d) = self.nearest_town(p);
        (d <= TOWN_SAFE).then_some(n as u16)
    }

    /// Where the road enters town `n` from `n - 1`, as a unit direction
    /// from its centre, and where it leaves toward `n + 1`.
    pub fn openings(&self, n: usize) -> (Option<Vec2>, Option<Vec2>) {
        // The path holds four points per leg, so town n is path[4n].
        let at = 4 * n;
        let c = self.path.get(at).copied().unwrap_or(Vec2::ZERO);
        let dir = |i: Option<usize>| {
            i.and_then(|i| self.path.get(i))
                .map(|&p| (p - c).normalize_or_zero())
        };
        (dir(at.checked_sub(1)), dir(Some(at + 1)))
    }

    /// Where town `n`'s guardian waits.
    pub fn lair(&self, n: usize) -> Option<Vec2> {
        if n == 0 {
            return None;
        }
        let (into, _) = self.openings(n);
        Some(*self.towns.get(n)? + into? * LAIR_OUT)
    }

    /// How dangerous the wild is at `p`: deeper along the road and farther
    /// from it, stronger beasts.
    pub fn level_at(&self, p: Vec2) -> u8 {
        let (n, _) = self.nearest_town(p);
        let off = self
            .roads_near(Aabb2::centered(p, Vec2::new(1.0, 1.0)), 150.0)
            .iter()
            .map(|r| r.distance(p))
            .fold(f32::INFINITY, f32::min);
        let wild = if off > 110.0 {
            2
        } else if off > 45.0 {
            1
        } else {
            0
        };
        (1 + 2 * n + wild).min(usize::from(crate::stats::MAX_LEVEL)) as u8
    }
}

/// The chunks a room has built, and what has changed in them. The room and
/// every replica hold one; physics reads it the same way on both.
#[derive(Clone, Debug)]
pub struct Map {
    pub seed: u64,
    pub route: Route,
    chunks: BTreeMap<ChunkKey, Chunk>,
    /// Towns whose guardian has fallen: their gates stand open.
    pub slain: BTreeSet<u16>,
}

impl Map {
    pub fn new(seed: u64) -> Map {
        Map {
            seed,
            route: Route::new(seed),
            chunks: BTreeMap::new(),
            slain: BTreeSet::new(),
        }
    }

    pub fn get(&self, key: ChunkKey) -> Option<&Chunk> {
        self.chunks.get(&key)
    }

    pub fn chunks(&self) -> impl Iterator<Item = &Chunk> {
        self.chunks.values()
    }

    pub fn len(&self) -> usize {
        self.chunks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.chunks.is_empty()
    }

    /// Builds `key` if it is not built yet.
    pub fn ensure(&mut self, key: ChunkKey) -> &Chunk {
        let (seed, route) = (self.seed, &self.route);
        self.chunks
            .entry(key)
            .or_insert_with(|| generate(seed, key, route))
    }

    pub fn insert(&mut self, chunk: Chunk) {
        self.chunks.insert(chunk.key, chunk);
    }

    pub fn remove(&mut self, key: ChunkKey) {
        self.chunks.remove(&key);
    }

    /// Keeps only the chunks `keep` says to.
    pub fn retain(&mut self, mut keep: impl FnMut(ChunkKey) -> bool) {
        self.chunks.retain(|k, _| keep(*k));
    }

    pub fn gate_open(&self, town: u16) -> bool {
        town == 0 || self.slain.contains(&town)
    }

    /// Every footprint within `reach` of `p`.
    pub fn solids_near(&self, p: Vec2, reach: f32, out: &mut Vec<Footprint>) {
        out.clear();
        let lo = ChunkKey::of(p - Vec2::new(reach, reach));
        let hi = ChunkKey::of(p + Vec2::new(reach, reach));
        for z in lo.z..=hi.z {
            for x in lo.x..=hi.x {
                let Some(c) = self.chunks.get(&ChunkKey::new(x, z)) else {
                    continue;
                };
                for prop in &c.props {
                    if prop.pos.distance(p) > reach + 8.0 {
                        continue;
                    }
                    let open = match prop.kind {
                        PropKind::Gate { town } => self.gate_open(town),
                        _ => true,
                    };
                    if let Some(f) = prop.solid(open)
                        && f.distance(p) <= reach
                    {
                        out.push(f);
                    }
                }
            }
        }
    }

    /// The prop at `index` in `key`'s chunk.
    pub fn prop(&self, key: ChunkKey, index: u16) -> Option<&Prop> {
        self.chunks.get(&key)?.props.get(usize::from(index))
    }
}

/// SplitMix64 over the seed, two coordinates, and a salt.
pub(crate) fn mix(seed: u64, a: i64, b: i64) -> u64 {
    let mut z = seed
        ^ (a as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
        ^ (b as u64).wrapping_mul(0xc2b2_ae3d_27d4_eb4f);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// Smooth value noise in [0, 1], cells `cell` metres across.
fn noise(seed: u64, p: Vec2, cell: f32, salt: i64) -> f32 {
    let (gx, gz) = (p.x / cell, p.y / cell);
    let (x0, z0) = (gx.floor(), gz.floor());
    let (fx, fz) = (gx - x0, gz - z0);
    let at = |x: f32, z: f32| {
        let h = mix(seed ^ salt as u64, x as i64, z as i64);
        (h >> 40) as f32 / (1u64 << 24) as f32
    };
    let s = |t: f32| t * t * (3.0 - 2.0 * t);
    let (sx, sz) = (s(fx), s(fz));
    let top = at(x0, z0) + (at(x0 + 1.0, z0) - at(x0, z0)) * sx;
    let bot = at(x0, z0 + 1.0) + (at(x0 + 1.0, z0 + 1.0) - at(x0, z0 + 1.0)) * sx;
    top + (bot - top) * sz
}

pub fn biome_at(seed: u64, p: Vec2) -> Biome {
    let wet = noise(seed, p, 180.0, 1);
    let cold = noise(seed, p, 260.0, 2) + p.length() / 6000.0;
    if cold > 0.95 {
        Biome::Snow
    } else if wet > 0.72 {
        Biome::Marsh
    } else if wet > 0.48 {
        Biome::Forest
    } else if cold > 0.68 {
        Biome::Hills
    } else {
        Biome::Meadow
    }
}

fn segment_distance(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let ab = b - a;
    let len2 = ab.dot(ab);
    let t = if len2 > 0.0 {
        ((p - a).dot(ab) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    p.distance(a + ab * t)
}

/// Town `n`'s walls, houses, stall, anvil, and waystone, in world space.
pub fn town_props(seed: u64, route: &Route, n: usize) -> Vec<Prop> {
    let Some(&c) = route.towns.get(n) else {
        return Vec::new();
    };
    let mut rng = Rng::new(mix(seed, 0x70_77, n as i64));
    let (into, out) = route.openings(n);
    let openings: Vec<Vec2> = into.into_iter().chain(out).collect();
    let gap = 3.2 / TOWN_RADIUS;
    let mut props = Vec::new();
    let posts = (std::f32::consts::TAU * TOWN_RADIUS / 0.9) as usize;
    for i in 0..posts {
        let a = i as f32 / posts as f32 * std::f32::consts::TAU;
        let dir = facing(a);
        if openings.iter().any(|o| angle_between(*o, dir) < gap) {
            continue;
        }
        let h = 2.6 + rng.range(-0.3, 0.3);
        // `size.z` is the stretch of wall this post holds: as far as the
        // next post, so neighbours' solids overlap into one smooth wall.
        let spacing = std::f32::consts::TAU * TOWN_RADIUS / posts as f32;
        props.push(Prop::new(
            PropKind::Post,
            c + dir * TOWN_RADIUS,
            a,
            Vec3::new(0.5, h, spacing + 0.1),
        ));
    }
    if n > 0 {
        for o in &openings {
            // A row of planks across the gap's chord, close enough that no
            // body slips between them, each its own small solid.
            let tangent = Vec2::new(-o.y, o.x);
            let half = TOWN_RADIUS * gap + 0.5;
            let mid = c + *o * TOWN_RADIUS;
            let n_planks = (2.0 * half / GATE_STEP).ceil() as i32;
            for i in 0..=n_planks {
                let along = -half + i as f32 * (2.0 * half / n_planks as f32);
                props.push(Prop::new(
                    PropKind::Gate { town: n as u16 },
                    mid + tangent * along,
                    yaw_of(tangent),
                    Vec3::new(0.7, 3.0, GATE_STEP + 0.1),
                ));
            }
        }
    }
    props.push(Prop::new(
        PropKind::Waystone,
        c + Vec2::new(0.0, 0.0),
        0.0,
        Vec3::new(1.0, 2.2, 1.0),
    ));
    // Stall and anvil sit beside the square, off the road.
    let side = out.or(into).map_or(Vec2::new(1.0, 0.0), |d| Vec2::new(-d.y, d.x));
    props.push(Prop::new(
        PropKind::Stall,
        c + side * 6.0,
        yaw_of(-side),
        Vec3::new(2.4, 2.2, 1.6),
    ));
    props.push(Prop::new(
        PropKind::Anvil,
        c - side * 6.0,
        yaw_of(side),
        Vec3::new(1.0, 0.9, 0.6),
    ));
    let houses = 4 + rng.below(3);
    for i in 0..houses {
        let a = (i as f32 + rng.range(0.1, 0.9)) / houses as f32 * std::f32::consts::TAU;
        let dir = facing(a);
        if openings.iter().any(|o| angle_between(*o, dir) < 0.55) {
            continue;
        }
        let (w, d) = (rng.range(5.0, 7.5), rng.range(4.5, 6.5));
        let (w, d) = if dir.x.abs() > dir.y.abs() {
            (d, w)
        } else {
            (w, d)
        };
        props.push(Prop::new(
            PropKind::House,
            c + dir * 14.0,
            0.0,
            Vec3::new(w, rng.range(3.0, 4.2), d),
        ));
    }
    props
}

fn angle_between(a: Vec2, b: Vec2) -> f32 {
    a.normalize_or_zero()
        .dot(b.normalize_or_zero())
        .clamp(-1.0, 1.0)
        .acos()
}

fn yaw_of(d: Vec2) -> f32 {
    crate::geom::yaw_toward(d)
}

const NAMES: u16 = 64;

/// Builds chunk `key` of the world `seed`.
pub fn generate(seed: u64, key: ChunkKey, route: &Route) -> Chunk {
    let mut rng = Rng::new(mix(seed, i64::from(key.x), i64::from(key.z)));
    let bounds = key.bounds();
    let center = key.center();
    let biome = biome_at(seed, center);
    let roads = route.roads_near(bounds, ROAD_WIDTH);
    let mut props = Vec::new();
    let mut sites = Vec::new();
    let mut spawns = Vec::new();
    let (near_town, town_dist) = route.nearest_town(center);

    // Towns and their guardians, wherever their pieces fall in this chunk.
    for (n, &t) in route.towns.iter().enumerate() {
        if t.distance(center) > TOWN_RADIUS + LAIR_OUT + CHUNK {
            continue;
        }
        for p in town_props(seed, route, n) {
            if ChunkKey::of(p.pos) == key {
                props.push(p);
            }
        }
        if ChunkKey::of(t) == key {
            let mut trng = Rng::new(mix(seed, 0x7a_7e, n as i64));
            for i in 0..3u16 {
                let class = Class::ALL[trng.below(4)];
                let a = trng.range(0.0, std::f32::consts::TAU);
                spawns.push(Spawn::Hero {
                    class,
                    level: (1 + 2 * n as u8).saturating_sub(trng.below(2) as u8).max(1),
                    at: t + facing(a) * trng.range(4.0, 9.0),
                    name: ((n as u16).wrapping_mul(7).wrapping_add(i * 3)) % NAMES,
                    female: trng.chance(0.5),
                });
            }
        }
        if let Some(lair) = route.lair(n)
            && ChunkKey::of(lair) == key
        {
            spawns.push(Spawn::Guardian {
                town: n as u16,
                level: (2 * n + 2).min(50) as u8,
                at: lair,
            });
            sites.push(Site {
                kind: SiteKind::Lair,
                pos: lair,
            });
            for i in 0..5 {
                let a = i as f32 * 1.3;
                props.push(Prop::new(
                    PropKind::Bones,
                    lair + facing(a) * (4.0 + i as f32),
                    a,
                    Vec3::new(1.0, 1.0, 1.0),
                ));
            }
        }
    }

    let road_dist = |p: Vec2| roads.iter().map(|r| r.distance(p)).fold(f32::INFINITY, f32::min);
    let town_clear = |p: Vec2| {
        route
            .towns
            .iter()
            .enumerate()
            .all(|(n, t)| {
                t.distance(p) > TOWN_RADIUS + 5.0
                    && route.lair(n).is_none_or(|l| l.distance(p) > 12.0)
            })
    };

    // A side goal, now and then, away from road and town.
    let mut site_at = None;
    if town_dist > 70.0 && rng.chance(0.16) {
        let p = center + Vec2::new(rng.range(-6.0, 6.0), rng.range(-6.0, 6.0));
        if road_dist(p) > 18.0 && town_clear(p) {
            let level = route.level_at(p);
            let kind = match rng.below(10) {
                0..=2 => SiteKind::Ruin,
                3..=4 => SiteKind::Camp,
                5 => SiteKind::Shrine,
                6..=7 => SiteKind::Vein,
                _ => SiteKind::Wanderer,
            };
            site_at = Some(p);
            sites.push(Site { kind, pos: p });
            site(&mut rng, kind, p, level, biome, &mut props, &mut spawns);
        }
    }

    // Trees, bushes, and rocks on a jittered grid.
    let (trees, bushes, rocks) = match biome {
        Biome::Meadow => (0.05, 0.06, 0.02),
        Biome::Forest => (0.32, 0.08, 0.03),
        Biome::Hills => (0.06, 0.03, 0.12),
        Biome::Marsh => (0.1, 0.12, 0.01),
        Biome::Snow => (0.14, 0.01, 0.06),
    };
    let cell = 4.0;
    let cells = (CHUNK / cell) as i32;
    for gz in 0..cells {
        for gx in 0..cells {
            let p = key.origin()
                + Vec2::new(
                    (gx as f32 + rng.range(0.15, 0.85)) * cell,
                    (gz as f32 + rng.range(0.15, 0.85)) * cell,
                );
            let roll = rng.unit();
            let yaw = rng.range(0.0, std::f32::consts::TAU);
            let s = rng.range(0.75, 1.25);
            if road_dist(p) < ROAD_WIDTH + 2.5
                || !town_clear(p)
                || site_at.is_some_and(|q| q.distance(p) < 9.0)
            {
                continue;
            }
            let kind = if roll < trees {
                let pine = matches!(biome, Biome::Snow | Biome::Hills) || rng.chance(0.25);
                if pine {
                    PropKind::Pine(rng.below(2) as u8)
                } else {
                    PropKind::Tree(rng.below(3) as u8)
                }
            } else if roll < trees + bushes {
                if biome == Biome::Meadow && rng.chance(0.4) {
                    PropKind::FlowerBush
                } else {
                    PropKind::Bush
                }
            } else if roll < trees + bushes + rocks {
                PropKind::Rock(rng.below(3) as u8)
            } else if roll > 0.995 {
                PropKind::Log
            } else {
                continue;
            };
            props.push(Prop::new(kind, p, yaw, Vec3::new(s, s, s)));
        }
    }

    // A pack of beasts roams most chunks outside town.
    if town_dist > TOWN_RADIUS + 25.0 && near_town < MAX_TOWNS && rng.chance(0.45) {
        let p = center + Vec2::new(rng.range(-10.0, 10.0), rng.range(-10.0, 10.0));
        if town_clear(p) {
            let level = route.level_at(p);
            let (species, count) = match (biome, rng.below(6)) {
                (Biome::Meadow, 0..=2) => (Species::Deer, 2 + rng.below(3)),
                (Biome::Meadow, _) => (Species::Fox, 1 + rng.below(2)),
                (Biome::Forest | Biome::Snow, 0..=3) => (Species::Wolf, 2 + rng.below(3)),
                (Biome::Forest | Biome::Snow, _) => (Species::DireWolf, 1),
                (Biome::Hills, 0..=2) => (Species::Stag, 1 + rng.below(2)),
                (Biome::Hills, _) => (Species::Wolf, 2 + rng.below(2)),
                (Biome::Marsh, 0..=2) => (Species::Fox, 2 + rng.below(2)),
                (Biome::Marsh, _) => (Species::Wolf, 2 + rng.below(2)),
            };
            spawns.push(Spawn::Pack {
                species,
                count: count as u8,
                level,
                at: p,
            });
        }
    }

    Chunk {
        key,
        biome,
        props,
        roads,
        sites,
        spawns,
    }
}

fn site(
    rng: &mut Rng,
    kind: SiteKind,
    p: Vec2,
    level: u8,
    biome: Biome,
    props: &mut Vec<Prop>,
    spawns: &mut Vec<Spawn>,
) {
    let mut put = |kind: PropKind, at: Vec2, size: Vec3| {
        props.push(Prop::new(kind, at, 0.0, size));
    };
    match kind {
        SiteKind::Ruin => {
            for i in 0..6 {
                let a = i as f32 / 6.0 * std::f32::consts::TAU;
                let h = rng.range(1.0, 4.0);
                put(PropKind::Pillar, p + facing(a) * 6.0, Vec3::new(1.0, h, 1.0));
            }
            put(PropKind::Chest, p, Vec3::new(1.0, 1.0, 1.0));
        }
        SiteKind::Camp => {
            put(PropKind::Campfire, p, Vec3::new(1.0, 1.0, 1.0));
            put(
                PropKind::Chest,
                p + Vec2::new(2.5, 0.0),
                Vec3::new(1.0, 1.0, 1.0),
            );
            for i in 0..3 {
                put(
                    PropKind::Bones,
                    p + facing(i as f32 * 2.1) * 4.0,
                    Vec3::new(1.0, 1.0, 1.0),
                );
            }
            let species = if matches!(biome, Biome::Hills) {
                Species::Stag
            } else {
                Species::Wolf
            };
            spawns.push(Spawn::Pack {
                species,
                count: 3,
                level: level.saturating_add(1),
                at: p + Vec2::new(-3.0, 3.0),
            });
            spawns.push(Spawn::Pack {
                species: Species::DireWolf,
                count: 1,
                level: level.saturating_add(1),
                at: p + Vec2::new(3.0, -3.0),
            });
        }
        SiteKind::Shrine => put(PropKind::Shrine, p, Vec3::new(1.0, 1.0, 1.0)),
        SiteKind::Vein => {
            let ores: &[Material] = match level {
                0..=4 => &[Material::PigIron, Material::CloudIron, Material::ColdCopper],
                5..=10 => &[Material::CloudIron, Material::ColdCopper, Material::RedCopper],
                _ => &[
                    Material::BlackIron,
                    Material::DarkCrystal,
                    Material::RedCopper,
                ],
            };
            for i in 0..3 {
                let m = ores[rng.below(ores.len())];
                put(
                    PropKind::Ore(m),
                    p + facing(i as f32 * 2.1) * 3.0,
                    Vec3::new(1.0, 1.0, 1.0),
                );
            }
        }
        SiteKind::Wanderer => {
            put(PropKind::Campfire, p, Vec3::new(1.0, 1.0, 1.0));
            spawns.push(Spawn::Hero {
                class: Class::ALL[rng.below(4)],
                level: level.max(1),
                at: p + Vec2::new(1.8, 0.0),
                name: rng.below(usize::from(NAMES)) as u16,
                female: rng.chance(0.5),
            });
        }
        SiteKind::Lair => {}
    }
}

/// Recruitable heroes' names, indexed by `Spawn::Hero::name`.
pub fn hero_name(i: u16) -> &'static str {
    const N: [&str; 64] = [
        "Lin", "Mei", "Bai", "Chen", "Yun", "Feng", "Hua", "Jin", "Lan", "Lei", "Ming", "Ning",
        "Qing", "Rui", "Shan", "Tao", "Wei", "Xia", "Yan", "Zhi", "An", "Bo", "Cai", "Dan", "En",
        "Fang", "Gang", "Hao", "Jun", "Kai", "Li", "Mo", "Nan", "Ou", "Ping", "Qiu", "Ren", "Song",
        "Tian", "Wu", "Xin", "Yu", "Zhao", "Ash", "Brin", "Cole", "Dara", "Eli", "Fenn", "Gale",
        "Hale", "Ivo", "Juno", "Kit", "Lark", "Mira", "Nell", "Orin", "Pax", "Quin", "Rhea",
        "Sage", "Tamsin", "Vale",
    ];
    N[usize::from(i) % N.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chunk_is_the_same_however_and_whenever_it_is_built() {
        let route = Route::new(42);
        let mut keys = ChunkKey::new(0, 0).around(4);
        let first: Vec<Chunk> = keys.iter().map(|&k| generate(42, k, &route)).collect();
        keys.reverse();
        let again: Vec<Chunk> = keys.iter().map(|&k| generate(42, k, &route)).collect();
        for c in &first {
            let twin = again.iter().find(|a| a.key == c.key).expect("same keys");
            assert_eq!(c, twin);
            assert_eq!(c.spawns, twin.spawns);
        }
        let other = generate(43, ChunkKey::new(2, 2), &Route::new(43));
        assert_ne!(other, *first.iter().find(|c| c.key == ChunkKey::new(2, 2)).expect("in"));
    }

    #[test]
    fn the_road_joins_every_town_and_towns_are_spaced_out() {
        let r = Route::new(7);
        assert_eq!(r.towns.len(), MAX_TOWNS);
        assert_eq!(r.path.len(), 1 + 4 * (MAX_TOWNS - 1));
        for (n, t) in r.towns.iter().enumerate() {
            assert_eq!(r.path[4 * n], *t);
        }
        for w in r.towns.windows(2) {
            let d = w[0].distance(w[1]);
            assert!((230.0..=320.0).contains(&d), "{d}");
        }
        for w in r.path.windows(2) {
            assert!(w[0].distance(w[1]) < 120.0, "no long jumps in the road");
        }
    }

    #[test]
    fn every_town_past_the_first_has_a_lair_on_the_road_and_closed_gates() {
        let seed = 11;
        let mut map = Map::new(seed);
        for n in 1..4 {
            let lair = map.route.lair(n).expect("lair");
            let key = ChunkKey::of(lair);
            let chunk = map.ensure(key).clone();
            assert!(
                chunk
                    .spawns
                    .iter()
                    .any(|s| matches!(s, Spawn::Guardian { town, .. } if usize::from(*town) == n))
            );
            let town = map.route.towns[n];
            for k in ChunkKey::of(town).around(1) {
                map.ensure(k);
            }
            let (into, _) = map.route.openings(n);
            let door = town + into.expect("opening") * TOWN_RADIUS;
            let mut solids = Vec::new();
            map.solids_near(door, 0.5, &mut solids);
            assert!(!solids.is_empty(), "the gate blocks town {n}");
            map.slain.insert(n as u16);
            map.solids_near(door, 0.5, &mut solids);
            assert!(solids.is_empty(), "the gate opens for town {n}");
        }
    }

    #[test]
    fn nothing_grows_on_the_road() {
        let mut map = Map::new(5);
        let route = map.route.clone();
        for p in route.path.iter().take(12) {
            for k in ChunkKey::of(*p).around(1) {
                let c = map.ensure(k);
                for prop in &c.props {
                    if matches!(prop.kind, PropKind::Tree(_) | PropKind::Pine(_) | PropKind::Rock(_))
                    {
                        let d = route
                            .path
                            .windows(2)
                            .map(|w| segment_distance(prop.pos, w[0], w[1]))
                            .fold(f32::INFINITY, f32::min);
                        assert!(d > ROAD_WIDTH, "{prop:?} sits {d} m from the road");
                    }
                }
            }
        }
    }

    #[test]
    fn beasts_grow_stronger_along_the_road() {
        let r = Route::new(3);
        assert_eq!(r.level_at(r.towns[0]), 1);
        assert!(r.level_at(r.towns[5]) > r.level_at(r.towns[1]));
    }
}
